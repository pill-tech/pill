//! The node against a stand-in hub, with the engine's stand-in agent.
//!
//! Each test starts the node as a process of its own, in a folder of its own,
//! and a stand-in hub for it to dial. The stand-in agent makes no model
//! request and needs no sign-in. Its knobs are variables of the node's
//! environment: how far apart its events are, how often its script repeats,
//! and a mode in which it starts real processes.

mod common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::transcript::{EntryBody, MessageFrom};
use pill_proto::wire::{
    AskAnswer, AskBefore, AskKind, AskState, CreateThread, Fork, HelperGrant, HubFrame, LiveState, LiveTurn, HarnessSettings, Opening, Settings, SettingsFile,
    ThreadOrder, ToolCatalog, ToolSpec, ToolsOrder, ToolsRef, TurnMark, TurnOutcome, TOOL_CATALOG_MISSING, WIRE_VERSION, tool_catalog_hash,
};
#[cfg(unix)]
use pill_proto::wire::{HarnessUpdatesAction, HarnessUpdatesOrder, TurnEnd};
use pill_proto::{AskId, IdGen};
use serde_json::json;

/// The engine's name for its stand-in agent.
const STAND_IN: &str = "mock";
const SOON: Duration = Duration::from_secs(60);

/// What an agent's tool bridge does when its agent starts another thread: it
/// says which thread it serves, makes the new thread under that one, names
/// it, and gives it its task.
struct Asker {
    engine: EngineSocket,
    bridge: EngineSocket,
    parent_engine_id: String,
    device: String,
    folder: std::path::PathBuf,
}

impl Asker {
    /// The bridge of the thread the engine holds under `title`.
    async fn of(node: &NodeProcess, scratch: &Scratch, title: &str) -> Asker {
        let mut engine = EngineSocket::connect(node).await;
        let row = engine.thread_titled(title).await.expect("the engine holds the thread under its title");
        let parent_engine_id = row["id"].as_str().unwrap().to_owned();
        let device = engine.call("LocalDevice", json!({})).await.unwrap()["deviceId"].as_str().unwrap().to_owned();
        let bridge = EngineSocket::connect_for(node, &parent_engine_id).await;
        let folder = scratch.dir.join("helper-folder");
        std::fs::create_dir_all(&folder).unwrap();
        Asker { engine, bridge, parent_engine_id, device, folder }
    }

    fn run(&self, chat: &str, prompt: &str) -> serde_json::Value {
        json!({ "chatId": chat, "command": { "kind": "run", "messageId": uuid_like(chat, prompt),
            "request": { "prompt": prompt, "harness": STAND_IN, "model": null, "reasoning": null, "cwd": self.folder,
                         "sandbox": "workspace-write", "autoApprove": true, "resume": null } } })
    }

    /// Make a thread under the one served, name it and give it its task.
    /// What the call that gives the task came to.
    async fn start(&mut self, chat: &str, title: &str, prompt: &str) -> Result<serde_json::Value, String> {
        let config = json!({ "harness": STAND_IN, "model": null, "reasoning": null, "sandbox": "workspace-write" });
        let make = json!({ "op": "createChat", "chatId": chat, "deviceId": self.device, "cwd": self.folder, "config": config,
                           "parentChatId": self.parent_engine_id, "childKind": "subagent" });
        self.bridge.call("Mutate", make).await?;
        self.bridge.call("Mutate", json!({ "op": "renameChat", "chatId": chat, "title": title })).await?;
        let run = self.run(chat, prompt);
        self.bridge.call("QueueCommand", run).await
    }
}

/// A thread that has run one turn, for another thread to be started from.
async fn a_thread_that_asks(hub: &Hub, title: &str) -> pill_proto::ThreadId {
    let parent = hub.create(title, STAND_IN).await;
    hub.start_turn(&parent, "Begin").await;
    hub.turns_ended(&parent, 1, SOON).await;
    parent
}

fn message_texts(pieces: &[pill_proto::wire::EntryFrame]) -> Vec<String> {
    pieces
        .iter()
        .filter_map(|piece| match &piece.entry {
            Some(EntryBody::Message { text, .. }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// A node's port is never one the system hands to `:0` binds and outgoing
/// connections, nor one given twice in a test process: either could be
/// taken before the node binds it.
#[test]
fn a_free_port_is_given_once_and_never_from_the_ephemeral_range() {
    let ports = fixed_ports();
    let given: Vec<u16> = (0..ports::MANY_PORTS).map(|_| free_port()).collect();
    let mut once = given.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), given.len(), "a port was given twice: {given:?}");
    assert!(given.iter().all(|port| ports.contains(port)), "a port outside {ports:?}: {given:?}");
    // What the system picks for `:0` lies outside them.
    let picked = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(!ports.contains(&picked), "the system picked {picked}, inside {ports:?}");
}

/// A port something listens on over IPv6 loopback alone is passed over, on
/// every system: 127.0.0.1 can still be bound there, so a look that only
/// bound it would give the port.
#[test]
fn a_port_taken_on_ipv6_loopback_alone_is_not_given() {
    if !ports::has_ipv6_loopback() {
        return;
    }
    // Counted apart from the ports other tests in this process are given, and
    // half the range away from them, so that none of them takes the next place:
    // the port after one just given is the next looked at.
    let ports = fixed_ports();
    let given = std::sync::atomic::AtomicU64::new(u64::from(ports.end - ports.start) / 2);
    let (taken, _listener) = (0..ports::MANY_PORTS)
        .find_map(|_| {
            let next = free_port_by(&given) + 1;
            Some((next, std::net::TcpListener::bind(("::1", next)).ok()?))
        })
        .expect("no port could be taken on [::1]");
    assert_ne!(free_port_by(&given), taken, "a port taken on [::1] was given");
}

/// The ports lie below the ephemeral range the system says, and below the
/// system's own default one when it says none it can be read for: Linux's
/// starts at 32768, so 49152 there would give ports inside it.
#[test]
fn the_ports_given_lie_below_the_ephemeral_range_said_or_the_systems_default() {
    assert_eq!(ports_below(Some("32768\t60999\n"), true), 16384..32768);
    assert_eq!(ports_below(Some("49152 65535"), true), 24576..49152);
    assert_eq!(ports_below(Some("4096 65535"), true), 2048..4096);
    assert_eq!(ports_below(None, true), 16384..32768);
    assert_eq!(ports_below(Some(""), true), 16384..32768);
    assert_eq!(ports_below(Some("not ports"), true), 16384..32768);
    assert_eq!(ports_below(None, false), 24576..49152);
}

/// An ephemeral range from the low ports leaves none below it to give:
/// said at once, not left to come back as a race far from its cause.
#[test]
#[should_panic(expected = "the system's ephemeral ports start at 1024, under 4096")]
fn an_ephemeral_range_from_the_low_ports_is_refused() {
    ports_below(Some("1024 65535"), true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn entries_arrive_in_order_with_no_gap() {
    let scratch = Scratch::new("order");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_REPEAT", "3")],
    );
    hub.hellos(1, SOON).await;
    hub.seen(|seen| {
        let hello = &seen.hellos[0];
        assert_eq!(hello.wire, WIRE_VERSION);
        assert_eq!(hello.key, "a-key-for-the-test");
        assert!(!hello.engine.is_empty(), "the hello names the engine's version");
        assert!(
            hello.carries.harnesses.iter().any(|harness| harness.name == STAND_IN),
            "the hello lists the harnesses: {:?}",
            hello.carries.harnesses
        );
    });

    let thread = hub.create("Count the words", STAND_IN).await;
    hub.start_turn(&thread, "Say something").await;
    hub.turns_ended(&thread, 1, SOON).await;

    let first = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&first);
    let words = kinds(&first);
    assert_eq!(words[0], "message", "the message that started the turn comes first: {words:?}");
    assert_eq!(words[1], "started", "{words:?}");
    assert_eq!(words.last().map(String::as_str), Some("ended:Completed"), "{words:?}");
    assert!(words.iter().any(|word| word == "text"), "the reply is in the list: {words:?}");
    assert!(words.iter().any(|word| word == "action:Done"), "what the agent did is in the list: {words:?}");
    match &first[0].entry {
        Some(EntryBody::Message { from: MessageFrom::Member { .. }, text, .. }) => assert_eq!(text, "Say something"),
        other => panic!("the first piece is not the member's message: {other:?}"),
    }
    // What a tool was given rides beside the entry, in full.
    let action = first.iter().find(|piece| matches!(piece.entry, Some(EntryBody::Action { .. }))).unwrap();
    assert!(action.detail.as_ref().is_some_and(|detail| detail.input.is_some()), "{action:?}");

    // A second turn goes on from the first's numbers, its message first.
    hub.start_turn(&thread, "And again").await;
    hub.turns_ended(&thread, 2, SOON).await;
    let both = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&both);
    assert_eq!(both[..first.len()], first[..], "what the hub already held did not change");
    let second = kinds(&both[first.len()..]);
    assert_eq!(second[0], "message", "{second:?}");
    assert_eq!(second[1], "started", "{second:?}");
    assert_eq!(second.last().map(String::as_str), Some("ended:Completed"), "{second:?}");

    // A frame that reaches the node twice is done once.
    let (id, frame) = hub.turn_frame(&thread, "Once only", None);
    assert!(hub.order(&id, &frame).await.ok);
    hub.turns_ended(&thread, 3, SOON).await;
    assert!(hub.send(&frame));
    tokio::time::sleep(Duration::from_secs(2)).await;
    let all = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&all);
    assert_eq!(message_texts(&all), ["Say something", "And again", "Once only"]);
    assert_eq!(hub.seen(|seen| seen.ended(&thread).len()), 3, "the turn asked for twice ran once");

    // The thread was reported running, and at rest once the turn had ended.
    // (The stand-in agent keeps no process between turns, so it is asleep.)
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) == Some(LiveState::Asleep)).then_some(())).await;
    hub.seen(|seen| {
        assert!(seen.states.iter().any(|state| state.thread == thread && state.state == LiveState::Running));
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
        assert_eq!(seen.repeats, 0, "nothing was sent twice on a line that never dropped");
    });

    // The engine holds one thread, under the title the hub gave it.
    let mut engine = EngineSocket::connect(&node).await;
    let rows = engine.threads().await;
    let titled: Vec<_> = rows.iter().filter(|row| row["title"] == "Count the words").collect();
    assert_eq!(titled.len(), 1, "{rows:?}");
    assert_eq!(rows.len(), 1, "{rows:?}");

    // Everything was acknowledged, so the node keeps nothing.
    hub.wait("a heartbeat with nothing kept", SOON, |seen| {
        seen.heartbeats.last().filter(|beat| beat.unacknowledged == 0).map(|_| ())
    })
    .await;
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_connection_resumes_with_nothing_lost_and_nothing_twice() {
    let scratch = Scratch::new("cut");
    let hub = Hub::start().await;
    // About eleven seconds of one turn: 280 events, 40 ms apart.
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_DELAY_MS", "40"), ("ZERON_MOCK_REPEAT", "40")],
    );
    hub.hellos(1, SOON).await;

    // The same turn with nothing cut, to compare with.
    let uncut_thread = hub.create("Never cut", STAND_IN).await;
    hub.start_turn(&uncut_thread, "Tell me the same thing").await;
    hub.turns_ended(&uncut_thread, 1, SOON).await;
    let uncut = hub.seen(|seen| seen.list(&uncut_thread).to_vec());
    assert_whole(&uncut);

    let thread = hub.create("Cut twice", STAND_IN).await;
    hub.start_turn(&thread, "Tell me the same thing").await;
    let length = |hub: &Hub| hub.seen(|seen| seen.list(&thread).len());

    // First cut. The hub holds pieces whose acknowledgement never reached the
    // node, then is gone for two seconds while the turn goes on. Its welcome
    // says what it holds, so the node sends nothing again.
    hub.wait("the first pieces", SOON, |seen| (seen.list(&thread).len() >= 10).then_some(())).await;
    hub.acks(false);
    hub.wait("pieces with no acknowledgement", SOON, |seen| (seen.list(&thread).len() >= 16).then_some(())).await;
    hub.go_offline();
    // A piece already on its way in is still taken.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let held_at_first_cut = length(&hub);
    assert!(hub.seen(|seen| seen.ended(&thread).is_empty()), "the turn must be running when the line drops");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(length(&hub), held_at_first_cut, "nothing arrives while the hub is away");
    hub.acks(true);
    hub.come_back().await;
    hub.hellos(2, SOON).await;
    hub.wait("what was made while the hub was away", SOON, |seen| {
        (seen.list(&thread).len() >= held_at_first_cut + 20).then_some(())
    })
    .await;
    hub.seen(|seen| {
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
        assert_eq!(seen.repeats, 0, "a hub that says what it holds is sent nothing twice");
    });

    // Second cut, with a hub that drops the line without a word and has
    // acknowledged nothing for a while. The node cannot know what arrived,
    // so it sends those pieces again, and the hub drops the repeats.
    hub.acks(false);
    let before = length(&hub);
    hub.wait("more pieces with no acknowledgement", SOON, |seen| (seen.list(&thread).len() >= before + 8).then_some(())).await;
    assert!(hub.seen(|seen| seen.ended(&thread).is_empty()), "the turn must be running at the second cut");
    hub.forget_what_it_holds_at_the_next_hello();
    hub.cut();
    hub.hellos(3, SOON).await;
    hub.acks(true);

    hub.turns_ended(&thread, 1, SOON).await;
    let cut = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&cut);
    hub.seen(|seen| {
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
        assert!(seen.repeats >= 8, "the pieces with no acknowledgement came again: {} repeats", seen.repeats);
    });
    // Nothing lost and nothing twice: block for block, the turn that was cut
    // twice reads the same as the one that never was.
    assert_eq!(joined(&cut), joined(&uncut));

    hub.wait("a heartbeat with nothing kept", SOON, |seen| {
        seen.heartbeats.last().filter(|beat| beat.unacknowledged == 0).map(|_| ())
    })
    .await;
    node.stop();
}

/// A hub put back to an earlier copy of its record (a probation that
/// failed) holds fewer pieces than it acknowledged. At its next welcome the
/// node sends what it lost again, then what it never had: no gap, nothing
/// out of order, nothing asked of anyone. Both for a thread mid-turn, with
/// pieces still waiting behind the lost ones, and for one long finished.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_put_back_to_an_earlier_copy_is_sent_what_it_lost_with_no_gap() {
    let scratch = Scratch::new("rolled-back");
    let hub = Hub::start().await;
    // About eleven seconds of one turn: 280 events, 40 ms apart.
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_DELAY_MS", "40"), ("ZERON_MOCK_REPEAT", "40")],
    );
    hub.hellos(1, SOON).await;

    // A turn never put back, to compare with; then put back once it is over.
    let finished = hub.create("Put back when finished", STAND_IN).await;
    hub.start_turn(&finished, "Tell me the same thing").await;
    hub.turns_ended(&finished, 1, SOON).await;
    let whole = hub.seen(|seen| seen.list(&finished).to_vec());
    assert_whole(&whole);
    // Every piece of it acknowledged and written down by the node.
    hub.wait("a heartbeat with nothing kept", SOON, |seen| {
        seen.heartbeats.last().filter(|beat| beat.unacknowledged == 0).map(|_| ())
    })
    .await;
    until("the finished thread's acknowledgements written", SOON, || kept_acked(&node, &finished) == Some(whole.len() as i64)).await;

    let thread = hub.create("Put back mid-turn", STAND_IN).await;
    hub.start_turn(&thread, "Tell me the same thing").await;
    // Acknowledged up to 20 or so; then more arrive with no acknowledgement.
    hub.wait("the first pieces", SOON, |seen| (seen.list(&thread).len() >= 20).then_some(())).await;
    // The node has written acknowledgements past what the hub will keep.
    until("acknowledgements past 10 written", SOON, || kept_acked(&node, &thread).is_some_and(|acked| acked > 10)).await;
    hub.acks(false);
    hub.wait("pieces with no acknowledgement", SOON, |seen| (seen.list(&thread).len() >= 30).then_some(())).await;
    hub.go_offline();
    // A piece already on its way in is still taken.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(hub.seen(|seen| seen.ended(&thread).is_empty()), "the turn must be running when the hub goes down");
    // The hub comes back from an earlier copy: it holds 10 of the turn
    // running and a third of the one finished, less than it acknowledged.
    hub.roll_back(&thread, 10);
    hub.roll_back(&finished, whole.len() / 3);
    // The turn goes on meanwhile: its newer pieces wait behind the lost ones.
    tokio::time::sleep(Duration::from_secs(1)).await;
    hub.acks(true);
    hub.come_back().await;
    hub.hellos(2, SOON).await;

    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("the finished thread whole again", SOON, |seen| (seen.list(&finished).len() == whole.len()).then_some(())).await;
    hub.seen(|seen| {
        assert!(seen.faults.is_empty(), "nothing out of order or with a gap: {:?}", seen.faults);
        assert_eq!(seen.list(&finished), whole.as_slice(), "the finished thread, piece for piece, as before it was put back");
    });
    let healed = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&healed);
    assert_eq!(joined(&healed), joined(&whole), "the turn put back mid-way reads as the one never put back");

    hub.wait("a heartbeat with nothing kept", SOON, |seen| {
        seen.heartbeats.last().filter(|beat| beat.unacknowledged == 0).map(|_| ())
    })
    .await;
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_killed_mid_turn_leaves_no_orphan_and_the_thread_comes_back() {
    let scratch = Scratch::new("killed");
    let pids = scratch.dir.join("pids");
    std::fs::create_dir_all(&pids).unwrap();
    let hub = Hub::start().await;
    // The stand-in agent starts two real processes and waits on one of them.
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[
            ("ZERON_MOCK_LONG_TOOL", "1"),
            ("ZERON_MOCK_TOOL_SECS", "600"),
            ("ZERON_MOCK_PID_DIR", pids.to_str().unwrap()),
            // As a service manager may pass it: read, then taken out.
            ("PILL_NODE_JOIN", "pj_a-join-token-for-the-test"),
        ],
    );
    hub.hellos(1, SOON).await;
    hub.seen(|seen| assert_eq!(seen.hellos[0].join.as_deref(), Some("pj_a-join-token-for-the-test"), "the join token from the environment is said in the hello"));
    let thread = hub.create("Killed in the middle", STAND_IN).await;
    let first = hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        let words = kinds(seen.list(&thread));
        (words.last().map(String::as_str) == Some("action:Running") && words.len() >= 5).then_some(())
    })
    .await;
    // A message sent into the turn waits for the command to return, and is
    // still waiting when the node is killed.
    let steer = hub.steer(&thread, "And say this as well").await;
    hub.wait("word that the message is held", SOON, |seen| (seen.held(&thread) == [steer.clone()]).then_some(())).await;
    // The member's message is in the list from now, though held.
    hub.wait("the held message, in the list", SOON, |seen| message_texts(seen.list(&thread)).contains(&"And say this as well".to_owned()).then_some(())).await;
    // And one the hub sends of itself, as a nudge: it is held behind.
    let nudge = hub.nudge(&thread, "Say where things stand").await;
    hub.wait("word that the nudge is held too", SOON, |seen| (seen.held(&thread) == [steer.clone(), nudge.clone()]).then_some(())).await;
    let before = hub.seen(|seen| seen.list(&thread).to_vec());
    let started: Vec<u32> = std::fs::read_dir(&pids)
        .unwrap()
        .filter_map(|entry| std::fs::read_to_string(entry.ok()?.path()).ok()?.trim().parse().ok())
        .collect();
    assert_eq!(started.len(), 2, "the agent's two processes: {started:?}");
    assert!(started.iter().all(|pid| alive(*pid)));
    // A process shows no environment until its program has taken over, so
    // one started a moment ago is given a little time to show the mark.
    let mark = node.mark();
    let shown = Instant::now() + Duration::from_secs(5);
    loop {
        let carrying = marked(&mark);
        if started.iter().all(|pid| carrying.contains(pid)) {
            break;
        }
        assert!(Instant::now() < shown, "every process started under the node carries its mark: {started:?}, marked {carrying:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // What the node starts is not handed the node's key: a harness can send
    // whatever it can read to its model.
    assert!(started_with(node.pid(), "PILL_NODE_KEY"), "the node itself was started with its key");
    assert!(started.iter().all(|pid| !started_with(*pid, "PILL_NODE_KEY")), "a process under the node was handed the node's key");
    assert!(started_with(node.pid(), "PILL_NODE_JOIN"), "the node itself was started with a join token");
    assert!(started.iter().all(|pid| !started_with(*pid, "PILL_NODE_JOIN")), "a process under the node was handed the join token");
    // Long enough for the engine to have written the thread down.
    tokio::time::sleep(Duration::from_millis(2500)).await;

    node.kill();
    assert!(started.iter().all(|pid| alive(*pid)), "the crash leaves the agent's processes running with no parent");

    // The node starts again in the same folder. The stand-in agent's command
    // now returns in a moment, so the turn can finish when it is asked for
    // again, and it answers what it is given with the words it heard.
    let killed_at = Instant::now();
    node.start_again(&[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "2")]);
    hub.hellos(2, SOON).await;
    let gone = Instant::now() + Duration::from_secs(10);
    while started.iter().any(|pid| alive(*pid)) {
        assert!(Instant::now() < gone, "processes left by the crash are still running: {started:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(marked(&mark).iter().all(|pid| !started.contains(pid)));

    // The turn that was cut is closed in the list, with why, and no action
    // is left running.
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    assert_eq!(ended[0], TurnOutcome::Interrupted, "the turn the crash cut is said to have been cut");
    let why = hub.seen(|seen| cut_reasons(seen.list(&thread)));
    assert!(why.len() == 1 && !why[0].trim().is_empty(), "the cut turn says why it ended: {why:?}");
    let how = hub.seen(|seen| seen.list(&thread).iter().find_map(|piece| match &piece.turn {
        Some(TurnMark::Ended { how, .. }) => Some(*how),
        _ => None,
    }));
    assert_eq!(how, Some(Some(pill_proto::wire::TurnEnd::Cut)), "a crash cut it, nobody asked");
    eprintln!("the cut turn was closed {:?} after the node was killed: {:?}", killed_at.elapsed(), why[0]);

    // Nothing starts by itself: not the turn that was cut, and not a turn
    // for the message it never took. The member's message is still held,
    // and the hub is told so on the new connection; the hub's own nudge was
    // for the turn that was cut, and is dropped.
    hub.wait("word again that the message is held", SOON, |seen| (seen.held(&thread) == [steer.clone()] && seen.helds.len() >= 2).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let since = hub.seen(|seen| seen.list(&thread)[before.len()..].to_vec());
    eprintln!("after the crash, left alone: {:?}", kinds(&since));
    assert_eq!(turn_starts(&since), 0, "no turn began by itself: {:?}", kinds(&since));
    assert!(message_texts(&since).is_empty(), "no message was given by itself, nor put in the list again: {:?}", kinds(&since));
    assert_eq!(hub.seen(|seen| seen.ended(&thread)), [TurnOutcome::Interrupted]);
    assert_ne!(hub.seen(|seen| seen.state(&thread)), Some(LiveState::Running));
    assert_eq!(hub.seen(|seen| seen.held(&thread)), std::slice::from_ref(&steer), "still held");

    // The hub asks for the cut turn again, as it would through its queue: a
    // frame of its own for the same message. Now it runs, and the message
    // that was held goes behind it: at a step of that turn, or, where the
    // turn ended before one was seen, as the turn right after it.
    hub.start_turn_again(&thread, &first, "Start the long work").await;
    // Given now, once that turn has begun: nothing is held any more, and
    // the agent answers it, after the crash.
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the answer to the held message, after the crash", SOON, |seen| {
        let since = &seen.list(&thread)[before.len()..];
        joined(since).iter().any(|line| line.starts_with("text:") && line.contains("And say this as well")).then_some(())
    })
    .await;
    hub.wait("the thread at rest", SOON, |seen| {
        let since = &seen.list(&thread)[before.len()..];
        let done = outline(since).last().is_some_and(|line| line.starts_with("ended:")) && seen.ended(&thread).len() > turn_starts(since);
        (done && seen.state(&thread) != Some(LiveState::Running)).then_some(())
    })
    .await;
    let since = hub.seen(|seen| seen.list(&thread)[before.len()..].to_vec());
    eprintln!("after the hub asked again: {:?}", kinds(&since));
    assert!(hub.seen(|seen| seen.ended(&thread)).contains(&TurnOutcome::Completed), "the turn ran to its end when the hub asked again");
    // The held message went into the list before the crash, where it was
    // sent, and is not put there again when the restarted node gives it
    // (it had not reached the engine, so it is still given). Nothing was
    // cut, and at most the one turn more began.
    assert!(message_texts(&before).contains(&"And say this as well".to_owned()), "{:?}", kinds(&before));
    assert!(message_texts(&since).is_empty(), "no message twice: {:?}", kinds(&since));
    let lines = outline(&since);
    let at = |wanted: &str| lines.iter().position(|line| line == wanted).unwrap_or_else(|| panic!("no {wanted} in {lines:?}"));
    assert!(at("ended:Interrupted") < at("started"), "{lines:?}");
    let all = joined(&since);
    let started_at = all.iter().position(|line| line == "started").unwrap();
    let answered_at = all.iter().position(|line| line.starts_with("text:") && line.contains("And say this as well")).unwrap();
    assert!(started_at < answered_at, "answered in the turn asked for again: {all:?}");
    assert_eq!(lines.iter().filter(|line| *line == "ended:Interrupted").count(), 1, "{lines:?}");
    assert!((1..=2).contains(&turn_starts(&since)), "{lines:?}");

    hub.start_turn(&thread, "Are you there").await;
    hub.wait("the new turn's end", SOON, |seen| {
        let list = seen.list(&thread);
        let asked = list.iter().position(|piece| matches!(&piece.entry, Some(EntryBody::Message { text, .. }) if text == "Are you there"))?;
        kinds(&list[asked..]).iter().any(|word| word == "ended:Completed").then_some(())
    })
    .await;
    let after = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&after);
    assert_eq!(after[..before.len()], before[..], "what the hub held before the crash did not change");
    assert_eq!(message_texts(&after), ["Start the long work", "And say this as well", "Are you there"], "each message is in the list once, and the nudge never");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    eprintln!("after the crash: {:?}", kinds(&after[before.len()..]));

    node.stop();
    assert_nothing_marked(&mark);
}

/// Each mark of a turn names the record's turn the hub asked for it in, on a
/// real node: run to its end; asked for again once answered, in the new
/// turn's name; asked for in another turn while it runs, in that one's, a
/// crash of the node after it included; and run again after that crash.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turns_marks_name_the_records_turn_it_was_last_asked_for_in() {
    let scratch = Scratch::new("named-marks");
    let hub = Hub::start().await;
    let fast = [("ZERON_MOCK_DELAY_MS", "5")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &fast);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Named marks", STAND_IN).await;
    let mut ids = pill_proto::IdGen::new();
    let turns: [pill_proto::TurnId; 5] = std::array::from_fn(|n| ids.id(1_900_000_000_000 + n as i64));
    let ask = async |turn: usize, message: &str, text: &str| {
        let (_, mut frame) = hub.turn_frame(&thread, text, None);
        let id = format!("turn:{thread}:{}:{message}", turns[turn]);
        if let HubFrame::StartTurn(order) = &mut frame {
            order.id = id.clone();
            order.message.id = message.to_owned();
        }
        let applied = hub.order(&id, &frame).await;
        assert!(applied.ok, "turn {turn}: {:?}", applied.error);
    };
    // The turn each start and each end names, by its place in `turns`.
    let marks = || {
        hub.seen(|seen| {
            let place = |turn: &Option<pill_proto::TurnId>| turn.as_ref().and_then(|turn| turns.iter().position(|known| known == turn));
            let mut named = (Vec::new(), Vec::new());
            for piece in seen.list(&thread) {
                match &piece.turn {
                    Some(TurnMark::Started { turn_id, .. }) => named.0.push(place(turn_id)),
                    Some(TurnMark::Ended { turn_id, .. }) => named.1.push(place(turn_id)),
                    None => {}
                }
            }
            named
        })
    };

    ask(0, "m1", "Say something").await;
    hub.turns_ended(&thread, 1, SOON).await;
    ask(1, "m1", "Say something").await;
    let ended = hub.turns_ended(&thread, 2, SOON).await;
    assert_eq!(ended, [TurnOutcome::Completed; 2]);
    assert_eq!(marks(), (vec![Some(0), Some(1)], vec![Some(0), Some(1)]));
    node.kill();

    node.start_again(&[("ZERON_MOCK_DELAY_MS", "200"), ("ZERON_MOCK_REPEAT", "40")]);
    hub.hellos(2, SOON).await;
    ask(2, "m2", "Start the long work").await;
    hub.wait("the long turn's start", SOON, |seen| (turn_starts(seen.list(&thread)) == 3).then_some(())).await;
    ask(3, "m2", "Start the long work").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(marks(), (vec![Some(0), Some(1), Some(2)], vec![Some(0), Some(1)]), "still running, not begun twice");
    node.kill();
    node.start_again(&fast);
    hub.hellos(3, SOON).await;
    let ended = hub.turns_ended(&thread, 3, SOON).await;
    assert_eq!(ended[2], TurnOutcome::Interrupted, "the crash cut it");
    assert_eq!(marks().1[2], Some(3), "its end is of the turn it was last asked for in");

    ask(4, "m2", "Start the long work").await;
    let ended = hub.turns_ended(&thread, 4, SOON).await;
    assert_eq!(ended[3], TurnOutcome::Completed);
    let (starts, ends) = marks();
    assert_eq!((starts.last(), ends.last()), (Some(&Some(4)), Some(&Some(4))), "{starts:?} {ends:?}");
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_the_engine_lost_in_a_crash_is_put_back() {
    let scratch = Scratch::new("lost");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_DELAY_MS", "30"), ("ZERON_MOCK_REPEAT", "10")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;

    // Killed at once: the engine has not yet written the thread or the
    // message down. The node's own rows are all there is.
    let thread = hub.create("Lost at once", STAND_IN).await;
    let first = hub.start_turn(&thread, "Do this once").await;
    node.kill();

    node.start_again(&knobs);
    hub.hellos(2, SOON).await;
    // The turn is not lost in silence, and it is not begun by the node
    // either. Whether it had begun or not, it is said to have been cut,
    // with why, and its message is in the list.
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    let why = hub.seen(|seen| cut_reasons(seen.list(&thread)));
    eprintln!("the turn asked for just before the crash: {ended:?}, {why:?}");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(hub.seen(|seen| seen.ended(&thread)), [TurnOutcome::Interrupted], "said to have been cut, and nothing began by itself");
    assert!(why.len() == 1 && !why[0].trim().is_empty(), "it says why: {why:?}");
    hub.seen(|seen| assert_eq!(message_texts(seen.list(&thread)), ["Do this once"]));
    assert_ne!(hub.seen(|seen| seen.state(&thread)), Some(LiveState::Running));

    // The hub asks for it again, and now it runs to its end.
    hub.start_turn_again(&thread, &first, "Do this once").await;
    let ended = hub.turns_ended(&thread, 2, SOON).await;
    assert_eq!(ended, [TurnOutcome::Interrupted, TurnOutcome::Completed], "the turn ran when the hub asked again");
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;

    hub.start_turn(&thread, "Are you there").await;
    hub.wait("the new turn's end", SOON, |seen| {
        let list = seen.list(&thread);
        let asked = list.iter().position(|piece| matches!(&piece.entry, Some(EntryBody::Message { text, .. }) if text == "Are you there"))?;
        kinds(&list[asked..]).iter().any(|word| word == "ended:Completed").then_some(())
    })
    .await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Do this once", "Are you there"], "each message is in the list once: {:?}", kinds(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));

    // The engine has the thread again, under its title.
    let mut engine = EngineSocket::connect(&node).await;
    assert!(engine.thread_titled("Lost at once").await.is_some());
    node.stop();
}

/// #42815 M1: a node before the fix wrote a bare `done{interrupted}` into a
/// thread's journal as it retired the thread's parked process (an upgrade's
/// shutdown, say), and nothing read it before the node went. The next node
/// reads it only when the thread's next message starts a follower, which
/// reads the message from the transcript first. It must end nothing: no
/// phantom turn cut off before the message's own, which runs once to its
/// end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retired_processs_unread_end_left_in_the_journal_cuts_no_turn_of_the_next_message() {
    let scratch = Scratch::new("retired-end");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_DELAY_MS", "5")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Retired between turns", STAND_IN).await;
    hub.start_turn(&thread, "Say something").await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    // Long enough for the follower to have kept what it read.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    node.stop();

    // What the old node wrote as it went, after the turn's own end.
    let journals: Vec<_> = journal_files(&node.data)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .filter(|path| std::fs::read_to_string(path).is_ok_and(|text| text.contains("\"type\":\"done\"")))
        .collect();
    let [journal] = journals.as_slice() else { panic!("one thread's journal: {journals:?}") };
    let text = std::fs::read_to_string(journal).unwrap();
    let last: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(last["event"]["type"], "done", "the turn's own end is the journal's last: {last}");
    assert_eq!(last["event"]["status"], "completed", "{last}");
    let seq = last["seq"].as_u64().unwrap() + 1;
    let stale = serde_json::json!({ "seq": seq, "event": { "type": "done", "status": "interrupted", "result": null, "error": null, "sessionId": null } });
    let mut file = std::fs::OpenOptions::new().append(true).open(journal).unwrap();
    std::io::Write::write_all(&mut file, format!("{stale}\n").as_bytes()).unwrap();
    drop(file);
    let before = hub.seen(|seen| seen.list(&thread).len());

    node.start_again(&knobs);
    hub.hellos(2, SOON).await;
    hub.start_turn(&thread, "And again").await;
    hub.wait("the new message's turn ends", SOON, |seen| (seen.ended(&thread).len() >= 2).then_some(())).await;
    logged(&node, "the stale end passed over", "passed over a retired process's end").await;
    // Anything more it would say has come by now.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let since = hub.seen(|seen| seen.list(&thread)[before..].to_vec());
    assert_eq!(hub.seen(|seen| seen.ended(&thread)), [TurnOutcome::Completed, TurnOutcome::Completed], "{:?}", kinds(&since));
    assert_eq!(turn_starts(&since), 1, "one turn, the message's own: {:?}", kinds(&since));
    assert!(cut_reasons(&since).is_empty(), "no turn cut off: {:?}", cut_reasons(&since));
    let words = kinds(&since);
    assert!(!words.iter().any(|word| word == "ended:Interrupted"), "{words:?}");
    assert_eq!(words.last().map(String::as_str), Some("ended:Completed"), "{words:?}");
    assert_eq!(message_texts(&since), ["And again"], "{words:?}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A hub on the same machine starts its own node, with nothing typed by
/// anyone: it makes the node's id and key, pairs them, and passes the
/// folder, the path of its socket and a file with the key. Each end knows
/// the other by the system's word for who runs it. The hub can tell the
/// node to stop, and the stop is a clean one.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_started_by_a_hub_on_the_same_machine_dials_its_socket_and_stops_when_told() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("local");
    let pids = scratch.dir.join("pids");
    std::fs::create_dir_all(&pids).unwrap();
    let hub = Hub::start_local(&scratch.dir.join("hub").join("node.sock")).await;
    assert!(hub.address().starts_with("unix:"));
    let key = scratch.dir.join("node.key");
    std::fs::write(&key, "a-key-made-by-the-hub\n").unwrap();

    // A key file that anyone else could read is not taken, and the node
    // does not start.
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
    let knobs = |key: &std::path::Path| {
        vec![
            ("PILL_NODE_KEY".to_owned(), String::new()),
            ("PILL_NODE_KEY_FILE".to_owned(), key.to_string_lossy().into_owned()),
            ("ZERON_MOCK_LONG_TOOL".to_owned(), "1".to_owned()),
            ("ZERON_MOCK_TOOL_SECS".to_owned(), "600".to_owned()),
            ("ZERON_MOCK_PID_DIR".to_owned(), pids.to_string_lossy().into_owned()),
        ]
    };
    let owned = knobs(&key);
    let env: Vec<(&str, &str)> = owned.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    let code = node.exited(Duration::from_secs(20));
    assert!(code.is_some_and(|code| code != 0), "a key file others can read was taken: {code:?}");
    assert!(node.log().contains("nobody else's to read"), "{}", node.log_tail());
    assert!(hub.seen(|seen| seen.hellos.is_empty()));

    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    node.start_again(&env);
    hub.hellos(1, SOON).await;
    hub.seen(|seen| assert_eq!(seen.hellos[0].key, "a-key-made-by-the-hub", "the key the hub passed in a file"));

    let thread = hub.create("On this machine", STAND_IN).await;
    let first = hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let started = started_pids(&pids);
    assert_eq!(started.len(), 2, "the agent's two processes: {started:?}");

    // Started a second time on the same folder, a node finds the folder
    // held and exits with a code of its own. It touches nothing: the node
    // that is running stays connected, and so does its turn.
    let (code, said) = node.start_a_second(&env);
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("already runs on"), "{said}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(started.iter().all(|pid| alive(*pid)), "the running node's processes were left alone: {started:?}");
    assert!(hub.connected() && hub.seen(|seen| seen.hellos.len() == 1 && seen.ended(&thread).is_empty()));

    // The hub tells its node to stop. The node says the order is done, ends
    // the turn, tells the hub how it ended, and exits by itself.
    let told = Instant::now();
    let stop = HubFrame::StopNode(pill_proto::wire::StopNode { id: "stop-1".into(), reason: "the hub is asked to run with no node".into() });
    assert!(hub.order("stop-1", &stop).await.ok);
    let code = node.exited(Duration::from_secs(30));
    assert_eq!(code, Some(0), "a clean stop: {}", node.log_tail());
    eprintln!("told to stop, the node had exited {:?} later", told.elapsed());
    assert!(started.iter().all(|pid| !alive(*pid)), "a node that stops leaves nothing running: {started:?}");
    assert_nothing_marked(&node.mark());
    // The turn the stop cut is already known to the hub as cut, with why:
    // it was said before the node went.
    let why = hub.seen(|seen| cut_reasons(seen.list(&thread)));
    assert!(why.len() == 1 && !why[0].trim().is_empty(), "said before the node went: {why:?}");
    eprintln!("the turn the stop cut: {:?}", why[0]);
    // Cut, never stopped (HC-R2): nobody asked for this turn to end, so the
    // hub takes it up again once its node is back.
    let hows: Vec<Option<TurnEnd>> = hub.seen(|seen| seen.list(&thread).iter().filter_map(|piece| match &piece.turn {
        Some(TurnMark::Ended { how, .. }) => Some(*how),
        _ => None,
    }).collect());
    assert_eq!(hows, [Some(TurnEnd::Cut)], "a node the hub stops whole cuts its turns");
    let before = hub.seen(|seen| seen.list(&thread).to_vec());

    // Started again, the node begins nothing by itself: the turn stays cut
    // until the hub asks for it again.
    // The stand-in agent now replies and ends, so the turn can finish.
    let again: Vec<(String, String)> = knobs(&key).into_iter().filter(|(name, _)| !name.starts_with("ZERON_MOCK_")).collect();
    let mut env: Vec<(&str, &str)> = again.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    env.push(("ZERON_MOCK_DELAY_MS", "5"));
    node.start_again(&env);
    hub.hellos(2, SOON).await;
    // The same order again is one the node has done: it does not stop twice.
    assert!(hub.order("stop-1", &stop).await.ok);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(hub.connected(), "an order that was done is not done again: {}", node.log_tail());
    let since = hub.seen(|seen| seen.list(&thread)[before.len()..].to_vec());
    assert_eq!(turn_starts(&since), 0, "no turn began by itself: {:?}", kinds(&since));
    assert_eq!(hub.seen(|seen| seen.ended(&thread)), [TurnOutcome::Interrupted]);

    hub.start_turn_again(&thread, &first, "Start the long work").await;
    assert_eq!(hub.turns_ended(&thread, 2, SOON).await, [TurnOutcome::Interrupted, TurnOutcome::Completed]);
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Start the long work"], "the message is in the list once");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// DUR-1: orders the hub waits on an answer for, sent right behind its
/// stop, are answered by the stopping node, never swallowed: an update
/// (refused `busy`) and a routine's gate (cancelled by the stop). The node
/// then exits clean, well within its stop's deadline.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn orders_sent_into_a_stop_are_answered_never_swallowed() {
    let scratch = Scratch::new("stop-answers");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;

    let stop = HubFrame::StopNode(pill_proto::wire::StopNode { id: "stop-answers".into(), reason: "the hub is asked to run with no node".into() });
    let update = HubFrame::Update(pill_proto::fleet::UpdateOrder {
        id: "retry-into-the-stop".into(),
        version: "9.9.9".into(),
        manifest: String::new(),
        signatures: Vec::new(),
        artifact: "a".into(),
        artifact_url: "/fleet/artifact/a".into(),
        allow_downgrade: false,
    });
    let mut ids = IdGen::new();
    let run: pill_proto::RunId = ids.id(now_ms());
    let gate = HubFrame::RoutineScriptRun(pill_proto::wire::RoutineScriptRun {
        run: run.clone(),
        routine: ids.id(now_ms()),
        stage: pill_proto::wire::RoutineScriptStage::Gate { mode: Default::default() },
        script: pill_proto::RoutineScript::Argv { program: "true".into(), args: Vec::new(), cwd: None },
        content_sha256: None,
        timeout_ms: 10_000,
        given: None,
        env: Default::default(),
        integration: None,
    });
    let told = Instant::now();
    // One after another on the line: the stop is taken first.
    assert!(hub.send(&stop) && hub.send(&update) && hub.send(&gate));

    let refused = hub.wait("the update refused", SOON, |seen| seen.updates.iter().find(|r| r.id == "retry-into-the-stop").cloned()).await;
    assert_eq!(refused.state, pill_proto::fleet::NodeUpdateState::Failed, "{refused:?}");
    assert_eq!(refused.code, Some(pill_proto::fleet::FailureCode::Busy), "{refused:?}");
    assert!(refused.error.as_deref().is_some_and(|e| e.contains("stopping")), "{refused:?}");
    let cut = hub
        .wait("the gate answered", SOON, |seen| {
            seen.routines.iter().find_map(|frame| match frame {
                pill_proto::wire::NodeFrame::RoutineScriptResult(result) if result.run == run => Some(result.clone()),
                _ => None,
            })
        })
        .await;
    assert!(cut.cancelled && cut.exit_code.is_none(), "never run: {:?}", cut.error);
    assert!(cut.error.as_deref().is_some_and(|e| e.contains("stopping")), "{:?}", cut.error);

    let code = node.exited(Duration::from_secs(30));
    assert_eq!(code, Some(0), "a clean stop: {}", node.log_tail());
    assert!(told.elapsed() < Duration::from_secs(25), "stopped within its deadline: {:?}", told.elapsed());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quiet_turn_is_reported() {
    let scratch = Scratch::new("quiet");
    let pids = scratch.dir.join("pids");
    std::fs::create_dir_all(&pids).unwrap();
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600"), ("ZERON_MOCK_PID_DIR", pids.to_str().unwrap())],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Goes quiet", STAND_IN).await;
    let (id, frame) = hub.turn_frame(&thread, "Start the long work", Some(1500));
    assert!(hub.order(&id, &frame).await.ok);

    // The agent waits on a command that prints nothing. The node says so,
    // and says so again as the quiet goes on.
    let first = hub.wait("a report of a quiet turn", SOON, |seen| seen.quiets.first().cloned()).await;
    assert_eq!(first.thread, thread);
    assert!(first.quiet_ms >= 1500, "{first:?}");
    assert!(first.last_seq >= 5, "the report says how far the list had got: {first:?}");
    let second = hub.wait("a second report", SOON, |seen| seen.quiets.get(1).cloned()).await;
    assert!(second.quiet_ms >= 3000 && second.since == first.since, "{first:?} then {second:?}");
    assert_eq!(hub.seen(|seen| seen.state(&thread)), Some(LiveState::Running));

    // The hub stops the turn. The stand-in agent ends the command it was
    // waiting on and leaves running what it had put in the background.
    let started: Vec<u32> = std::fs::read_dir(&pids)
        .unwrap()
        .filter_map(|entry| std::fs::read_to_string(entry.ok()?.path()).ok()?.trim().parse().ok())
        .collect();
    assert_eq!(started.len(), 2, "the agent's two processes: {started:?}");
    assert!(started.iter().all(|pid| alive(*pid)));
    hub.interrupt(&thread).await;
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    assert_ne!(ended[0], TurnOutcome::Completed, "a turn that was stopped did not complete");
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let how: Vec<_> = list.iter().filter_map(|piece| match &piece.turn {
        Some(TurnMark::Ended { how, .. }) => Some(*how),
        _ => None,
    }).collect();
    assert_eq!(how, [Some(pill_proto::wire::TurnEnd::Stopped)], "the hub asked for it: stopped, not cut");
    let quiets = hub.seen(|seen| seen.quiets.len());
    // Stopped means the turn and everything the turn started. What was
    // still alive a short while later is ended, and the hub is told what.
    // The stand-in agent is no process of its own, so the node cannot stop
    // what it left without ending the thread's processes, and says so.
    let told = hub.wait("what was ended after the stop", SOON, |seen| seen.ended_after_stop.first().cloned()).await;
    assert_eq!(told.thread, thread);
    assert_eq!(told.what, ["sleep 600"], "{told:?}");
    assert!(told.processes, "{told:?}");
    assert!(started.iter().all(|pid| !alive(*pid)), "something the turn started is still running: {started:?}");
    // The node still runs, and may be asking a harness its version: that is
    // no thread's. Everything else must be gone by the time the hub is told.
    let running = running_beside_probes(&node);
    assert!(running.is_empty(), "something is running after the stop: {running:#?}");

    // The thread stays. Ending its processes again changes nothing.
    hub.end_thread(&thread).await;
    hub.wait("the thread asleep", SOON, |seen| (seen.state(&thread) == Some(LiveState::Asleep)).then_some(())).await;
    assert_eq!(hub.seen(|seen| seen.ended_after_stop.len()), 1, "told once");
    let gone = Instant::now() + Duration::from_secs(10);
    loop {
        let running = running_beside_probes(&node);
        if running.is_empty() {
            break;
        }
        assert!(Instant::now() < gone, "the thread's processes are still running: {running:#?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(hub.seen(|seen| seen.quiets.len()), quiets, "a turn that has ended is not reported quiet");
    node.stop();
}

/// The node asks a harness its version in its own time, and a launcher that
/// installs its harness first answers late. A test that wants nothing of a
/// thread's left running passes over that, and over nothing else.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_version_probe_is_passed_over_in_what_a_node_runs() {
    passes_over_only_the_probe("cursor-agent", "--version").await;
}

/// The same of Grok, which the engine asks in a word of its own.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_version_probe_is_passed_over_when_grok_is_asked() {
    passes_over_only_the_probe("grok", "version").await;
}

/// The same of Hermes, asked for its newest release once it has said its
/// version.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_version_probe_is_passed_over_when_hermes_is_asked_for_updates() {
    passes_over_only_the_probe("hermes", "update --check").await;
}

/// The same of Claude Code, whose `doctor` the engine asks for its release
/// channel.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_version_probe_is_passed_over_when_claude_is_asked_for_its_channel() {
    passes_over_only_the_probe("claude", "doctor").await;
}

/// Runs a node beside a `program` that never answers `asked`, and looks at
/// what is said to run while the engine waits for it. `--version` is asked
/// of each harness at start, to take its newest install; anything else only
/// in a check for a newer release, which the hub orders.
#[cfg(unix)]
async fn passes_over_only_the_probe(program: &str, asked: &str) {
    let harness = if program == "claude" { "claude-code" } else { program };
    let scratch = Scratch::new("probes");
    let told = scratch.dir.join("told");
    std::fs::create_dir_all(&told).unwrap();
    // It says which processes are its own: itself, what it started, and one
    // it started that carries a thread's mark. The node's own probes, told
    // apart by their variables, are turned away: the engine's are looked at.
    // Asked anything else, it is newer than any real one on this machine.
    let launcher = format!(
        "#!/bin/sh\n[ -z \"$MUSE_NO_AUTO_UPDATE\" ] || exit 1\n[ \"$*\" = \"{asked}\" ] || {{ echo 999.0.0; exit; }}\nsleep 600 &\nplain=$!\nPILL_THREAD=a-thread sleep 600 &\necho $$ $plain $! > {at}/part.$$ && mv {at}/part.$$ {at}/pids.$$\nwait\n",
        at = told.display()
    );
    // In two places: the engine asks each its version, to take the newest.
    let on_path = scratch.dir.join("bin");
    for folder in [scratch.dir.join("home/.local/bin"), on_path.clone()] {
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(program);
        write_executable(&file, &launcher);
    }
    let path = format!("{}:{}", on_path.display(), std::env::var("PATH").unwrap_or_default());
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PATH", &path)]);

    // Looked for from the node's start: the engine asks `--version` as it is
    // put together, before the node dials the hub, and waits seconds at most.
    let probes = || -> Vec<[u32; 3]> {
        let said = std::fs::read_dir(&told).unwrap().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("pids."));
        said.map(|said| {
            let pids: Vec<u32> = std::fs::read_to_string(said.path()).unwrap().split_whitespace().map(|pid| pid.parse().unwrap()).collect();
            pids.try_into().unwrap()
        })
        .collect()
    };
    let until = Instant::now() + SOON;
    if asked != "--version" {
        // The node switches the engine's own checks off as it starts, and one
        // ordered before it has could be switched off with them.
        let policies = node.data.join("engine/harness-update-prefs.json");
        let switched_off = || {
            let kept: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&policies).ok()?).ok()?;
            (kept["policies"][harness] == "off").then_some(())
        };
        while switched_off().is_none() {
            assert!(Instant::now() < until, "{program}'s own checks were not switched off: {}", node.log_tail());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        hub.hellos(1, SOON).await;
        let order = HarnessUpdatesOrder { id: "probe-check".into(), harness: harness.into(), action: HarnessUpdatesAction::Check };
        assert!(hub.send(&HubFrame::HarnessUpdates(order)));
    }
    while probes().is_empty() {
        assert!(Instant::now() < until, "{program} was not asked `{asked}`: {}", node.log_tail());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Not under the node, whatever its command says: no probe of the node's.
    // This test may itself run in a thread, whose mark it must not carry, nor
    // the variables a probe is told by.
    let mut stray = std::process::Command::new("sh");
    stray.args(["-c", "sleep 600 & wait", "--version"]).env("PILL_NODE_RUN", node.mark()).env_remove("PILL_THREAD");
    for name in PROBE_VARIABLES {
        stray.env_remove(name);
    }
    let mut stray = stray.spawn().unwrap();
    // A process shows no environment, or the one it was forked with, until
    // its program has taken over: a little time for each to show its own.
    let shown = Instant::now() + Duration::from_secs(5);
    let [launcher, plain, of_a_thread] = loop {
        let carrying = marked(&node.mark());
        let all_carry = |probe: &[u32; 3]| probe.iter().chain([&stray.id()]).all(|pid| carrying.contains(pid)) && started_with(probe[2], "PILL_THREAD");
        if let Some(probe) = probes().into_iter().find(all_carry) {
            break probe;
        }
        if Instant::now() >= shown {
            let _ = stray.kill();
            let _ = stray.wait();
            panic!("all of them carry the node's mark: {:?} and {} in {carrying:?}", probes(), stray.id());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let listed = running_beside_probes(&node);
    let given_the_variables = started_with(launcher, "MUSE_NO_AUTO_UPDATE");
    let still_there = started_with(launcher, "PILL_NODE_RUN");
    let stray_of_a_thread = started_with(stray.id(), "PILL_THREAD");
    let _ = stray.kill();
    let _ = stray.wait();

    // Passed over for what started it, then, not for its variables.
    assert!(still_there && !given_the_variables, "the engine's probe is given none of the node's variables: {launcher}, there {still_there}");
    let lists = |pid: u32| listed.iter().any(|what| what.starts_with(&format!("{pid} (")));
    assert!(!lists(launcher) && !lists(plain), "a version probe is passed over: {launcher} and {plain} in {listed:#?}");
    assert!(lists(of_a_thread), "what carries a thread's mark is listed, wherever it runs: {of_a_thread} in {listed:#?}");
    // Said with what started it, whole: the program's path, and what it was asked.
    let started_by = format!("/{program} {asked}), node {}): sleep 600", node.pid());
    assert!(listed.iter().any(|what| what.starts_with(&format!("{of_a_thread} (a thread's, parent {launcher} (")) && what.ends_with(&started_by)), "{listed:#?}");
    assert!(!stray_of_a_thread && lists(stray.id()), "what the node did not start is listed, of no thread: {} in {listed:#?}", stray.id());
    // Still starting. What it leaves running goes as `node` is dropped.
    node.kill();
}

/// Tests run in a harness's thread are given the variables a version probe is
/// told by. A node they start, or start again, is not, unless a test says so.
#[cfg(unix)]
#[test]
fn a_node_is_not_given_the_probe_variables_the_tests_run_with() {
    const GIVEN: &str = "PILL_TEST_GIVEN_PROBE_VARIABLES";
    if std::env::var_os(GIVEN).is_none() {
        // This test again, in a process that has them: setting them in this
        // one would give them to the tests that run beside it.
        let ran = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_node_is_not_given_the_probe_variables_the_tests_run_with", "--nocapture", "--test-threads=1"])
            .env(GIVEN, "1")
            .envs(PROBE_VARIABLES.map(|name| (name, "1")))
            .output()
            .unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        assert!(ran.status.success() && said.contains("1 passed"), "with the variables given: {said}");
        return;
    }
    let scratch = Scratch::new("probe-variables");
    // A process shows no environment until its program has taken over, so a
    // node started a moment ago is given a little time to show its own.
    let given = |node: &NodeProcess| {
        let shown = Instant::now() + Duration::from_secs(5);
        while !started_with(node.pid(), "PILL_NODE_DATA") {
            assert!(Instant::now() < shown, "the node's environment can be read");
            std::thread::sleep(Duration::from_millis(20));
        }
        PROBE_VARIABLES.map(|name| started_with(node.pid(), name))
    };
    // No hub answers there: what the node was started with is all that counts.
    let hub = format!("ws://127.0.0.1:{}", free_port());
    let mut node = NodeProcess::start(&scratch.dir, &hub, free_port(), &[]);
    assert_eq!(given(&node), [false; 2], "started: {PROBE_VARIABLES:?}");
    node.kill();
    node.start_again(&[]);
    assert_eq!(given(&node), [false; 2], "started again: {PROBE_VARIABLES:?}");
    node.kill();
    node.start_again(&PROBE_VARIABLES.map(|name| (name, "1")));
    assert_eq!(given(&node), [true; 2], "given by the test itself: {PROBE_VARIABLES:?}");
    node.kill();
}

/// What the engine asks a harness its version with, and what only looks like
/// it: an update itself, or another program's words.
#[test]
fn a_version_probe_is_told_by_its_program_and_its_words() {
    let asks = |line: &str| asks_a_version(&line.split(' ').map(Into::into).collect::<Vec<std::ffi::OsString>>());
    for line in [
        "/bin/cursor-agent --version",
        "node /bin/codex --version",
        "/home/a/.grok/bin/grok version",
        "node /bin/grok version",
        "/opt/grok-linux-x64 version",
        "grok update --check",
        "/venv/bin/python /home/a/.local/bin/hermes update --check",
        "/opt/pill-harnesses/managed/claude-code/2.1.358/pkg/node_modules/.bin/claude doctor",
        "/opt/claude-code/bin/claude.exe doctor",
        "node /bin/claude doctor",
        "/usr/bin/dpkg-query -S /usr/bin/claude",
        r"/usr/bin/rpm -qf --qf %{NAME}\n /usr/bin/claude",
        "/usr/bin/pacman -Qqo /usr/bin/claude",
        "/bin/bash /opt/homebrew/bin/brew --prefix",
        "/opt/homebrew/bin/brew info --cask --json=v2 claude-code",
        "/opt/homebrew/bin/brew info --formula --json=v2 opencode",
    ] {
        assert!(asks(line), "{line}");
    }
    for line in [
        "sleep 600",
        "grok",
        "version",
        "update --check",
        "grok update",
        "hermes update --yes",
        "hermes version",
        "hermes update --check now",
        "git version",
        "sh -c grok version now",
        "/home/grok/bin/tool version",
        "brew update --check",
        "cursor-agent --version now",
        "claude",
        "doctor",
        "claude update",
        "claude doctor extra",
        "claude -p doctor",
        "/home/claude/bin/tool doctor",
        "brew doctor",
        "flutter doctor",
        "dpkg -S /usr/bin/claude",
        "dpkg-query -W claude",
        "rpm -e claude",
        "pacman -S claude",
        "npm --prefix",
        "brew upgrade --cask claude-code",
        "brew info claude-code",
    ] {
        assert!(!asks(line), "{line}");
    }
}

/// What is found running is said whole: a managed harness's path alone passes
/// 70 characters, and what it was asked, the part that tells a probe, comes
/// after it. So is what started it, when that is not the node.
#[test]
fn what_runs_is_said_whole_and_with_what_started_it() {
    let claude = "/opt/pill-harnesses/managed/claude-code/2.1.358/pkg/node_modules/.bin/claude";
    assert!(claude.chars().count() > 70, "{claude}");
    let update = format!("{claude} update");
    assert_eq!(what_runs(1507, false, Some((1465, Some("pill-node".into()))), 1465, &update), format!("1507 (no thread's, parent 1465, the node): {update}"));
    assert_eq!(what_runs(1510, true, Some((1507, Some(update.clone()))), 1465, "sleep 600"), format!("1510 (a thread's, parent 1507 ({update}), node 1465): sleep 600"));
    assert_eq!(what_runs(1510, false, Some((1507, None)), 1465, &update), format!("1510 (no thread's, parent 1507 (gone), node 1465): {update}"));
    assert_eq!(what_runs(1510, false, None, 1465, &update), format!("1510 (no thread's, no parent, node 1465): {update}"));
}

/// The lines of a list that say what was done, in order, by what a member
/// would read: a message, an action and its state, where a turn began and
/// ended.
fn outline(pieces: &[pill_proto::wire::EntryFrame]) -> Vec<String> {
    joined(pieces).into_iter().filter(|line| !line.starts_with("text:") && !line.starts_with("thinking:")).collect()
}

/// What a call of a tool came to, to compare with plain words.
fn plain(outcome: &Result<String, String>) -> Result<&str, &str> {
    outcome.as_ref().map(String::as_str).map_err(String::as_str)
}

/// Why each turn that was cut says it ended.
fn cut_reasons(pieces: &[pill_proto::wire::EntryFrame]) -> Vec<String> {
    pieces
        .iter()
        .filter_map(|piece| match &piece.turn {
            Some(TurnMark::Ended { outcome: TurnOutcome::Interrupted, error, .. }) => Some(error.clone().unwrap_or_default()),
            _ => None,
        })
        .collect()
}

fn turn_starts(pieces: &[pill_proto::wire::EntryFrame]) -> usize {
    pieces.iter().filter(|piece| matches!(piece.turn, Some(TurnMark::Started { .. }))).count()
}

fn started_pids(dir: &std::path::Path) -> Vec<u32> {
    std::fs::read_dir(dir)
        .map(|entries| entries.filter_map(|entry| std::fs::read_to_string(entry.ok()?.path()).ok()?.trim().parse().ok()).collect())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_is_held_while_an_action_runs_and_given_when_it_returns() {
    let scratch = Scratch::new("steer");
    let hub = Hub::start().await;
    // The stand-in agent reads a message only between steps, and the engine
    // would stop its command to make one arrive at once.
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "8")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    // A message for the turn that is running. It is held: the hub is told
    // so. The list shows it at once, in its place below the running
    // command: what the agent does next comes under it.
    let (id, frame) = hub.turn_frame(&thread, "Now say this instead", None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let message = order.message.id.clone();
    let steer = HubFrame::Steer(pill_proto::wire::Steer { id: id.clone(), thread: thread.clone(), message: order.message, ephemeral: None, only_running: false });
    assert!(hub.order(&id, &steer).await.ok);
    hub.wait("word that the message is held", SOON, |seen| (seen.held(&thread) == [message.clone()]).then_some(())).await;
    hub.wait("the held message, in the list", SOON, |seen| message_texts(seen.list(&thread)).contains(&"Now say this instead".to_owned()).then_some(())).await;
    // The same frame again changes nothing.
    assert!(hub.send(&steer));
    tokio::time::sleep(Duration::from_secs(2)).await;
    hub.seen(|seen| {
        let lines = outline(seen.list(&thread));
        assert_eq!(
            lines[lines.len() - 2..],
            ["action:Waiting:Running".to_owned(), "message:Now say this instead".to_owned()],
            "the command runs on, the message below it: {lines:?}"
        );
        assert!(command_runs(seen, &thread, 8), "the narrated wait is the stand-in's sleep: {lines:?}");
        assert_eq!(message_texts(seen.list(&thread)), ["Start the long work", "Now say this instead"], "a held message is in the list once, already");
        assert!(seen.ended(&thread).is_empty(), "the turn was not stopped");
        assert_eq!(seen.held(&thread), std::slice::from_ref(&message), "and still held: the engine does not have it yet");
    });

    // The command returns by itself, and the message is given. The stand-in
    // agent answers every message with the words it heard.
    hub.wait("the answer to the steer", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Now say this instead")).then_some(())
    })
    .await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.turns_ended(&thread, 2, SOON).await;

    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let lines = outline(&list);
    let at = |wanted: &str| lines.iter().position(|line| line == wanted).unwrap_or_else(|| panic!("no {wanted} in {lines:?}"));
    // The command ran to its end and was not stopped. The message stayed
    // where it was sent, below the command: the command's return is said
    // in the command's own block, above it, and the answer comes below it.
    assert!(at("action:Waiting:Running") < at("message:Now say this instead"), "{lines:?}");
    // The node narrates a bare `sleep` as a wait (`Waiting`, then `Waited`);
    // the command as given rides on its first piece.
    let block_of = |label_said: &str, running: bool| {
        list.iter()
            .find(|piece| matches!(&piece.entry, Some(EntryBody::Action { label, state, .. }) if label == label_said && (*state == pill_proto::transcript::ActionState::Running) == running))
            .map(|piece| piece.block)
            .expect("the command's pieces")
    };
    assert_eq!(block_of("Waiting", true), block_of("Waited", false), "the return updates the command in place: {lines:?}");
    assert_eq!(sleep_block(&list, 8), Some(block_of("Waiting", true)), "the wait is the stand-in's `sleep 8`: {lines:?}");
    let steer_seq = list.iter().find(|piece| matches!(&piece.entry, Some(EntryBody::Message { text, .. }) if text == "Now say this instead")).unwrap().seq;
    let answer_seq = list
        .iter()
        .find(|piece| matches!(&piece.entry, Some(EntryBody::Text { text }) if text.contains("Now say this instead")))
        .expect("the answer to the steer")
        .seq;
    assert!(steer_seq < answer_seq, "the answer comes below the steer: {lines:?}");
    assert!(!lines.iter().any(|line| line.ends_with(":Failed")), "{lines:?}");
    assert_eq!(hub.seen(|seen| seen.ended(&thread)), [TurnOutcome::Completed, TurnOutcome::Completed], "{lines:?}");
    let returned = list
        .iter()
        .find(|piece| matches!(&piece.entry, Some(EntryBody::Action { label, .. }) if label == "Waited") && !piece.open)
        .and_then(|piece| piece.detail.clone())
        .expect("the command's return");
    assert_eq!(returned.exit_code, Some(0), "{returned:?}");
    assert_eq!(message_texts(&list), ["Start the long work", "Now say this instead"], "{lines:?}");
    match &list.iter().find(|piece| matches!(&piece.entry, Some(EntryBody::Message { text, .. }) if text == "Now say this instead")).unwrap().entry {
        Some(EntryBody::Message { from: MessageFrom::Member { .. }, .. }) => {}
        other => panic!("the steer is not shown as the member's: {other:?}"),
    }

    // With no action in progress a message goes at once: it is never held.
    let told = hub.seen(|seen| seen.helds.len());
    let began = Instant::now();
    hub.steer(&thread, "And one more thing").await;
    hub.wait("the answer to the second message", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("And one more thing")).then_some(())
    })
    .await;
    assert!(began.elapsed() < Duration::from_secs(4), "{:?}", began.elapsed());
    assert_eq!(hub.seen(|seen| seen.helds.len()), told, "a message that goes at once is not said to be held");
    hub.turns_ended(&thread, 3, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Start the long work", "Now say this instead", "And one more thing"]);

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// A member's message into a thread's running turn: in on a channel
/// (`via`, as the hub sends a text to a personal assistant) or written in
/// the app (`None`). Gives the message's id once the node has taken it.
async fn members_steer(hub: &Hub, thread: &pill_proto::ThreadId, text: &str, via: Option<&str>) -> String {
    let (id, frame) = hub.turn_frame(thread, text, None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let mut message = order.message;
    message.via = via.map(str::to_owned);
    let message_id = message.id.clone();
    let steer = HubFrame::Steer(pill_proto::wire::Steer { id: id.clone(), thread: thread.clone(), message, ephemeral: Some(false), only_running: false });
    let applied = hub.order(&id, &steer).await;
    assert!(applied.ok, "the message was not taken: {:?}", applied.error);
    message_id
}

/// Whether the node ever said `message` held, in what it told the hub since
/// its `since`th word of what is held.
fn ever_held(seen: &Seen, since: usize, message: &str) -> bool {
    seen.helds[since..].iter().any(|frame| frame.messages.iter().any(|id| id == message))
}

/// The block of the stand-in's `sleep` command of `secs`: its first piece
/// carries the command as given (its label is the node's narrated words,
/// `Waiting` for a bare `sleep`).
fn sleep_block(pieces: &[pill_proto::wire::EntryFrame], secs: u64) -> Option<u64> {
    let command = format!("sleep {secs}");
    pieces
        .iter()
        .find(|piece| piece.detail.as_ref().and_then(|detail| detail.input.as_ref()).and_then(|input| input.get("command")).and_then(|said| said.as_str()) == Some(command.as_str()))
        .map(|piece| piece.block)
}

/// The stand-in's `sleep` command of `secs`, still running: said running
/// (as `Waiting`) and not yet said ended.
fn command_runs(seen: &Seen, thread: &pill_proto::ThreadId, secs: u64) -> bool {
    let list = seen.list(thread);
    let Some(block) = sleep_block(list, secs) else {
        return false;
    };
    let states: Vec<(String, pill_proto::transcript::ActionState)> = list
        .iter()
        .filter(|piece| piece.block == block)
        .filter_map(|piece| match &piece.entry {
            Some(EntryBody::Action { label, state, .. }) => Some((label.clone(), *state)),
            _ => None,
        })
        .collect();
    let running = pill_proto::transcript::ActionState::Running;
    states.iter().any(|(label, state)| label == "Waiting" && *state == running) && states.iter().all(|(_, state)| *state == running)
}

/// The stand-in's foreground `sleep` command (`sleep <secs>`, whatever its
/// length; its newest), said running and not yet said ended. A steer is
/// held only while an action is in progress, and the long-tool runtime's
/// first turn puts `sleep 600 &` in the background (an action that runs,
/// then is done) before it starts this command: waiting only for the list's
/// last piece to be a running action can catch the background one, and a
/// steer that reaches the node between the two is given at once, never held.
fn foreground_runs(seen: &Seen, thread: &pill_proto::ThreadId) -> bool {
    let list = seen.list(thread);
    let foreground = |piece: &&pill_proto::wire::EntryFrame| {
        piece
            .detail
            .as_ref()
            .and_then(|detail| detail.input.as_ref())
            .and_then(|input| input.get("command"))
            .and_then(|said| said.as_str())
            .and_then(|command| command.strip_prefix("sleep "))
            .is_some_and(|secs| secs.parse::<u64>().is_ok())
    };
    let Some(block) = list.iter().rev().find(foreground).map(|piece| piece.block) else {
        return false;
    };
    let mut states = list.iter().filter(|piece| piece.block == block).filter_map(|piece| match &piece.entry {
        Some(EntryBody::Action { state, .. }) => Some(*state),
        _ => None,
    });
    let running = pill_proto::transcript::ActionState::Running;
    states.clone().next().is_some() && states.all(|state| state == running)
}

/// The 2026-12-11 incident: the member's texts to a personal assistant
/// (here, in on iMessage) waited 14 minutes behind an action in progress. A
/// message written in the app is still held while the command runs; one the
/// member sends in on a channel is not, and takes what was held ahead of it
/// along, at once, while the command still runs. The agent reads both at
/// its next step, and nothing is lost or said twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_is_not_held_behind_a_running_action() {
    let scratch = Scratch::new("steer-channel");
    let hub = Hub::start().await;
    // The stand-in reads a message only between steps, and a steer waits
    // for its command: only the hold behind an action in progress applies.
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "10"), ("ZERON_MOCK_STEER_WAITS", "1")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    // Written in the app: held while the command runs, as before.
    let in_app = members_steer(&hub, &thread, "Wait", None).await;
    hub.wait("word that the app's message is held", SOON, |seen| (seen.held(&thread) == [in_app.clone()]).then_some(())).await;

    // Texted in on a channel: not held, and what was held goes with it.
    let began = Instant::now();
    members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    assert!(began.elapsed() < Duration::from_secs(5), "released while the command runs: {:?}", began.elapsed());
    hub.seen(|seen| assert!(command_runs(seen, &thread, 10), "the command still runs: {:?}", outline(seen.list(&thread))));

    // The agent reads both at its next step; each is in the list once.
    hub.wait("the answer to the abort", SOON, |seen| (said_back(seen.list(&thread), "STOP do not place the order") > 0).then_some(())).await;
    hub.turns_ended(&thread, 1, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Place the order", "Wait", "STOP do not place the order"], "{:?}", outline(&list));
    assert_eq!((said_back(&list, "Heard: Wait"), said_back(&list, "STOP do not place the order")), (1, 1), "{:?}", joined(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Review 1, P2-3: with nothing held, the member's message from a channel
/// is given at once while an action runs (`must_hold` lets it by): the node
/// never says it held, and the agent takes it at its next step.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_with_nothing_held_is_given_at_once_during_an_action() {
    let scratch = Scratch::new("steer-channel-direct");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "8"), ("ZERON_MOCK_STEER_WAITS", "1")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, nothing held", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    let told = hub.seen(|seen| seen.helds.len());
    let message = members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    hub.seen(|seen| {
        assert!(command_runs(seen, &thread, 8), "the command still runs: {:?}", outline(seen.list(&thread)));
        assert!(!ever_held(seen, told, &message), "given at once, never held: {:?}", &seen.helds[told..]);
        assert!(seen.held(&thread).is_empty());
    });

    hub.wait("the answer to the abort", SOON, |seen| (said_back(seen.list(&thread), "STOP do not place the order") > 0).then_some(())).await;
    hub.turns_ended(&thread, 1, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Place the order", "STOP do not place the order"], "{:?}", outline(&list));
    assert_eq!(said_back(&list, "STOP do not place the order"), 1, "{:?}", joined(&list));
    hub.seen(|seen| {
        assert!(!ever_held(seen, told, &message), "{:?}", &seen.helds[told..]);
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Review 1, P1-1: the member's message from a channel, and the app's
/// message held ahead of it, go past the running action; the turn is then
/// stopped before the agent took them (the stand-in drops the steers its
/// stopped turn held, as Claude's `cancel_queued` does, and the engine its
/// unconfirmed ones). Neither is lost: both are held again, in order, start
/// no turn by themselves, and go with the member's next turn, once each.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_the_agent_never_took_is_kept_through_a_stop() {
    let scratch = Scratch::new("steer-channel-stop");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "30"), ("ZERON_MOCK_STEER_WAITS", "1")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, stopped", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    let in_app = members_steer(&hub, &thread, "Wait", None).await;
    hub.wait("word that the app's message is held", SOON, |seen| (seen.held(&thread) == [in_app.clone()]).then_some(())).await;
    let texted = members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    hub.wait("word that both went past the action", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.seen(|seen| assert!(command_runs(seen, &thread, 30), "the command still runs: {:?}", outline(seen.list(&thread))));

    // Stopped before the command returns: the agent never took either.
    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("word that both are held again, in order", SOON, |seen| (seen.held(&thread) == [in_app.clone(), texted.clone()]).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began by itself: {:?}", outline(list));
        assert_eq!((said_back(list, "Heard: Wait"), said_back(list, "STOP do not place the order")), (0, 0), "{:?}", joined(list));
        assert_eq!(seen.held(&thread), [in_app.clone(), texted.clone()], "still held for the next turn");
        assert_ne!(seen.state(&thread), Some(LiveState::Running));
    });

    // The member's next turn takes them along.
    hub.start_turn(&thread, "And now this").await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the answers to both", SOON, |seen| {
        let list = seen.list(&thread);
        (said_back(list, "Heard: Wait") > 0 && said_back(list, "STOP do not place the order") > 0).then_some(())
    })
    .await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Place the order", "Wait", "STOP do not place the order", "And now this"], "once each: {:?}", outline(&list));
    assert_eq!((said_back(&list, "Heard: Wait"), said_back(&list, "STOP do not place the order")), (1, 1), "given once each: {:?}", joined(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// The member's message from a channel, and the app's message held ahead
/// of it, go past the running action, and the node is killed before the
/// agent took either. The engine wrote both to its transcript as they were
/// given, so the node had noted them arrived; neither is lost all the same.
/// After the restart the cut turn ends, both are held again, in order, start
/// no turn by themselves, and go with the member's next turn, once each.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_the_agent_never_took_is_kept_through_a_restart() {
    let scratch = Scratch::new("steer-channel-restart");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "30"), ("ZERON_MOCK_STEER_WAITS", "1")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, restarted", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    let in_app = members_steer(&hub, &thread, "Wait", None).await;
    hub.wait("word that the app's message is held", SOON, |seen| (seen.held(&thread) == [in_app.clone()]).then_some(())).await;
    let texted = members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    hub.wait("word that both went past the action", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.seen(|seen| assert!(command_runs(seen, &thread, 30), "the command still runs: {:?}", outline(seen.list(&thread))));

    // Killed before the command returns: the agent never took either.
    node.kill();
    node.start_again(&knobs);
    hub.hellos(2, SOON).await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("word that both are held again, in order", SOON, |seen| (seen.held(&thread) == [in_app.clone(), texted.clone()]).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began by itself: {:?}", outline(list));
        assert_eq!((said_back(list, "Heard: Wait"), said_back(list, "STOP do not place the order")), (0, 0), "{:?}", joined(list));
        assert_eq!(seen.held(&thread), [in_app.clone(), texted.clone()], "still held for the next turn");
        assert_ne!(seen.state(&thread), Some(LiveState::Running));
    });

    // The member's next turn takes them along.
    hub.start_turn(&thread, "And now this").await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the answers to both", SOON, |seen| {
        let list = seen.list(&thread);
        (said_back(list, "Heard: Wait") > 0 && said_back(list, "STOP do not place the order") > 0).then_some(())
    })
    .await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Place the order", "Wait", "STOP do not place the order", "And now this"], "once each: {:?}", outline(&list));
    assert_eq!((said_back(&list, "Heard: Wait"), said_back(&list, "STOP do not place the order")), (1, 1), "given once each: {:?}", joined(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));

    // Taken now: a further restart puts neither back.
    node.stop();
    node.start_again(&knobs);
    hub.hellos(3, SOON).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty(), "nothing held again after it was taken: {:?}", seen.held(&thread));
        assert_eq!(message_texts(seen.list(&thread)), ["Place the order", "Wait", "STOP do not place the order", "And now this"]);
    });
    hub.end_thread(&thread).await;
    node.stop();
}

/// The member's message from a channel went past the running action and
/// the agent took it (its `Steered`) while the turn still runs; then the node
/// is killed. Taken, it is untaken no longer: the restart neither holds it
/// again nor gives it a second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_the_agent_took_is_not_given_again_after_a_restart() {
    let scratch = Scratch::new("steer-channel-taken-restart");
    let hub = Hub::start().await;
    // The turn goes on a minute after its command, so the node is killed
    // after the agent took the message and before the turn ends: only the
    // agent's word can have let it go.
    let knobs = [("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "5"), ("ZERON_MOCK_STEER_WAITS", "1"), ("ZERON_MOCK_AFTER_TOOL_MS", "60000")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, took it, restarted", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let told = hub.seen(|seen| seen.helds.len());
    let texted = members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    hub.wait("the agent's answer to it", SOON, |seen| (said_back(seen.list(&thread), "STOP do not place the order") > 0).then_some(())).await;
    hub.seen(|seen| assert_eq!(turn_starts(seen.list(&thread)), 1, "the turn still runs: {:?}", outline(seen.list(&thread))));

    // Started again without the minute after the command: the next turn
    // ends as soon as its own command has.
    node.kill();
    node.start_again(&knobs[..3]);
    hub.hellos(2, SOON).await;
    hub.turns_ended(&thread, 1, SOON).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        assert!(!ever_held(seen, told, &texted), "never held, before the restart or after: {:?}", &seen.helds[told..]);
        assert!(seen.held(&thread).is_empty());
    });

    hub.start_turn(&thread, "Go on").await;
    hub.turns_ended(&thread, 2, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_eq!(message_texts(&list), ["Place the order", "STOP do not place the order", "Go on"], "{:?}", outline(&list));
    assert_eq!(said_back(&list, "STOP do not place the order"), 1, "given once: {:?}", joined(&list));
    hub.seen(|seen| assert!(!ever_held(seen, told, &texted), "{:?}", &seen.helds[told..]));
    hub.end_thread(&thread).await;
    node.stop();
}

/// Review 1, P1-1, the other side: the member's message from a channel went
/// past the running action and the agent took it (its `Steered`) before the
/// turn was stopped. It is not held again, nor given a second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_the_agent_took_is_not_given_again_after_a_stop() {
    let scratch = Scratch::new("steer-channel-taken");
    let hub = Hub::start().await;
    // The turn goes on a minute after its command, with no action in
    // progress, so it can be stopped after the agent took the message.
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "5"), ("ZERON_MOCK_STEER_WAITS", "1"), ("ZERON_MOCK_AFTER_TOOL_MS", "60000")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, took it", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let told = hub.seen(|seen| seen.helds.len());
    let texted = members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    hub.wait("the agent's answer to it", SOON, |seen| (said_back(seen.list(&thread), "STOP do not place the order") > 0).then_some(())).await;

    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 1, SOON).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        assert!(!ever_held(seen, told, &texted), "never held, before the stop or after: {:?}", &seen.helds[told..]);
        assert!(seen.held(&thread).is_empty());
        assert_eq!(turn_starts(seen.list(&thread)), 1, "{:?}", outline(seen.list(&thread)));
    });

    hub.start_turn(&thread, "Go on").await;
    hub.turns_ended(&thread, 2, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Place the order", "STOP do not place the order", "Go on"], "{:?}", outline(&list));
    assert_eq!(said_back(&list, "STOP do not place the order"), 1, "given once: {:?}", joined(&list));
    hub.seen(|seen| {
        assert!(!ever_held(seen, told, &texted), "{:?}", &seen.helds[told..]);
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Review 1, P2-1: the hub's nudge held behind a running action (what B79
/// counts while it stays held) is never let go by the member's message from
/// a channel. Alone, it lets the member's message by; with the app's message
/// held behind it, the member's message takes that one along and leaves the
/// nudge held, its frame unanswered, while the command runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_leaves_the_hubs_nudge_held_behind_the_action() {
    let scratch = Scratch::new("steer-channel-nudge");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "20"), ("ZERON_MOCK_STEER_WAITS", "1")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, nudged", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let nudge = hub.hubs_steer(&thread, "Say where things stand", Some(true)).await;
    hub.wait("word that the nudge is held", SOON, |seen| (seen.held(&thread) == std::slice::from_ref(&nudge)).then_some(())).await;

    // The nudge alone is held: the member's text passes it.
    let told = hub.seen(|seen| seen.helds.len());
    let first = members_steer(&hub, &thread, "STOP the first", Some("imessage")).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    hub.seen(|seen| {
        assert!(command_runs(seen, &thread, 20), "the command still runs: {:?}", outline(seen.list(&thread)));
        assert!(!ever_held(seen, told, &first), "given at once: {:?}", &seen.helds[told..]);
        assert_eq!(seen.held(&thread), std::slice::from_ref(&nudge), "the nudge is still held");
    });
    assert!(hub.answered(&nudge).is_none(), "the nudge's frame waits for it to go");

    // The app's message held behind the nudge goes with the member's next
    // text; the nudge stays.
    let in_app = members_steer(&hub, &thread, "Wait", None).await;
    hub.wait("word that the app's message is held behind the nudge", SOON, |seen| (seen.held(&thread) == [nudge.clone(), in_app.clone()]).then_some(())).await;
    members_steer(&hub, &thread, "STOP the second", Some("imessage")).await;
    hub.wait("word that only the nudge is held", SOON, |seen| (seen.held(&thread) == std::slice::from_ref(&nudge)).then_some(())).await;
    hub.seen(|seen| assert!(command_runs(seen, &thread, 20), "the command still runs: {:?}", outline(seen.list(&thread))));
    assert!(hub.answered(&nudge).is_none(), "the nudge is still held, its frame unanswered");

    // The command returns: the agent reads each of the member's messages
    // once, and the nudge goes or misses the turn as before.
    hub.wait("the answers to the member's messages", SOON, |seen| {
        let list = seen.list(&thread);
        ["STOP the first", "Heard: Wait", "STOP the second"].iter().all(|words| said_back(list, words) > 0).then_some(())
    })
    .await;
    hub.answer_to(&nudge).await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let texts = message_texts(&list);
    for words in ["STOP the first", "Wait", "STOP the second"] {
        assert_eq!(texts.iter().filter(|text| text.as_str() == words).count(), 1, "{words} in the list once: {:?}", outline(&list));
    }
    for words in ["STOP the first", "Heard: Wait", "STOP the second"] {
        assert_eq!(said_back(&list, words), 1, "{words} read once: {:?}", joined(&list));
    }
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Review 2, P2-5: the member's message from a channel given past a hung
/// action is written to the transcript as it is given, but that is nothing
/// the agent did: the turn's quiet reports keep the `since` they had, and
/// go on as before, so B79's count toward stopping the hung action is never
/// restarted by a text.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_given_past_a_hung_action_keeps_the_turn_quiet() {
    let scratch = Scratch::new("steer-channel-quiet");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "60"), ("ZERON_MOCK_STEER_WAITS", "1")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, hung", STAND_IN).await;
    let (id, frame) = hub.turn_frame(&thread, "Place the order", Some(1500));
    assert!(hub.order(&id, &frame).await.ok);
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let quiets = |seen: &Seen| seen.quiets.iter().filter(|quiet| quiet.thread == thread).cloned().collect::<Vec<_>>();
    let first = hub.wait("a report of the quiet turn", SOON, |seen| quiets(seen).first().cloned()).await;

    let told = hub.seen(|seen| seen.helds.len());
    let texted = members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    hub.wait("the text, in the list", SOON, |seen| message_texts(seen.list(&thread)).contains(&"STOP do not place the order".to_owned()).then_some(())).await;
    let reported = hub.seen(|seen| quiets(seen).len());
    // Two reports more after the text, each a further 1.5 s of the quiet
    // that began before it.
    let later = hub.wait("two more reports after the text", SOON, |seen| quiets(seen).get(reported + 1).cloned()).await;
    hub.seen(|seen| {
        assert!(command_runs(seen, &thread, 60), "the command still runs: {:?}", outline(seen.list(&thread)));
        assert!(!ever_held(seen, told, &texted), "given past the action: {:?}", &seen.helds[told..]);
        let all = quiets(seen);
        assert!(all.iter().all(|quiet| quiet.since == first.since), "the quiet's start never moved: {all:?}");
    });
    // Two reports at least 1.5 s apart each (3000 ms); 100 ms of slack for
    // whole-millisecond rounding and report timing. The real guard against a
    // restarted quiet count is the exact `since` equality above.
    assert!(later.quiet_ms >= first.quiet_ms + 2900, "the count went on: {first:?} then {later:?}");

    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Extra Fix Round 1, P1-A: the member's message from a channel goes past
/// the running action, and the agent fails mid-action before it took it
/// (`ZERON_MOCK_FAIL_AFTER_STEER`: the turn ends `Errored` and its runtime
/// exits, which drops a message given only into the running turn). The
/// node holds it again as the failed turn ends (`settle_after_turn_end`)
/// and gives it on: it begins the next turn, and reaches the agent once.
/// That the node kept it is read from its own word of it, not from what
/// the hub was told is held: the link sends only the latest of what is held
/// for a thread (`Link::held`), so a message held and given on before the
/// link next writes is never said held to the hub at all (about 1 run in 20
/// under load). The node keeps it one of two ways: held again as the turn
/// ends (`hold_again`), or, when the engine answers the steer only after
/// the turn has failed ("ended before it could be steered"), refused and
/// held behind the action from the first (about 1 run in 200 under load).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_the_agent_never_took_is_kept_through_a_failed_turn() {
    let scratch = Scratch::new("steer-channel-failed");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[
            ("ZERON_MOCK_LONG_TOOL", "1"),
            ("ZERON_MOCK_TOOL_SECS", "6"),
            ("ZERON_MOCK_STEER_WAITS", "1"),
            ("ZERON_MOCK_FAIL_AFTER_STEER", "1"),
            ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()),
        ],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, failed", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    let texted = members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    // The agent fails with it untaken.
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    assert_eq!(ended[0], TurnOutcome::Failed, "{:?}", hub.seen(|seen| outline(seen.list(&thread))));

    // Held again, it begins the next turn of itself.
    hub.wait("the message, given to the agent in a run of its own", SOON, |_| (runs_saying_so_far(&log, "STOP do not place the order") >= 1).then_some(())).await;
    hub.turns_ended(&thread, 2, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(turn_starts(&list), 2, "{:?}", outline(&list));
    assert_eq!(message_texts(&list), ["Place the order", "STOP do not place the order"], "once each: {:?}", outline(&list));
    assert_eq!(runs_saying(&log, "STOP do not place the order"), 1, "given once: {:?}", runs_logged(&log));
    assert_eq!(said_back(&list, "STOP do not place the order"), 0, "never also given into a runtime: {:?}", joined(&list));
    kept_by_node(&node, "held again as the failed turn ended, or held as the steer was refused", &texted).await;
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert_eq!(seen.ended(&thread), [TurnOutcome::Failed, TurnOutcome::Completed]);
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Why the node holds again a message given past an action that the agent
/// never took, as its log says it (`hold_again`): as a turn that ended of
/// itself is settled with its run gone (`settle_after_turn_end`), or once
/// the turn is over and its engine idle (`hold_untaken`).
const HELD_AGAIN: &str = "a message given past an action that the agent never took: held again";
const HELD_AS_THE_TURN_ENDED: &str = "the turn ended of itself before the agent took it";
const HELD_ONCE_THE_ENGINE_IS_IDLE: &str = "the turn is over and its engine idle";

/// The node's log lines that say it held `message` again, and why.
fn held_again_lines(node: &NodeProcess, message: &str) -> Vec<String> {
    node.log().lines().filter(|line| line.contains(message) && line.contains(HELD_AGAIN)).map(str::to_owned).collect()
}

/// A turn ends `Completed` with the member's message from a channel given
/// past its action and still untaken (`ZERON_MOCK_UNTAKEN_STEER`), and with
/// the turn's end its run stops at a gate (`ZERON_MOCK_UNTAKEN_GATE`): the
/// node settles the turn's end with the run still up. Before the run
/// exits (`exit`) or takes it (`park`), the gate is opened only once the
/// hub has the turn's end: the node settles that end
/// (`settle_after_turn_end`) in the same pass of the thread's task that
/// sends it, before that task reads anything the run does past the gate,
/// so it is settled first. For `park` that order is fixed; for `exit` it
/// holds in practice only: `settle_after_turn_end` reads whether the run
/// is up (`has_process`) straight from the engine, not from the task's
/// stream, so it relies on that pass finishing before the hub's round
/// trip, the gate file's write and the mock's poll of it (at most 20 ms)
/// let the run exit. (The thread is said `Running`, never
/// `Warm`, while the run waits there: the engine keeps its session working
/// while a steer it accepted is still to be taken, and so nothing holds
/// the message again meanwhile.) With
/// `short_after_idle`, that turn is not the run's first: a first turn runs
/// its command whole, the run then sits idle past the node's grace for it
/// (`UNCONFIRMED_IDLE_GRACE`), and a second, short turn ends as the steer
/// reaches it. With `lazy`, the stand-in is a lazy harness (Hill-Climb
/// Wave 14B): a first turn runs whole, its session then counts a
/// compaction (the node stopped and started again), "Place the order" is
/// told the note for it, and, as the command runs, the note is kept as
/// told before that compaction, so the member's message is told it. Returns
/// the scratch, the prompt log, the hub, the node, the thread and the
/// message's id, the thread at rest and the gate open.
async fn completed_with_a_steer_untaken(name: &str, end: &str, short_after_idle: bool, lazy: bool) -> (Scratch, std::path::PathBuf, Hub, NodeProcess, pill_proto::ThreadId, String) {
    let scratch = Scratch::new(name);
    let log = scratch.dir.join("prompts.jsonl");
    let gate = scratch.dir.join("untaken-gate");
    let hub = Hub::start().await;
    let (log_path, gate_path) = (log.to_str().unwrap().to_owned(), gate.to_str().unwrap().to_owned());
    let mut env = vec![
        ("ZERON_MOCK_LONG_TOOL", "1"),
        // Long enough for the steer to arrive while it runs; short, as
        // every new run's first turn runs it whole.
        ("ZERON_MOCK_TOOL_SECS", if short_after_idle { "3" } else { "8" }),
        ("ZERON_MOCK_STEER_WAITS", "1"),
        ("ZERON_MOCK_UNTAKEN_STEER", end),
        ("ZERON_MOCK_UNTAKEN_GATE", gate_path.as_str()),
        ("ZERON_MOCK_PROMPT_LOG", log_path.as_str()),
    ];
    if lazy {
        env.push(("PILL_LAZY_TOOL_HARNESSES", STAND_IN));
    }
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    hub.hellos(1, SOON).await;
    let thread = hub.create(&format!("Assistant, completed then {end}"), STAND_IN).await;
    let mut turns = 0;
    if lazy {
        hub.tools(&thread, vec![tool("thread_register", "Says what the thread does."), tool("record_rows", "Reads the registered rows.")]).await;
        hub.start_turn(&thread, "Look at the basket first").await;
        turns += 1;
        hub.turns_ended(&thread, turns, SOON).await;
        node.stop();
        set_merge(&node, &thread, "$.compactions", "1");
        node.start_again(&env);
        hub.hellos(2, SOON).await;
    }
    hub.start_turn(&thread, "Place the order").await;
    turns += 1;
    if short_after_idle {
        // The first turn runs its command whole, with no steer; its run
        // stays up, idle, longer than the grace and a second more.
        hub.turns_ended(&thread, 1, SOON).await;
        hub.wait("the thread warm, its run idle", SOON, |seen| (seen.state(&thread) == Some(LiveState::Warm)).then_some(())).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        // Given by the run's mailbox; "long" has it run its command again.
        hub.start_turn(&thread, "Run the long check").await;
        turns += 1;
    }
    hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    if lazy {
        let placed = runs_logged(&log).last().unwrap()["prompt"].as_str().unwrap().to_owned();
        assert_eq!(placed.matches(SCHEMAS_SAID).count(), 1, "the turn after the compaction is told: {placed}");
        set_lazy_told_at(&node, &thread, 0);
    }

    let texted = members_steer(&hub, &thread, "STOP do not place the order", Some("imessage")).await;
    // The agent ends its turn of itself with it untaken; the run waits.
    let ended = hub.turns_ended(&thread, turns, SOON).await;
    assert_eq!(ended[turns - 1], TurnOutcome::Completed, "{:?}", hub.seen(|seen| outline(seen.list(&thread))));
    assert!(held_again_lines(&node, &texted).is_empty(), "not held again while the run is still up:\n{}", node.log_tail());
    std::fs::write(&gate, "go").unwrap();
    (scratch, log, hub, node, thread, texted)
}

/// Review 1 P2-3 (Completed, run exiting): the agent ends its turn
/// `Completed` with the member's message from a channel untaken, and its run
/// exits after, which drops a message given only into the running turn.
/// The node settled the turn's end with the run still up (the ledger kept,
/// `settle_after_turn_end`), so it is the fallback once the run is gone
/// (`hold_untaken`) that holds it again: it begins the next turn, and
/// reaches the agent exactly once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_untaken_by_a_completed_turn_whose_run_exits_is_given_once() {
    const STOP: &str = "STOP do not place the order";
    let (_scratch, log, hub, mut node, thread, texted) = completed_with_a_steer_untaken("steer-channel-completed-exit", "exit", false, false).await;

    hub.wait("the message, given to the agent in a run of its own", SOON, |_| (runs_saying_so_far(&log, STOP) >= 1).then_some(())).await;
    hub.turns_ended(&thread, 2, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(turn_starts(&list), 2, "{:?}", outline(&list));
    assert_eq!(message_texts(&list), ["Place the order", STOP], "once each: {:?}", outline(&list));
    assert_eq!(runs_saying(&log, STOP), 1, "given once: {:?}", runs_logged(&log));
    assert_eq!(said_back(&list, STOP), 0, "never also given into a runtime: {:?}", joined(&list));
    let held = held_again_lines(&node, &texted);
    assert_eq!(held.len(), 1, "held again once:\n{}", node.log_tail());
    assert!(held[0].contains(HELD_ONCE_THE_ENGINE_IS_IDLE), "by the fallback once the run was gone, not as the turn ended: {held:?}");
    assert!(!held[0].contains(HELD_AS_THE_TURN_ENDED), "{held:?}");
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert_eq!(seen.ended(&thread), [TurnOutcome::Completed, TurnOutcome::Completed], "completed, never failed");
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Review 1 P2-3 (Completed, run parked): the agent ends its turn
/// `Completed` with the member's message from a channel untaken, and its
/// run parks, then takes it as its next turn, as a parked runtime reads its
/// mailbox. The node kept the ledger as the turn ended (its run still up,
/// `settle_after_turn_end`) and never holds it again (`hold_untaken`): the
/// parked runtime's word that it took it settles it, and it reaches the
/// agent exactly once, in that runtime and never in a run of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_untaken_by_a_completed_turn_whose_run_parks_is_not_held_again() {
    const STOP: &str = "STOP do not place the order";
    let (_scratch, log, hub, mut node, thread, texted) = completed_with_a_steer_untaken("steer-channel-completed-park", "park", false, false).await;

    hub.wait("the message, taken by the parked runtime", SOON, |seen| (said_back(seen.list(&thread), STOP) >= 1).then_some(())).await;
    hub.turns_ended(&thread, 2, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    // Past the engine's idle grace, more than once: still never held again.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Place the order", STOP], "once each: {:?}", outline(&list));
    assert_eq!(said_back(&list, STOP), 1, "taken once by the parked runtime: {:?}", joined(&list));
    assert_eq!(runs_saying(&log, STOP), 0, "never given in a run of its own: {:?}", runs_logged(&log));
    assert!(held_again_lines(&node, &texted).is_empty(), "never held again:\n{}", node.log_tail());
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert_eq!(seen.ended(&thread), [TurnOutcome::Completed, TurnOutcome::Completed], "completed, never failed");
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Review 1 N1, end to end, for a run that parks: the run sat idle past
/// the grace (`UNCONFIRMED_IDLE_GRACE`), then a short turn (its command cut
/// as the steer reaches it) ends `Completed` with the member's message from
/// a channel untaken, and its run parks: the parked runtime takes it from
/// its mailbox, the node never holds it again, and it reaches the agent
/// exactly once. This does not pin the grace: the engine keeps its session
/// `Working` while a steer it accepted is still owed, so the grace never
/// comes into play here. The grace itself, counted afresh from a turn's
/// edges however short the turn, is pinned deterministically by
/// `threads::unconfirmed::a_short_turn_between_two_seconds_after_an_idle_while_gets_the_whole_grace`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_untaken_by_a_short_turn_after_a_warm_idle_whose_run_parks_is_taken_once() {
    const STOP: &str = "STOP do not place the order";
    let (_scratch, log, hub, mut node, thread, texted) = completed_with_a_steer_untaken("steer-channel-short-after-idle", "park", true, false).await;

    hub.wait("the message, taken by the parked runtime", SOON, |seen| (said_back(seen.list(&thread), STOP) >= 1).then_some(())).await;
    hub.turns_ended(&thread, 3, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    // Past the engine's idle grace, more than once: still never held again.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Place the order", "Run the long check", STOP], "once each: {:?}", outline(&list));
    assert_eq!(said_back(&list, STOP), 1, "taken once by the parked runtime: {:?}", joined(&list));
    assert_eq!(runs_saying(&log, STOP), 0, "never given in a run of its own: {:?}", runs_logged(&log));
    assert!(held_again_lines(&node, &texted).is_empty(), "never held again:\n{}", node.log_tail());
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert_eq!(seen.ended(&thread), [TurnOutcome::Completed, TurnOutcome::Completed, TurnOutcome::Completed], "completed, never failed");
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Wait until the node's log says it kept `message`, given past an action
/// the agent never took: held again as the turn ended (`hold_again`), or
/// held behind the action as the engine refused it into a turn that had
/// ended. A line of either word naming the message.
async fn kept_by_node(node: &NodeProcess, what: &str, message: &str) {
    const KEPT: [&str; 2] = [
        HELD_AGAIN,
        "the member's message from a channel could not go past the action into the running turn: held behind it",
    ];
    let began = Instant::now();
    while !node.log().lines().any(|line| line.contains(message) && KEPT.iter().any(|word| line.contains(word))) {
        assert!(began.elapsed() < SOON, "{what}: never logged\n{}", node.log_tail());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Wait until the node's log says `line`.
async fn logged(node: &NodeProcess, what: &str, line: &str) {
    let began = Instant::now();
    while !node.log().contains(line) {
        assert!(began.elapsed() < SOON, "{what}: never logged\n{}", node.log_tail());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Extra Fix Round 1, P1-B: an update of the agent's harness is accepted
/// while its command runs (`PILL_TEST_UPDATE_FILE`), so the engine refuses
/// every steer into the running turn. The member's message from a channel
/// cannot go past the action: given at once (`app_ahead` false) or with
/// the app's message held ahead of it (`app_ahead`), it falls back to held
/// behind the action, tried there once and never again on each pass of the
/// thread's loop. Once the action returns it goes on, and once the update
/// is done (the run let go of the harness) each message reaches the agent
/// once.
async fn refused_past_the_action_while_an_update_is_pending(name: &str, app_ahead: bool) {
    const STOP: &str = "STOP do not place the order";
    const WAIT: &str = "Wait for my word";
    let scratch = Scratch::new(name);
    let log = scratch.dir.join("prompts.jsonl");
    let update = scratch.dir.join("update");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[
            ("ZERON_MOCK_LONG_TOOL", "1"),
            ("ZERON_MOCK_TOOL_SECS", "10"),
            ("ZERON_MOCK_STEER_WAITS", "1"),
            ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()),
            ("PILL_TEST_UPDATE_FILE", update.to_str().unwrap()),
        ],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, update pending", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let mut expect = Vec::new();
    if app_ahead {
        let in_app = members_steer(&hub, &thread, WAIT, None).await;
        hub.wait("word that the app's message is held", SOON, |seen| (seen.held(&thread) == [in_app.clone()]).then_some(())).await;
        expect.push(in_app);
    }
    std::fs::write(&update, "mock").unwrap();
    logged(&node, "the update, pending", "test knob: an update of the stand-in harness is pending").await;

    let texted = members_steer(&hub, &thread, STOP, Some("imessage")).await;
    expect.push(texted);
    hub.wait("word that it is held behind the action", SOON, |seen| (seen.held(&thread) == expect).then_some(())).await;
    // Several passes of the thread's loop: it stays held, and was tried past
    // the action once.
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        assert!(command_runs(seen, &thread, 10), "the command still runs: {:?}", outline(seen.list(&thread)));
        assert_eq!(seen.held(&thread), expect, "still held behind the action");
    });
    let tried = |node: &NodeProcess| {
        let log = node.log();
        (
            log.matches("could not go past the action into the running turn: held behind it").count(),
            log.matches("could not go past the action: it waits for the action to return").count(),
            log.matches("a held message could not be given: trying again").count(),
        )
    };
    let once = if app_ahead { (0, 1, 0) } else { (1, 0, 0) };
    assert_eq!(tried(&node), once, "tried past the action once, never again:\n{}", node.log_tail());
    assert_eq!((runs_saying_so_far(&log, STOP), said_back(hub.seen(|seen| seen.list(&thread).to_vec()).as_slice(), STOP)), (0, 0));

    // The command returns: the turn ends, its run lets go of the harness,
    // the update is done, and what was held reaches the agent.
    logged(&node, "the update, done", "test knob: the update of the stand-in harness is done").await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    let given = |words: &str, list: &[pill_proto::wire::EntryFrame]| runs_saying(&log, words) + said_back(list, words);
    hub.wait("the member's message, given to the agent", SOON, |seen| (runs_saying_so_far(&log, STOP) + said_back(seen.list(&thread), STOP) >= 1).then_some(())).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(given(STOP, &list), 1, "given once: {:?}\n{:?}", runs_logged(&log), joined(&list));
    let mut texts = vec!["Place the order"];
    if app_ahead {
        assert_eq!(given(WAIT, &list), 1, "given once: {:?}\n{:?}", runs_logged(&log), joined(&list));
        texts.push(WAIT);
    }
    texts.push(STOP);
    assert_eq!(message_texts(&list), texts, "once each: {:?}", outline(&list));
    assert_eq!(tried(&node), once, "never tried again after the action:\n{}", node.log_tail());
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// The member's message from a channel, sent again only for the running
/// turn (`only_running`), is refused past the action by a pending update of
/// the harness: it is handed back to the hub, which carries it on. A restart
/// of the node never holds it again (it went past the action and was kept as
/// untaken), nor gives it beside the hub's copy, then or in a later turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_handed_back_when_refused_past_the_action_is_not_held_after_a_restart() {
    const STOP: &str = "STOP do not place the order";
    let scratch = Scratch::new("steer-channel-handed-back-restart");
    let log = scratch.dir.join("prompts.jsonl");
    let update = scratch.dir.join("update");
    let hub = Hub::start().await;
    let knobs = [
        ("ZERON_MOCK_LONG_TOOL", "1"),
        ("ZERON_MOCK_TOOL_SECS", "10"),
        ("ZERON_MOCK_STEER_WAITS", "1"),
        ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()),
        ("PILL_TEST_UPDATE_FILE", update.to_str().unwrap()),
    ];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Assistant, handed back", STAND_IN).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())
    })
    .await;
    std::fs::write(&update, "mock").unwrap();
    logged(&node, "the update, pending", "test knob: an update of the stand-in harness is pending").await;

    let (id, frame) = hub.turn_frame(&thread, STOP, None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let mut message = order.message;
    message.via = Some("imessage".into());
    let steer = HubFrame::Steer(pill_proto::wire::Steer { id: id.clone(), thread: thread.clone(), message, ephemeral: Some(false), only_running: true });
    let applied = hub.order(&id, &steer).await;
    assert!(!applied.ok, "handed back to the hub, refused past the action:\n{}", node.log_tail());
    hub.seen(|seen| assert!(seen.held(&thread).is_empty(), "never held: {:?}", seen.held(&thread)));

    node.kill();
    std::fs::remove_file(&update).unwrap();
    node.start_again(&knobs);
    hub.hellos(2, SOON).await;
    hub.turns_ended(&thread, 1, SOON).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| assert!(seen.held(&thread).is_empty(), "not held again after the restart: {:?}", seen.held(&thread)));

    hub.start_turn(&thread, "Go on").await;
    hub.turns_ended(&thread, 2, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_eq!((runs_saying(&log, STOP), said_back(&list, STOP)), (0, 0), "never given by the node: {:?}\n{:?}", runs_logged(&log), joined(&list));
    hub.seen(|seen| assert!(seen.held(&thread).is_empty()));
    hub.end_thread(&thread).await;
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_from_a_channel_refused_past_the_action_by_a_pending_update_waits_behind_it() {
    refused_past_the_action_while_an_update_is_pending("steer-channel-update", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn messages_held_with_the_members_from_a_channel_refused_past_the_action_by_a_pending_update_wait_behind_it() {
    refused_past_the_action_while_an_update_is_pending("steer-channel-update-ahead", true).await;
}

/// B67: what the hub sends of itself only goes into a turn that runs. Held
/// while an action runs, then the member stops the turn: the reminder
/// (`ephemeral: Some(true)`) is dropped, and an ask's answer (`Some(false)`)
/// is handed back to the hub (its frame answered not done), never kept for
/// a next turn nor starting one. Either arriving after the stop misses it
/// the same way, and a restart of the node never brings one back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_hands_the_hubs_durable_message_back_and_drops_its_reminder() {
    let scratch = Scratch::new("steer-durable");
    let pids = scratch.dir.join("pids");
    std::fs::create_dir_all(&pids).unwrap();
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "20"), ("ZERON_MOCK_PID_DIR", pids.to_str().unwrap())],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Answered, reminded, then stopped", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    // An ask's answer, then a reminder: both the hub's own, both held while
    // the command runs, and neither frame answered yet.
    let answer = hub.hubs_steer(&thread, "What happened: the member answered your ask", Some(false)).await;
    let reminder = hub.hubs_steer(&thread, "Register what you are doing", Some(true)).await;
    hub.wait("word that both are held", SOON, |seen| (seen.held(&thread) == [answer.clone(), reminder.clone()]).then_some(())).await;
    assert!(hub.answered(&answer).is_none() && hub.answered(&reminder).is_none(), "a held message's frame is answered once it goes");

    // The member stops the turn: the reminder is dropped, the answer handed
    // back, and nothing is left held.
    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 1, SOON).await;
    let back = hub.answer_to(&answer).await;
    assert!(!back.ok, "the answer is handed back to the hub: {back:?}");
    assert!(hub.answer_to(&reminder).await.ok, "the reminder is dropped");
    hub.wait("word that nothing is held", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;

    // After the stop: a reminder is dropped, an answer handed back, and
    // neither starts a turn.
    let late_reminder = hub.hubs_steer(&thread, "Anything new", Some(true)).await;
    let late_answer = hub.hubs_steer(&thread, "What happened: another answer", Some(false)).await;
    assert!(hub.answer_to(&late_reminder).await.ok);
    assert!(!hub.answer_to(&late_answer).await.ok);
    tokio::time::sleep(Duration::from_secs(5)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began by itself: {:?}", outline(list));
        assert_eq!(message_texts(list), ["Start the long work"], "nothing of the hub's own was given: {:?}", outline(list));
        assert!(seen.held(&thread).is_empty());
    });

    // A restart of the node brings none of them back.
    node.stop();
    node.start_again(&[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(2, SOON).await;
    hub.start_turn(&thread, "Go on").await;
    hub.wait("the thread at rest", SOON, |seen| {
        (seen.ended(&thread).len() >= 2 && seen.state(&thread) != Some(LiveState::Running)).then_some(())
    })
    .await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Start the long work", "Go on"], "nothing of the hub's own came back: {:?}", outline(&list));

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// The member's message on a line, sent only for a running turn
/// (`only_running`), while the turn's command runs in a harness a steer would
/// stop: held, its frame unanswered. The command returned, it goes into that
/// turn, answered then. The turn stopped, or cut with the node, before that,
/// it is handed back to the hub, which answers it on its line: the node keeps
/// it for no other turn and begins none with it, after a restart either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_message_held_behind_a_command_goes_into_its_turn_or_back_to_the_hub() {
    const TEXT: &str = "And book the dentist";
    for how in ["returns", "stopped", "cut"] {
        let scratch = Scratch::new(&format!("line-held-{how}"));
        let hub = Hub::start().await;
        let secs = if how == "returns" { "10" } else { "60" };
        let env = [("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", secs), ("ZERON_MOCK_AFTER_TOOL_MS", "10000")];
        let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
        hub.hellos(1, SOON).await;
        let thread = hub.create("Assistant", STAND_IN).await;
        hub.start_turn(&thread, "Plan my day").await;
        hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;

        let (id, frame) = hub.turn_frame(&thread, TEXT, None);
        let HubFrame::StartTurn(order) = frame else { unreachable!() };
        let mut message = order.message;
        message.via = Some("imessage".into());
        let texted = message.id.clone();
        assert!(hub.send(&HubFrame::Steer(pill_proto::wire::Steer { id, thread: thread.clone(), message, ephemeral: Some(false), only_running: true })));
        hub.wait("word that it is held", SOON, |seen| (seen.held(&thread) == [texted.clone()]).then_some(())).await;
        assert!(hub.answered(&texted).is_none(), "{how}: its frame is answered once it goes");

        match how {
            "stopped" => hub.interrupt(&thread).await,
            "cut" => {
                node.kill();
                node.start_again(&env);
                hub.hellos(2, SOON).await;
            }
            _ => {}
        }
        let answer = hub.answer_to(&texted).await;
        assert_eq!(answer.ok, how == "returns", "{how}: {answer:?}\n{}", node.log_tail());
        hub.turns_ended(&thread, 1, SOON).await;
        // Had it been kept, it would begin a turn by now.
        tokio::time::sleep(Duration::from_secs(4)).await;
        hub.seen(|seen| {
            let list = seen.list(&thread);
            let texts = message_texts(list);
            assert_eq!(turn_starts(list), 1, "{how}: no turn began by itself: {:?}", outline(list));
            assert!(seen.held(&thread).is_empty(), "{how}: nothing is kept: {:?}", seen.held(&thread));
            if how == "returns" {
                assert_eq!((texts, said_back(list, TEXT)), (vec!["Plan my day".to_owned(), TEXT.to_owned()], 1), "given once: {:?}", outline(list));
            } else {
                assert_eq!((texts, said_back(list, TEXT)), (vec!["Plan my day".to_owned()], 0), "{how}: never in the list: {:?}", outline(list));
            }
            assert!(seen.faults.is_empty(), "{how}: {:?}", seen.faults);
        });
        hub.end_thread(&thread).await;
        node.stop();
    }
}

/// B67: an ask's answer held while the turn's command runs, whose turn then
/// ends of itself (the command was its last step): it goes into that turn
/// if the turn still runs when the command returns, else it is handed back
/// (`Applied { ok: false }`). Either way its frame is answered once, no turn
/// begins for it, and it is in the list at most once.
///
/// The command returns when the test ends its process, only once the
/// answer is held: a command timed to return of itself (it was 3s) could
/// return under a loaded full-suite run before the answer reached the
/// node, so the answer was never held and the wait for it timed out.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_answer_whose_turn_ends_of_itself_starts_no_turn() {
    let scratch = Scratch::new("steer-held-end");
    let pids = scratch.dir.join("pids");
    std::fs::create_dir_all(&pids).unwrap();
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[
            ("ZERON_MOCK_LONG_TOOL", "1"),
            ("ZERON_MOCK_TOOL_SECS", "600"),
            ("ZERON_MOCK_STEER_WAITS", "1"),
            ("ZERON_MOCK_PID_DIR", pids.to_str().unwrap()),
        ],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Held, then ended", STAND_IN).await;
    hub.start_turn(&thread, "Start the short work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let answer = hub.hubs_steer(&thread, "What happened: the member answered your ask", Some(false)).await;
    hub.wait("word that it is held", SOON, |seen| (seen.held(&thread) == std::slice::from_ref(&answer)).then_some(())).await;
    assert!(hub.answered(&answer).is_none(), "a held message's frame is answered once it goes");

    // The command returns now, of itself as far as the agent knows: its
    // process ends and the turn ends with it (the command's last step).
    let command: u32 = hub
        .wait("the command's process id", SOON, |_| {
            std::fs::read_to_string(pids.join("Start-the-short-work.fg.pid")).ok()?.trim().parse().ok()
        })
        .await;
    assert!(alive(command), "the command still runs while the answer is held");
    // SAFETY: a plain signal to the `sleep` this test's stand-in agent started.
    unsafe { libc::kill(command as i32, libc::SIGTERM) };

    let applied = hub.answer_to(&answer).await;
    hub.wait("the thread at rest", SOON, |seen| {
        (!seen.ended(&thread).is_empty() && seen.state(&thread) != Some(LiveState::Running) && seen.held(&thread).is_empty()).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began for it: {:?}", outline(list));
        let given = message_texts(list).iter().filter(|t| t.as_str() == "What happened: the member answered your ask").count();
        if applied.ok {
            assert_eq!(given, 1, "given into the turn once: {:?}", outline(list));
        } else {
            assert_eq!(given, 0, "handed back, never given: {:?}", outline(list));
        }
        assert!(seen.held(&thread).is_empty());
    });
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// B67: the hub's own message for a turn that has ended of itself (the
/// record still had it running) starts no turn on the node: an ask's answer
/// is noted and handed back to the hub, a reminder dropped, and a restart
/// never brings either back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hubs_own_message_after_a_turn_ended_of_itself_starts_no_turn() {
    let scratch = Scratch::new("steer-ended");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Its turn ended of itself", STAND_IN).await;
    hub.start_turn(&thread, "Say hello").await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;

    let answer = hub.hubs_steer(&thread, "What happened: the member answered your ask", Some(false)).await;
    let reminder = hub.hubs_steer(&thread, "Register what you are doing", Some(true)).await;
    let back = hub.answer_to(&answer).await;
    assert!(!back.ok, "handed back to the hub: {back:?}");
    assert!(back.error.as_deref().is_some_and(|why| why.contains("not running")), "{back:?}");
    assert!(hub.answer_to(&reminder).await.ok, "a reminder only for that turn is dropped");
    tokio::time::sleep(Duration::from_secs(5)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began: {:?}", outline(list));
        assert_eq!(message_texts(list), ["Say hello"], "{:?}", outline(list));
        assert!(seen.held(&thread).is_empty(), "nothing is held for a next turn");
    });

    node.stop();
    node.start_again(&[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(2, SOON).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "a restart starts nothing: {:?}", outline(list));
        assert_eq!(message_texts(list), ["Say hello"], "nothing came back: {:?}", outline(list));
        assert!(seen.held(&thread).is_empty());
    });
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// The thread that asks the questions in the B112 tests: another thread's.
fn asker() -> pill_proto::ThreadId {
    "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap()
}

/// B112: another thread's question for a running turn (`ephemeral:
/// Some(true)`, from that thread) only goes into that turn. Held while its
/// command runs, then the member stops the turn: the question is dropped
/// (its frame answered, never handed back: the record gives the question
/// back unanswered), never shown in the list, never kept for the next turn.
/// Another thread's durable message (`Some(false)`) held beside it stays
/// queued as before, and goes into the next turn. A question arriving
/// after the stop, or after the turn has ended of itself, is dropped too,
/// and begins no turn, though the thread still holds its token. A restart
/// brings none back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_question_for_a_turn_is_dropped_when_that_turn_ends_and_never_reaches_the_next() {
    let scratch = Scratch::new("steer-peer-question");
    let pids = scratch.dir.join("pids");
    std::fs::create_dir_all(&pids).unwrap();
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "20"), ("ZERON_MOCK_PID_DIR", pids.to_str().unwrap())],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Asked, then stopped", STAND_IN).await;
    let asker = asker();
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    // Another thread's question for this turn, and its durable message
    // behind it: both held while the command runs.
    let question = hub.peers_steer(&thread, &asker, "Which month did you pick", Some(true)).await;
    let durable = hub.peers_steer(&thread, &asker, "Use the March figures", Some(false)).await;
    hub.wait("word that both are held", SOON, |seen| (seen.held(&thread) == [question.clone(), durable.clone()]).then_some(())).await;
    assert!(hub.answer_to(&question).await.ok, "the question is taken for the running turn");
    assert!(hub.answer_to(&durable).await.ok);
    // The durable one is in the list from now; the question, which can
    // miss its turn, goes in only once it arrives.
    hub.wait("the durable message, in the list", SOON, |seen| message_texts(seen.list(&thread)).contains(&"Use the March figures".to_owned()).then_some(())).await;
    hub.seen(|seen| assert!(!message_texts(seen.list(&thread)).contains(&"Which month did you pick".to_owned()), "a held question is not in the list: {:?}", outline(seen.list(&thread))));

    // The member stops the turn: the question is dropped, the durable
    // message stays queued and starts nothing by itself.
    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("word that only the durable message is held", SOON, |seen| (seen.held(&thread) == [durable.clone()]).then_some(())).await;

    // A question sent before the asker heard of the stop arrives after it:
    // dropped, and it begins no turn, though the thread still has its token.
    let late = hub.peers_steer(&thread, &asker, "And which year", Some(true)).await;
    assert!(hub.answer_to(&late).await.ok, "a question for a turn that is over is dropped, not refused");
    tokio::time::sleep(Duration::from_secs(5)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began by itself: {:?}", outline(list));
        assert_eq!(message_texts(list), ["Start the long work", "Use the March figures"], "no question was given: {:?}", outline(list));
        assert_eq!(seen.held(&thread), std::slice::from_ref(&durable), "the durable message is still queued, and no question");
        assert_ne!(seen.state(&thread), Some(LiveState::Running));
    });

    // The member sends again: the durable message goes into that turn, and
    // neither question does.
    hub.start_turn(&thread, "And now this").await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the answer to the durable message", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Use the March figures")).then_some(())
    })
    .await;
    hub.wait("the thread at rest", SOON, |seen| {
        let starts = turn_starts(seen.list(&thread));
        (starts >= 2 && seen.ended(&thread).len() >= starts && seen.state(&thread) != Some(LiveState::Running)).then_some(())
    })
    .await;

    // A question for a turn that has ended of itself is dropped the same
    // way: the turn just ended, so the thread still holds its token, and
    // before B112 the question began a turn of its own.
    let starts = hub.seen(|seen| turn_starts(seen.list(&thread)));
    let after_end = hub.peers_steer(&thread, &asker, "Did that work", Some(true)).await;
    assert!(hub.answer_to(&after_end).await.ok);
    tokio::time::sleep(Duration::from_secs(5)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), starts, "no turn began for the question: {:?}", outline(list));
        assert!(seen.held(&thread).is_empty(), "nothing kept for a next turn");
    });

    // A restart brings no question back.
    node.stop();
    node.start_again(&[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(2, SOON).await;
    hub.start_turn(&thread, "Go on").await;
    hub.wait("the thread at rest", SOON, |seen| {
        let list = seen.list(&thread);
        let asked = list.iter().position(|piece| matches!(&piece.entry, Some(EntryBody::Message { text, .. }) if text == "Go on"))?;
        (kinds(&list[asked..]).iter().any(|word| word.starts_with("ended:")) && seen.state(&thread) != Some(LiveState::Running)).then_some(())
    })
    .await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let texts = message_texts(&list);
    for asked in ["Which month did you pick", "And which year", "Did that work"] {
        assert!(!texts.contains(&asked.to_owned()), "{asked:?} never reached a turn: {:?}", outline(&list));
    }
    assert_eq!(texts.iter().filter(|text| text.as_str() == "Use the March figures").count(), 1, "the durable message, once: {:?}", outline(&list));

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// B112: a question another thread asked for a turn, held when the node
/// crashed, is dropped at start, never held for the next turn: the record
/// closed it when the cut turn ended, and given into the next turn it would
/// arrive as a question nobody waits on. Another thread's durable message
/// held beside it is held for the next turn, as the member's is, and goes
/// into the turn the hub asks for again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_question_held_when_the_node_crashed_is_dropped_at_start() {
    let scratch = Scratch::new("steer-peer-crash");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Asked, then the node crashed", STAND_IN).await;
    let asker = asker();
    let first = hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let durable = hub.peers_steer(&thread, &asker, "Use the March figures", Some(false)).await;
    let question = hub.peers_steer(&thread, &asker, "Which month did you pick", Some(true)).await;
    hub.wait("word that both are held", SOON, |seen| (seen.held(&thread) == [durable.clone(), question.clone()]).then_some(())).await;
    // Long enough for the engine to have written the thread down.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    node.kill();

    node.start_again(&[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "2")]);
    hub.hellos(2, SOON).await;
    hub.turns_ended(&thread, 1, SOON).await;
    // Only the durable message is held again; the question is gone.
    hub.wait("word again that only the durable message is held", SOON, |seen| {
        (seen.held(&thread) == [durable.clone()] && seen.helds.len() >= 2).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began by itself: {:?}", outline(list));
        assert_eq!(seen.held(&thread), std::slice::from_ref(&durable), "the question is not held for the next turn");
    });

    // The hub asks for the cut turn again: the durable message goes in
    // behind it, the question never does.
    hub.start_turn_again(&thread, &first, "Start the long work").await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the answer to the durable message", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Use the March figures")).then_some(())
    })
    .await;
    hub.wait("the thread at rest", SOON, |seen| {
        let starts = turn_starts(seen.list(&thread));
        (seen.ended(&thread).len() >= starts && seen.state(&thread) != Some(LiveState::Running)).then_some(())
    })
    .await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let texts = message_texts(&list);
    assert!(!texts.contains(&"Which month did you pick".to_owned()), "the question never reached a turn: {:?}", outline(&list));
    assert!(!joined(&list).iter().any(|line| line.starts_with("text:") && line.contains("Which month did you pick")), "nor was it answered: {:?}", outline(&list));
    assert_eq!(texts.iter().filter(|text| text.as_str() == "Use the March figures").count(), 1, "the durable message, once: {:?}", outline(&list));

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// B112 Review 1, P2-1: the peer version of
/// `a_held_answer_whose_turn_ends_of_itself_starts_no_turn`. Another
/// thread's durable message and, behind it, its question for the turn
/// (`[M, Q]`) are held while the turn's command runs; the command is the
/// turn's last step, so the turn completes of itself as it returns. The
/// question goes into that turn if it still runs when the question is
/// given, else it is dropped as the turn ends: it never follows the durable
/// message into the turn that message begins. Then, with the turn over and
/// its token taken out, another question and a member's message arrive
/// (P2-2 iii): the question is dropped, the member's message handed back to
/// the hub, and no turn begins.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_question_held_behind_a_durable_message_never_follows_it_into_the_next_turn() {
    let scratch = Scratch::new("steer-peer-end");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "3"), ("ZERON_MOCK_STEER_WAITS", "1")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Asked behind a durable message, then ended", STAND_IN).await;
    let asker = asker();
    hub.start_turn(&thread, "Start the short work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let durable = hub.peers_steer(&thread, &asker, "Use the March figures", Some(false)).await;
    let question = hub.peers_steer(&thread, &asker, "Which month did you pick", Some(true)).await;
    hub.wait("word that both are held", SOON, |seen| (seen.held(&thread) == [durable.clone(), question.clone()]).then_some(())).await;
    assert!(hub.answer_to(&durable).await.ok);
    assert!(hub.answer_to(&question).await.ok, "the question is taken for the running turn");

    // The command returns and the turn ends: the durable message goes into
    // it or begins the next turn, and is answered either way.
    hub.wait("the answer to the durable message", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Use the March figures")).then_some(())
    })
    .await;
    hub.wait("the thread at rest", SOON, |seen| {
        let starts = turn_starts(seen.list(&thread));
        (seen.ended(&thread).len() >= starts && seen.state(&thread) != Some(LiveState::Running) && seen.held(&thread).is_empty()).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let lines = joined(&list);
    let first_end = lines.iter().position(|line| line.starts_with("ended:")).unwrap_or_else(|| panic!("the first turn's end: {lines:?}"));
    for (at, line) in lines.iter().enumerate() {
        if line.contains("Which month did you pick") {
            assert!(at < first_end, "the question is only ever in the turn it was asked in: {lines:?}");
        }
    }
    let texts = message_texts(&list);
    assert!(texts.iter().filter(|text| text.as_str() == "Which month did you pick").count() <= 1, "{lines:?}");
    assert_eq!(texts.iter().filter(|text| text.as_str() == "Use the March figures").count(), 1, "the durable message, once: {lines:?}");
    assert!(turn_starts(&list) <= 2, "only the durable message may begin a turn: {lines:?}");
    assert!(hub.seen(|seen| seen.ended(&thread)).iter().all(|outcome| *outcome == TurnOutcome::Completed), "{lines:?}");

    // The turn over, its token is taken out a little after.
    let began = Instant::now();
    while kept_token(&node, &thread).is_some() {
        assert!(began.elapsed() < Duration::from_secs(30), "the token was never taken out");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let starts = hub.seen(|seen| turn_starts(seen.list(&thread)));
    let late = hub.peers_steer(&thread, &asker, "And which year", Some(true)).await;
    assert!(hub.answer_to(&late).await.ok, "a question for a turn that is over is dropped, not refused");
    let (id, frame) = hub.turn_frame(&thread, "Use March", None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let steer = HubFrame::Steer(pill_proto::wire::Steer { id: id.clone(), thread: thread.clone(), message: order.message, ephemeral: Some(false), only_running: false });
    let back = hub.order(&id, &steer).await;
    assert!(!back.ok && back.error.as_deref().is_some_and(|why| why.contains("no token")), "the member's message is handed back to the hub: {back:?}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), starts, "no turn began: {:?}", outline(list));
        let texts = message_texts(list);
        assert!(!texts.contains(&"And which year".to_owned()) && !texts.contains(&"Use March".to_owned()), "{:?}", outline(list));
        assert!(seen.held(&thread).is_empty(), "nothing is kept for a next turn");
    });

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// B112 Review 1, P2-2 (i, ii): another thread's question for a running
/// turn (`ephemeral: Some(true)`) goes into that turn. Held while the
/// turn's command runs, it is not in the list until it is given; when the
/// command returns and the turn goes on, it is given into that same turn.
/// A second one, sent while no action is in progress, goes at once and is
/// never said to be held. Each goes in, and is answered, exactly once, and
/// is shown as the asking thread's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_question_goes_into_its_running_turn_once_as_the_askers() {
    let scratch = Scratch::new("steer-peer-given");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        // The turn goes on for a while after its command returns.
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "3"), ("ZERON_MOCK_STEER_WAITS", "1"), ("ZERON_MOCK_AFTER_TOOL_MS", "8000")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Asked while it works", STAND_IN).await;
    let asker = asker();
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;

    // (ii) Held while the command runs, and not in the list yet.
    let held = hub.peers_steer(&thread, &asker, "Which month did you pick", Some(true)).await;
    hub.wait("word that the question is held", SOON, |seen| (seen.held(&thread) == std::slice::from_ref(&held)).then_some(())).await;
    assert!(hub.answer_to(&held).await.ok, "the question is taken for the running turn");
    hub.seen(|seen| assert!(!message_texts(seen.list(&thread)).contains(&"Which month did you pick".to_owned()), "a held question is not in the list: {:?}", outline(seen.list(&thread))));
    // The command returns; the turn goes on, and the question goes into it.
    hub.wait("the answer to the held question", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Heard: Which month did you pick")).then_some(())
    })
    .await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert!(seen.ended(&thread).is_empty(), "given into the same turn, still running: {:?}", outline(list));
        assert_eq!(turn_starts(list), 1, "{:?}", outline(list));
    });

    // (i) With no action in progress a question goes at once: never held.
    let told = hub.seen(|seen| seen.helds.len());
    let at_once = hub.peers_steer(&thread, &asker, "And which year", Some(true)).await;
    assert!(hub.answer_to(&at_once).await.ok);
    hub.wait("the answer to the second question", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Heard: And which year")).then_some(())
    })
    .await;
    hub.seen(|seen| {
        assert_eq!(seen.helds.len(), told, "a question that goes at once is not said to be held");
        assert!(seen.ended(&thread).is_empty(), "given into the same turn, still running: {:?}", outline(seen.list(&thread)));
    });

    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let lines = joined(&list);
    assert_eq!(message_texts(&list), ["Start the long work", "Which month did you pick", "And which year"], "each question once: {lines:?}");
    let end = lines.iter().position(|line| line.starts_with("ended:")).unwrap_or_else(|| panic!("the turn's end: {lines:?}"));
    for asked in ["Which month did you pick", "And which year"] {
        let at = lines.iter().position(|line| line == &format!("message:{asked}")).unwrap_or_else(|| panic!("{asked:?} in the list: {lines:?}"));
        assert!(at < end, "{asked:?} went into the turn it was asked in: {lines:?}");
        let heard = format!("Heard: {asked}");
        assert_eq!(lines.iter().map(|line| line.matches(heard.as_str()).count()).sum::<usize>(), 1, "{asked:?} answered once: {lines:?}");
        match &list.iter().find(|piece| matches!(&piece.entry, Some(EntryBody::Message { text, .. }) if text == asked)).unwrap().entry {
            Some(EntryBody::Message { from: MessageFrom::Thread { thread: from }, .. }) if *from == asker => {}
            other => panic!("{asked:?} is not shown as the asking thread's: {other:?}"),
        }
    }
    assert_eq!(turn_starts(&list), 1, "{lines:?}");
    assert_eq!(hub.seen(|seen| seen.ended(&thread)), [TurnOutcome::Completed], "{lines:?}");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// B71: a member's message for a turn the record still holds running (held
/// after a limit, say) reaches a node whose turn has ended and whose token
/// for the thread was taken out after it. It begins no turn there, which
/// would fail at once for want of a token, and is not kept out of sight on
/// the node either: its frame is answered not done, for the hub to carry
/// into the thread's next turn (Review 1, P2-1). It is noted as arrived, so
/// a restart of the node never brings it back, and the hub's next turn runs
/// as asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_after_the_token_is_gone_is_handed_back_to_the_hub() {
    let scratch = Scratch::new("steer-tokenless");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered after its token went", STAND_IN).await;
    hub.start_turn(&thread, "Say hello").await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    // The turn is done: its token is taken out a little after.
    let began = Instant::now();
    while kept_token(&node, &thread).is_some() {
        assert!(began.elapsed() < Duration::from_secs(30), "the token was never taken out");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    let (id, frame) = hub.turn_frame(&thread, "Use March", None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let steer = HubFrame::Steer(pill_proto::wire::Steer { id: id.clone(), thread: thread.clone(), message: order.message, ephemeral: Some(false), only_running: false });
    let back = hub.order(&id, &steer).await;
    assert!(!back.ok, "handed back to the hub: {back:?}");
    assert!(back.error.as_deref().is_some_and(|why| why.contains("no token")), "{back:?}");
    assert!(!back.stopped, "{back:?}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began for it: {:?}", outline(list));
        assert_eq!(message_texts(list), ["Say hello"], "nothing was given: {:?}", outline(list));
        assert_eq!(seen.ended(&thread), [TurnOutcome::Completed], "no turn failed for want of a token: {:?}", outline(list));
        assert!(seen.held(&thread).is_empty(), "nothing is kept out of sight on the node");
    });
    assert!(kept_token(&node, &thread).is_none());

    // A restart brings nothing back: the hub has it.
    node.stop();
    node.start_again(&[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(2, SOON).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        assert_eq!(turn_starts(seen.list(&thread)), 1, "a restart starts nothing: {:?}", outline(seen.list(&thread)));
        assert!(seen.held(&thread).is_empty());
    });

    // The hub's next turn, carrying it, runs as asked.
    hub.start_turn(&thread, "Now this, and: Use March").await;
    hub.wait("every turn ended, the thread at rest", SOON, |seen| {
        let starts = turn_starts(seen.list(&thread));
        (starts == 2 && seen.ended(&thread).len() == starts && seen.state(&thread) != Some(LiveState::Running)).then_some(())
    })
    .await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let lines = outline(&list);
    assert_eq!(message_texts(&list), ["Say hello", "Now this, and: Use March"], "{lines:?}");
    assert!(hub.seen(|seen| seen.ended(&thread)).iter().all(|outcome| *outcome == TurnOutcome::Completed), "{lines:?}");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_drops_the_hubs_own_held_message_and_keeps_the_members_queued() {
    let scratch = Scratch::new("steer-stop");
    let pids = scratch.dir.join("pids");
    std::fs::create_dir_all(&pids).unwrap();
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        // Long enough to be stopped in; short enough that the next turn's
        // command returns and takes the queued message within the wait.
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "20"), ("ZERON_MOCK_PID_DIR", pids.to_str().unwrap())],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered, then stopped", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let first = started_pids(&pids);
    assert_eq!(first.len(), 2, "the agent's two processes: {first:?}");

    // The member's message, and the hub's own nudge behind it: both held
    // while the command runs.
    let message = hub.steer(&thread, "Do this other thing").await;
    let nudge = hub.nudge(&thread, "Say where things stand").await;
    hub.wait("word that both are held", SOON, |seen| (seen.held(&thread) == [message.clone(), nudge.clone()]).then_some(())).await;
    // The member's is in the list from now, where it was sent; the nudge,
    // which can miss its turn, never is.
    hub.wait("the member's message, in the list", SOON, |seen| message_texts(seen.list(&thread)).contains(&"Do this other thing".to_owned()).then_some(())).await;

    // The member stops the turn. The nudge was for that turn: it is dropped.
    // The member's message starts nothing by itself: it waits as the
    // thread's queued message.
    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("word that only the member's message is held", SOON, |seen| (seen.held(&thread) == [message.clone()]).then_some(())).await;
    // A nudge the hub sent before it heard of the stop arrives after it.
    let late = hub.nudge(&thread, "Anything new").await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "no turn began by itself: {:?}", outline(list));
        assert_eq!(message_texts(list), ["Start the long work", "Do this other thing"], "nothing more was given: {:?}", outline(list));
        assert_eq!(seen.held(&thread), std::slice::from_ref(&message), "the member's message is still queued, and no nudge");
        assert_ne!(seen.state(&thread), Some(LiveState::Running));
    });
    let how = hub.seen(|seen| seen.list(&thread).iter().find_map(|piece| match &piece.turn {
        Some(TurnMark::Ended { how, .. }) => Some(*how),
        _ => None,
    }));
    assert_eq!(how, Some(Some(pill_proto::wire::TurnEnd::Stopped)));
    // What the stopped turn had started and left running (the stand-in's
    // own `sleep 600` beside its command) is ended, and the hub told so.
    let ended = hub.wait("word that what the stopped turn started was ended", SOON, |seen| seen.ended_after_stop.first().cloned()).await;
    assert_eq!(ended.what, ["sleep 600"]);
    assert!(first.iter().all(|pid| !alive(*pid)), "the stopped turn's processes are gone: {first:?}");

    // The member sends again: that starts a turn, and the queued message
    // goes behind the one that started it, once a command of that turn has
    // returned (or, had the turn ended first, as the next one).
    hub.start_turn(&thread, "And now this").await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the answer to the queued message", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Do this other thing")).then_some(())
    })
    .await;
    // A message is in the list before the start of the turn it began.
    hub.wait("the start of the turn the member asked for", SOON, |seen| (turn_starts(seen.list(&thread)) >= 2).then_some(())).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let lines = outline(&list);
    let at = |wanted: &str| lines.iter().position(|line| line == wanted).unwrap_or_else(|| panic!("no {wanted} in {lines:?}"));
    // The queued message stays where it was sent, in the stopped turn; the
    // member's next message comes after the stop.
    assert!(at("message:Do this other thing") < at("ended:Interrupted") && at("ended:Interrupted") < at("message:And now this"), "{lines:?}");
    assert_eq!(message_texts(&list), ["Start the long work", "Do this other thing", "And now this"], "once each, and no nudge: {lines:?}");
    // The queued message never cuts the member's turn short; if that turn
    // ended before it could take it, it began the next one.
    assert!(!lines[at("message:And now this")..].iter().any(|line| line == "ended:Interrupted"), "{lines:?}");
    assert!((2..=3).contains(&turn_starts(&list)), "{lines:?}");
    let _ = (nudge, late);

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Review 1, P1: a turn is stopped in place (its runtime stays up, parked)
/// and the member sends again at once. That turn's start waits for the
/// first stop's clearing up; the member stops it too while it waits. The
/// second stop is done at once, not after the clearing, and the second turn
/// never begins: not in the warm runtime the first left, and not later. The
/// node says no turn of the thread runs, and the next message runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_stopped_while_it_waits_for_the_last_stops_clearing_never_begins() {
    let scratch = Scratch::new("stop-again");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Stopped, sent again, stopped", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;

    // The first stop: the stand-in lists a background process it never
    // stops when asked, so its clearing up takes the 4 s the node gives it.
    hub.interrupt(&thread).await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Interrupted]);

    // Sent again, and stopped again while that turn waits.
    let (second, frame) = hub.turn_frame(&thread, "And now this", None);
    assert!(hub.send(&frame));
    let stop = "interrupt-while-it-waits".to_owned();
    let asked = Instant::now();
    assert!(hub.send(&HubFrame::Interrupt(ThreadOrder { id: stop.clone(), thread: thread.clone() })));
    let started = hub.wait("the second turn's start, answered", SOON, |seen| seen.applied.get(&second).cloned()).await;
    let stopped = hub.wait("the second stop, answered", SOON, |seen| seen.applied.get(&stop).cloned()).await;
    let took = asked.elapsed();
    assert!(!started.ok && started.stopped, "the second turn was not stopped before it began: {started:?}");
    assert!(stopped.ok, "{stopped:?}");
    assert!(took < Duration::from_secs(2), "the stop waited for the first one's clearing up: {took:?}");

    // Well past the clearing up: the second turn never ran.
    tokio::time::sleep(Duration::from_secs(6)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), 1, "{:?}", outline(list));
        assert!(!joined(list).iter().any(|text| text.contains("And now this")), "the stopped turn ran: {:?}", outline(list));
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    // The node says no turn of the thread runs.
    hub.cut();
    hub.hellos(2, SOON).await;
    assert_eq!(hub.seen(|seen| seen.hellos[1].live.clone()), Some(vec![]), "a turn is left open");

    // The next message runs. (The first stop's clearing up ended the
    // stand-in's runtime, so it begins a fresh one, whose first turn runs a
    // long command: it is seen to begin, not to end.)
    hub.start_turn(&thread, "Say this instead").await;
    hub.wait("the next turn, begun", SOON, |seen| (turn_starts(seen.list(&thread)) == 2 && message_texts(seen.list(&thread)).contains(&"Say this instead".to_owned())).then_some(())).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(message_texts(list), ["Start the long work", "Say this instead"], "{:?}", outline(list));
        assert!(!joined(list).iter().any(|text| text.contains("And now this")), "{:?}", outline(list));
    });
    hub.end_thread(&thread).await;
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_order_holds_up_its_own_thread_and_no_other() {
    let scratch = Scratch::new("lanes");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")],
    );
    hub.hellos(1, SOON).await;
    let slow = hub.create("Stopped, then asked for more", STAND_IN).await;
    hub.start_turn(&slow, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| (kinds(seen.list(&slow)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;

    // The turn is stopped and a new one asked for at once. That order waits
    // until what the stopped turn started has been cleared up: the stand-in
    // lists its background `sleep 600` and never stops it when asked, so
    // the node waits the 4 s it gives listed work, then ends the thread's
    // processes.
    hub.interrupt(&slow).await;
    let (waiting, frame) = hub.turn_frame(&slow, "And now this", None);
    let asked = Instant::now();
    assert!(hub.send(&frame));

    // Another thread's orders are done meanwhile, and in the order they
    // came: all three are sent in one go, and the second and third can only
    // be done once the first has made the thread.
    let other = hub.new_thread_id();
    let orders = [
        HubFrame::CreateThread(CreateThread {
            id: "lanes-create".into(),
            thread: other.clone(),
            title: "Made meanwhile".into(),
            harness: STAND_IN.into(),
            model: None,
            folder: None,
            ask_before: AskBefore::Nothing,
            worktree: false,
            reads_only: false,
            moved: false,
            base: 0,
            folder_threads: Vec::new(),
        }),
        HubFrame::Tools(ToolsOrder { id: "lanes-tools".into(), thread: other.clone(), tools: vec![tool("look_up", "Looks a word up.")] }),
        hub.turn_frame(&other, "Start the long work", None).1,
    ];
    let third = match &orders[2] {
        HubFrame::StartTurn(order) => order.id.clone(),
        _ => unreachable!(),
    };
    for order in &orders {
        assert!(hub.send(order));
    }
    for id in ["lanes-create", "lanes-tools", third.as_str()] {
        let applied = hub.wait(&format!("{id} done"), SOON, |seen| seen.applied.get(id).cloned()).await;
        assert!(applied.ok, "{id}: {:?}", applied.error);
    }
    hub.wait("the other thread's command, running", SOON, |seen| (kinds(seen.list(&other)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let others_done = asked.elapsed();
    assert!(hub.seen(|seen| !seen.applied.contains_key(&waiting)), "the first thread's order is still waiting for its stopped turn to be cleared up");

    // The order that waited is done when the clearing up is.
    let applied = hub.wait("the order that waited", SOON, |seen| seen.applied.get(&waiting).cloned()).await;
    assert!(applied.ok, "{:?}", applied.error);
    let waited = asked.elapsed();
    assert!(waited >= Duration::from_secs(3), "it waited for the clearing up: {waited:?}");
    assert!(others_done < waited, "the other thread did not wait for it: {others_done:?}, against {waited:?}");
    hub.wait("the turn that waited, begun", SOON, |seen| message_texts(seen.list(&slow)).contains(&"And now this".to_owned()).then_some(())).await;
    eprintln!("another thread was made, given tools and started {others_done:?} after the order that waited {:?}", asked.elapsed());

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&slow).await;
    hub.end_thread(&other).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_steer_is_said_again_when_the_hub_comes_back() {
    let scratch = Scratch::new("steer-away");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "14")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered while the hub was away", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        foreground_runs(seen, &thread).then_some(())
    })
    .await;
    let message = hub.steer(&thread, "Now say this instead").await;
    hub.wait("word that the message is held", SOON, |seen| (seen.held(&thread) == [message.clone()]).then_some(())).await;
    hub.wait("the held message, in the list", SOON, |seen| message_texts(seen.list(&thread)).contains(&"Now say this instead".to_owned()).then_some(())).await;
    let said = |hub: &Hub| hub.seen(|seen| seen.helds.iter().filter(|frame| frame.thread == thread && frame.messages == [message.clone()]).count());
    assert_eq!(said(&hub), 1);

    // The hub goes away and comes back while the message is held. It is
    // told again what is held: it may have lost the first word of it.
    hub.go_offline();
    tokio::time::sleep(Duration::from_secs(2)).await;
    hub.come_back().await;
    hub.hellos(2, SOON).await;
    hub.wait("word again that the message is held", SOON, |seen| {
        (seen.helds.iter().filter(|frame| frame.thread == thread && frame.messages == [message.clone()]).count() >= 2).then_some(())
    })
    .await;
    hub.seen(|seen| assert_eq!(message_texts(seen.list(&thread)), ["Start the long work", "Now say this instead"], "still held, and in the list once"));

    // The command returns and the message is given, once.
    hub.wait("the answer to the steer", SOON, |seen| {
        joined(seen.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Now say this instead")).then_some(())
    })
    .await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.turns_ended(&thread, 2, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Start the long work", "Now say this instead"]);
    assert_eq!(hub.seen(|seen| seen.ended(&thread)), [TurnOutcome::Completed, TurnOutcome::Completed]);
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_is_reported_with_its_parent_and_answers_once() {
    let scratch = Scratch::new("helper");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    // A thread the hub allows gets its tools right behind its leave.
    hub.helpers_get(vec![tool("note_it", "Keeps a word.")]);
    let parent = hub.create("The one that asks", STAND_IN).await;
    hub.start_turn(&parent, "Begin").await;
    hub.turns_ended(&parent, 1, SOON).await;

    // What an agent's tool bridge does when the agent starts another thread:
    // it says which thread it serves, makes the new thread under that one,
    // names it, and gives it its task. The engine then writes a header on
    // the task that names the sender and asks for an answer by message.
    let mut engine = EngineSocket::connect(&node).await;
    let parent_row = engine.thread_titled("The one that asks").await.expect("the engine holds the parent under its title");
    let parent_engine_id = parent_row["id"].as_str().unwrap().to_owned();
    let device = engine.call("LocalDevice", json!({})).await.unwrap()["deviceId"].as_str().unwrap().to_owned();
    let mut bridge = EngineSocket::connect_for(&node, &parent_engine_id).await;
    let helper_engine_id = "0b0d6c1e-7a54-4a53-9d0a-5f1f3c2a9e77";
    let folder = scratch.dir.join("helper-folder");
    std::fs::create_dir_all(&folder).unwrap();
    let config = json!({ "harness": STAND_IN, "model": null, "reasoning": null, "sandbox": "workspace-write" });
    bridge
        .call(
            "Mutate",
            json!({ "op": "createChat", "chatId": helper_engine_id, "deviceId": device, "cwd": folder, "config": config,
                    "parentChatId": parent_engine_id, "childKind": "subagent" }),
        )
        .await
        .unwrap();
    bridge.call("Mutate", json!({ "op": "renameChat", "chatId": helper_engine_id, "title": "Looks one thing up" })).await.unwrap();
    let run = |chat: &str, prompt: String| {
        json!({ "chatId": chat, "command": { "kind": "run", "messageId": uuid_like(chat, &prompt),
            "request": { "prompt": prompt, "harness": STAND_IN, "model": null, "reasoning": null, "cwd": folder,
                         "sandbox": "workspace-write", "autoApprove": true, "resume": null } } })
    };
    bridge.call("QueueCommand", run(helper_engine_id, "Find the answer".into())).await.unwrap();

    // The hub was asked whether the helper may start, with the thread that
    // asks, and allowed it under an id of its own. That id is the helper's.
    let told = hub.wait("the question whether the helper may start", SOON, |seen| seen.helpers.first().cloned()).await;
    assert_eq!(told.parent, parent);
    assert_eq!(told.harness, STAND_IN);
    assert_eq!(told.title, "Looks one thing up");
    let helper = hub.seen(|seen| seen.granted.get(&told.thread).cloned()).expect("the hub allowed it");
    assert_ne!(helper, told.thread, "the hub chose the id");
    assert_ne!(helper, parent);
    assert_eq!(hub.seen(|seen| seen.helpers.len()), 1, "asked once");
    // It runs on a token of its own, not on its parent's.
    let own = hub.seen(|seen| seen.helper_tokens.get(&helper).cloned()).unwrap();
    assert_eq!(kept_token(&node, &helper).as_deref(), Some(own.as_str()));
    assert_ne!(own, "a-token-for-the-test");

    // The helper has a list of its own. Its task is a message from its
    // parent, without the header.
    hub.turns_ended(&helper, 1, SOON).await;
    // Its harness is offered the tools the hub gave it, and its parent's
    // harness none: the hub gave that thread none.
    assert_eq!(ToolClient::start(&node, &helper).await.list().await, ["note_it"]);
    assert!(ToolClient::start(&node, &parent).await.list().await.is_empty());
    let list = hub.seen(|seen| seen.list(&helper).to_vec());
    assert_whole(&list);
    match &list[0].entry {
        Some(EntryBody::Message { from: MessageFrom::Thread { thread }, text, .. }) => {
            assert_eq!(thread, &parent);
            assert_eq!(text, "Find the answer");
        }
        other => panic!("the helper's first piece is not its task: {other:?}"),
    }
    assert_eq!(kinds(&list).last().map(String::as_str), Some("ended:Completed"));

    // The helper was told its answer goes back by itself, and was not told
    // to send it as a message.
    let transcript = engine.call("WatchDocMessages", json!({ "chatId": helper_engine_id })).await.unwrap();
    let shown = transcript.to_string();
    assert!(shown.contains("[Task from thread The one that asks. Your final answer goes back to it by itself"), "{shown}");
    assert!(!shown.contains("Reply to it with"), "{shown}");

    // The parent's list shows the helper running, then done.
    hub.wait("the helper's end in the parent's list", SOON, |seen| {
        kinds(seen.list(&parent)).iter().any(|word| word == "helper:Done").then_some(())
    })
    .await;
    let parents = hub.seen(|seen| seen.list(&parent).to_vec());
    assert_whole(&parents);
    let words = kinds(&parents);
    let running = words.iter().position(|word| word == "helper:Running").expect("the helper, running");
    let done = words.iter().position(|word| word == "helper:Done").unwrap();
    assert!(running < done, "{words:?}");
    assert_eq!(parents[running].block, parents[done].block, "one entry, updated");
    match &parents[running].entry {
        Some(EntryBody::Helper { thread, .. }) => assert_eq!(thread, &helper),
        other => panic!("{other:?}"),
    }

    // The helper's answer goes back one way only. A message from the helper
    // to the thread that started it is refused, and starts no turn there.
    let turns_before = hub.seen(|seen| seen.ended(&parent).len());
    let mut helpers_bridge = EngineSocket::connect_for(&node, helper_engine_id).await;
    // As the engine's own tool sends it: under a header the bridge wrote.
    let answer = from_thread("Looks one thing up", helper_engine_id, "The answer, a second time");
    let refused = helpers_bridge.call("QueueCommand", run(&parent_engine_id, answer)).await;
    let why = refused.expect_err("a helper's message to its parent is refused");
    assert!(why.contains("goes back by itself"), "{why}");
    // And with no header at all: who is asking is enough.
    let steer = json!({ "chatId": parent_engine_id, "command": { "kind": "steer", "prompt": "The answer, a third time", "messageId": uuid_like("steer", "3") } });
    let why = helpers_bridge.call("QueueCommand", steer).await.expect_err("a helper's steer of its parent is refused");
    assert!(why.contains("goes back by itself"), "{why}");
    // A thread that is not a helper of the receiver is not in the way.
    let other = from_thread("Somebody else", "11111111-2222-4333-8444-555555555555", "Hello from elsewhere");
    // An agent's bridge that does not say which thread it serves is refused,
    // whatever sender the text names: the hub could not be asked for it.
    let why = engine.call("QueueCommand", run(helper_engine_id, other.clone())).await.expect_err("an agent that names no thread is refused");
    assert!(why.contains("the thread that asked is not one the hub knows"), "{why}");
    assert!(engine.thread_by_id(helper_engine_id).await.is_some(), "the thread it was meant for is left as it is");
    // The app itself needs no leave.
    let mut app = EngineSocket::connect_to(node.engine_port, &node.data.join("engine").join("ipc-token"), None).await;
    app.call("QueueCommand", run(helper_engine_id, other)).await.expect("a message from an unrelated thread goes through");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(hub.seen(|seen| seen.ended(&parent).len()), turns_before, "the refused message started no turn");
    assert_eq!(message_texts(&hub.seen(|seen| seen.list(&parent).to_vec())), ["Begin"]);
    assert_eq!(hub.seen(|seen| seen.helpers.len()), 1, "the hub was asked nothing more");

    // Once a thread's turn is done its token is kept no longer.
    let gone = Instant::now() + Duration::from_secs(20);
    while kept_token(&node, &helper).is_some() || kept_token(&node, &parent).is_some() {
        assert!(Instant::now() < gone, "a token is still kept after its turn was done");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    // So a second task for the helper is the hub's to allow again, and it
    // keeps the id it has.
    let mut parents_bridge = EngineSocket::connect_for(&node, &parent_engine_id).await;
    parents_bridge.call("QueueCommand", run(helper_engine_id, "And one more thing".into())).await.expect("the hub allows it again");
    let again = hub.seen(|seen| seen.helpers.last().cloned()).unwrap();
    assert_eq!(hub.seen(|seen| seen.helpers.len()), 2);
    assert_eq!(again.thread, helper, "asked under the id the helper has");
    hub.wait("the helper's next turn", SOON, |seen| (seen.ended(&helper).len() >= 3).then_some(())).await;
    assert_whole(&hub.seen(|seen| seen.list(&helper).to_vec()));

    // A thread about to run with no title is given one, so the engine never
    // spends a model request to name it.
    let untitled = "5e1b7a90-3c44-4d0b-8a65-0c9d1e2f3a4b";
    engine
        .call("Mutate", json!({ "op": "createChat", "chatId": untitled, "deviceId": device, "cwd": folder, "config": config }))
        .await
        .unwrap();
    assert!(engine.thread_by_id(untitled).await.unwrap()["title"].is_null());
    app.call("QueueCommand", run(untitled, "Count the files in this folder and say how many".into())).await.unwrap();
    let named = engine.thread_by_id(untitled).await.unwrap();
    assert_eq!(named["title"], "Count the files in this folder and", "{named}");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A helper is a thread like any other, so a helper its own agent asks for
/// goes the same way: the hub is asked, with the helper as the thread that
/// asks, and says yes or no. (The engine's own tool for starting a thread
/// does not offer this to a helper. The node does not rely on that.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_of_a_helper_is_the_hubs_to_allow_too() {
    let scratch = Scratch::new("deeper");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let first = a_thread_that_asks(&hub, "The first").await;

    let helper_chat = "0b0d6c1e-7a54-4a53-9d0a-5f1f3c2a9e01";
    let mut firsts = Asker::of(&node, &scratch, "The first").await;
    firsts.start(helper_chat, "A helper", "Do a part of it").await.expect("the hub allows the helper");
    let asked = hub.seen(|seen| seen.helpers.first().cloned()).expect("the hub was asked");
    assert_eq!(asked.parent, first);
    let helper = hub.seen(|seen| seen.granted.get(&asked.thread).cloned()).expect("the hub allowed it");
    hub.turns_ended(&helper, 1, SOON).await;

    // The helper's agent asks for a helper of its own, and the hub says no.
    hub.leave(Leave::Refuse("a helper may have no helper here".into()));
    let mut helpers = Asker::of(&node, &scratch, "A helper").await;
    let refused_chat = "0b0d6c1e-7a54-4a53-9d0a-5f1f3c2a9e02";
    let why = helpers.start(refused_chat, "A helper's helper", "Do a part of that part").await.expect_err("the hub refused it");
    assert!(why.contains("a helper may have no helper here"), "{why}");
    let asked = hub.seen(|seen| seen.helpers.last().cloned()).unwrap();
    assert_eq!(hub.seen(|seen| seen.helpers.len()), 2);
    assert_eq!(asked.parent, helper, "the question names the helper as the thread that asks");
    assert_eq!(asked.title, "A helper's helper");
    assert!(helpers.engine.thread_by_id(refused_chat).await.is_none(), "nothing of it is left in the engine");

    // Asked again, the hub says yes.
    hub.leave(Leave::Grant);
    let deeper_chat = "0b0d6c1e-7a54-4a53-9d0a-5f1f3c2a9e03";
    helpers.start(deeper_chat, "A helper's helper", "Do a part of that part").await.expect("the hub allows it");
    let asked = hub.seen(|seen| seen.helpers.last().cloned()).unwrap();
    assert_eq!(asked.parent, helper);
    let deeper = hub.seen(|seen| seen.granted.get(&asked.thread).cloned()).expect("the hub allowed it");
    assert!(deeper != helper && deeper != first);
    // It runs on a token of its own.
    let own = hub.seen(|seen| seen.helper_tokens.get(&deeper).cloned()).unwrap();
    assert_eq!(kept_token(&node, &deeper).as_deref(), Some(own.as_str()));
    assert_ne!(Some(own), hub.seen(|seen| seen.helper_tokens.get(&helper).cloned()));

    // Its task is a message from the helper, and the helper's list shows it.
    hub.turns_ended(&deeper, 1, SOON).await;
    let list = hub.seen(|seen| seen.list(&deeper).to_vec());
    assert_whole(&list);
    match &list[0].entry {
        Some(EntryBody::Message { from: MessageFrom::Thread { thread }, text, .. }) => {
            assert_eq!(thread, &helper);
            assert_eq!(text, "Do a part of that part");
        }
        other => panic!("its first piece is not its task: {other:?}"),
    }
    hub.wait("its end in the helper's list", SOON, |seen| kinds(seen.list(&helper)).iter().any(|word| word == "helper:Done").then_some(())).await;
    let shown = hub.seen(|seen| seen.list(&helper).to_vec());
    assert_whole(&shown);
    let named = shown.iter().find_map(|piece| match &piece.entry {
        Some(EntryBody::Helper { thread, .. }) => Some(thread.clone()),
        _ => None,
    });
    assert_eq!(named, Some(deeper));
    // The first thread's list shows its own helper and no other.
    let firsts_helpers: Vec<pill_proto::ThreadId> = hub.seen(|seen| {
        seen.list(&first)
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Helper { thread, .. }) => Some(thread.clone()),
                _ => None,
            })
            .collect()
    });
    assert!(!firsts_helpers.is_empty() && firsts_helpers.iter().all(|thread| thread == &helper), "{firsts_helpers:?}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_are_written_for_a_harness_and_kept() {
    let scratch = Scratch::new("settings");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;

    let harness = |files: Vec<SettingsFile>| HarnessSettings {
        harness: STAND_IN.into(),
        env: [("MODEL_ADDRESS".to_owned(), "{address}".to_owned()), ("MODEL_KEY".to_owned(), "{token}".to_owned())].into(),
        files,
        models: [("default".to_owned(), "a-small-model".to_owned())].into(),
        model_in_run: false,
        model_in_run_as: None,
        sessions: None,
        setup: None,
        tools: None,
        home: None,
        account: None,
        background_compaction: None,
        code_mode: None,
    };
    let good = Settings {
        id: "settings-1".into(),
        address: Some("http://127.0.0.1:1/v1".into()),
        harnesses: vec![harness(vec![SettingsFile {
            path: "{home}/.config/stand-in/settings.toml".into(),
            body: "address = \"{address}\"\nmodel = \"{models.default}\"\n".into(),
        }])],
        idle_ms: Some(120_000),
        quiet_after_ms: Some(90_000),
        helper_wait_ms: None,
        tool_wait_ms: None,
        skills: Vec::new(),
        mcp_servers: Vec::new(),
        model_formats: Default::default(),
        retention: Default::default(),
        spotlight: Default::default(),
        spotlight_project_folders: Vec::new(),
        vm: None,
        computer_use: None,
        remote_commands: false,
    };
    let applied = hub.order("settings-1", &HubFrame::Settings(good)).await;
    assert!(applied.ok, "{:?}", applied.error);
    // In the harness's own folder inside the node's: never in the home folder.
    let written = node.data.join(format!("homes/{STAND_IN}/.config/stand-in/settings.toml"));
    assert!(!scratch.dir.join("home/.config/stand-in").exists());
    assert_eq!(
        std::fs::read_to_string(&written).unwrap(),
        "address = \"http://127.0.0.1:1/v1\"\nmodel = \"a-small-model\"\n"
    );

    // A thread's token is given to its own run only. A file is shared by
    // every thread of the harness, so a file that asks for a token is refused.
    let bad = Settings {
        id: "settings-2".into(),
        address: Some("http://127.0.0.1:1/v1".into()),
        harnesses: vec![harness(vec![SettingsFile { path: "{home}/.config/stand-in/key".into(), body: "{token}".into() }])],
        idle_ms: None,
        quiet_after_ms: None,
        helper_wait_ms: None,
        tool_wait_ms: None,
        skills: Vec::new(),
        mcp_servers: Vec::new(),
        model_formats: Default::default(),
        retention: Default::default(),
        spotlight: Default::default(),
        spotlight_project_folders: Vec::new(),
        vm: None,
        computer_use: None,
        remote_commands: false,
    };
    let applied = hub.order("settings-2", &HubFrame::Settings(bad)).await;
    assert!(!applied.ok, "a settings file that holds a token must be refused");
    assert!(!node.data.join(format!("homes/{STAND_IN}/.config/stand-in/key")).exists());

    // A turn still runs with the settings in place, and they outlive a restart.
    let thread = hub.create("Runs with settings", STAND_IN).await;
    hub.start_turn(&thread, "Say something").await;
    hub.turns_ended(&thread, 1, SOON).await;
    node.stop();
    std::fs::remove_file(&written).unwrap();
    node.start_again(&[]);
    hub.hellos(2, SOON).await;
    hub.start_turn(&thread, "And again").await;
    hub.turns_ended(&thread, 2, SOON).await;
    assert!(written.exists(), "the settings are written again before a run");
    assert_whole(&hub.seen(|seen| seen.list(&thread).to_vec()));
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_a_reconnect_the_hello_lists_the_turns_the_node_has_not_ended() {
    let scratch = Scratch::new("live-turns");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "50"), ("ZERON_MOCK_REPEAT", "80")]);
    hub.hellos(1, SOON).await;
    assert_eq!(hub.seen(|seen| seen.hellos[0].live.clone()), Some(vec![]), "no turn yet");
    let thread = hub.create("Runs for a while", STAND_IN).await;
    let turn = hub.start_turn(&thread, "Go on for a while").await;
    hub.wait("the turn began", SOON, |seen| seen.list(&thread).iter().any(|piece| matches!(piece.turn, Some(TurnMark::Started { .. }))).then_some(())).await;
    hub.cut();
    hub.hellos(2, SOON).await;
    let live = hub.seen(|seen| seen.hellos[1].live.clone());
    assert_eq!(live, Some(vec![LiveTurn { thread: thread.clone(), turn: Some(format!("message-{turn}")), running: true }]));
    hub.turns_ended(&thread, 1, SOON).await;
    hub.cut();
    hub.hellos(3, SOON).await;
    assert_eq!(hub.seen(|seen| seen.hellos[2].live.clone()), Some(vec![]), "the turn ended: none is live");
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_the_hub_refuses_does_not_start_and_the_thread_that_asked_is_told_why() {
    let scratch = Scratch::new("refused");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let parent = a_thread_that_asks(&hub, "The one that asks").await;
    hub.leave(Leave::Refuse("this role may start no helper".into()));

    let mut asker = Asker::of(&node, &scratch, "The one that asks").await;
    let helper_engine_id = "7c1d2e3f-4a5b-4c6d-8e7f-0a1b2c3d4e5f";
    let why = asker.start(helper_engine_id, "Not allowed", "Do the thing").await.expect_err("the call that gives the task fails");
    assert!(why.contains("was not started"), "{why}");
    assert!(why.contains("this role may start no helper"), "the reason goes back to the thread that asked: {why}");

    // The hub was asked once, with the thread that asked.
    hub.seen(|seen| {
        assert_eq!(seen.helpers.len(), 1);
        assert_eq!(seen.helpers[0].parent, parent);
        assert_eq!(seen.helpers[0].title, "Not allowed");
        assert!(seen.granted.is_empty());
    });
    // Nothing of the helper is left: the engine holds no such thread, and
    // nothing ran. The hub has one list, the parent's, with no helper in it.
    assert!(asker.engine.thread_by_id(helper_engine_id).await.is_none(), "the thread is still in the engine");
    tokio::time::sleep(Duration::from_secs(2)).await;
    hub.seen(|seen| {
        assert_eq!(seen.lists.len(), 1, "{:?}", seen.lists.keys().collect::<Vec<_>>());
        assert!(!kinds(seen.list(&parent)).iter().any(|word| word.starts_with("helper")), "{:?}", kinds(seen.list(&parent)));
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    // The node's own harness version probes run for no thread: not the helper's.
    let running = running_beside_probes(&node);
    assert!(running.is_empty(), "something is running: {running:#?}");

    // Allowed the next time it is tried: the refusal left nothing in the way.
    hub.leave(Leave::Grant);
    asker.start("8d2e3f40-5b6c-4d7e-9f80-1b2c3d4e5f60", "Allowed now", "Do the thing").await.expect("the hub allows it");
    let helper = hub.seen(|seen| seen.granted.values().next().cloned()).expect("the hub allowed it");
    hub.turns_ended(&helper, 1, SOON).await;
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_the_hub_says_nothing_about_does_not_start() {
    let scratch = Scratch::new("unanswered");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    // The hub has this long to answer.
    hub.behave(None, Some(1500)).await;
    let parent = a_thread_that_asks(&hub, "The one that asks").await;
    hub.leave(Leave::Silent);

    let mut asker = Asker::of(&node, &scratch, "The one that asks").await;
    let helper_engine_id = "9e3f4051-6c7d-4e8f-a091-2c3d4e5f6071";
    let began = Instant::now();
    let why = asker.start(helper_engine_id, "Never answered", "Do the thing").await.expect_err("the call that gives the task fails");
    let waited = began.elapsed();
    assert!(why.contains("did not say within"), "{why}");
    assert!(waited >= Duration::from_millis(1400) && waited < Duration::from_secs(15), "{waited:?}");
    assert!(asker.engine.thread_by_id(helper_engine_id).await.is_none(), "the thread is still in the engine");

    // Leave that comes too late is told so, and starts nothing.
    let asked = hub.seen(|seen| seen.helpers[0].clone());
    assert_eq!(asked.parent, parent);
    let late = HubFrame::HelperGranted(HelperGrant {
        id: "late-leave".into(),
        helper: asked.thread.clone(),
        thread: hub.new_thread_id(),
        token: "too-late".into(),
        model: None,
        harness: None,
        quiet_after_ms: None,
        reads_only: None,
    });
    let applied = hub.order("late-leave", &late).await;
    assert!(!applied.ok, "leave for a helper that no longer waits must be refused");
    assert!(applied.error.as_deref().unwrap_or_default().contains("nothing waits"), "{:?}", applied.error);
    tokio::time::sleep(Duration::from_secs(1)).await;
    hub.seen(|seen| assert_eq!(seen.lists.len(), 1, "{:?}", seen.lists.keys().collect::<Vec<_>>()));
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_asked_for_while_the_hub_is_away_starts_when_the_hub_is_back() {
    let scratch = Scratch::new("away");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    hub.behave(None, Some(25_000)).await;
    let parent = a_thread_that_asks(&hub, "The one that asks").await;
    let mut asker = Asker::of(&node, &scratch, "The one that asks").await;

    hub.go_offline();
    // The call that gives the task waits: there is nobody to ask.
    let start = tokio::spawn(async move {
        let result = asker.start("af405162-7d8e-4f90-b1a2-3d4e5f607182", "Asked for while the hub was away", "Find the answer").await;
        (asker, result)
    });
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!start.is_finished(), "the run did not wait for the hub");
    assert_eq!(hub.seen(|seen| seen.helpers.len()), 0);

    hub.come_back().await;
    let (_asker, result) = start.await.unwrap();
    result.expect("the hub is back and allows it");
    let told = hub.seen(|seen| seen.helpers.last().cloned()).expect("the question reached the hub once it was back");
    assert_eq!(told.parent, parent);
    let helper = hub.seen(|seen| seen.granted.get(&told.thread).cloned()).unwrap();
    hub.turns_ended(&helper, 1, SOON).await;
    let list = hub.seen(|seen| seen.list(&helper).to_vec());
    assert_whole(&list);
    assert_eq!(message_texts(&list), ["Find the answer"]);
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_harness_asks_before_it_acts_reaches_the_hub_and_the_answer_reaches_the_harness() {
    let scratch = Scratch::new("leave");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    // A thread whose harness asks before a command. Its turn may be quiet
    // for a second and a half.
    let thread = hub.create_asking("Asks first", STAND_IN, AskBefore::Everything).await;
    let (id, frame) = hub.turn_frame(&thread, "Run the tests", Some(1500));
    assert!(hub.order(&id, &frame).await.ok);

    let (ask, asked) = hub.ask(&thread, AskState::Open, SOON).await;
    assert_eq!(asked.kind, AskKind::Approve);
    assert_eq!(asked.questions.len(), 1);
    assert!(asked.questions[0].text.contains("cargo test --workspace"), "{:?}", asked.questions[0]);
    assert_eq!(asked.questions[0].options, ["Yes", "No"]);

    // Until it is answered the turn is running, and it is not quiet.
    tokio::time::sleep(Duration::from_secs(4)).await;
    hub.seen(|seen| {
        assert!(seen.quiets.is_empty(), "a turn that waits for an answer was reported quiet: {:?}", seen.quiets);
        assert_eq!(seen.state(&thread), Some(LiveState::Running));
        assert!(seen.ended(&thread).is_empty());
    });

    // An answer to an ask that is not there is refused, and changes nothing.
    let nowhere: AskId = IdGen::new().id(now_ms());
    let applied = hub.answer(&thread, &nowhere, Vec::new()).await;
    assert!(!applied.ok && applied.error.as_deref().unwrap_or_default().contains("no open ask"), "{applied:?}");

    // An answer that is none of the options never reaches the harness: it
    // could read such words as a yes or as a no, and nobody gave either. It
    // is refused with why, and the ask stays open.
    for words in ["Sure", "yes", "#3", ""] {
        let labels = if words.is_empty() { Vec::new() } else { vec![words.to_owned()] };
        let applied = hub.answer(&thread, &ask, vec![AskAnswer { question: asked.questions[0].id.clone(), labels }]).await;
        let why = applied.error.clone().unwrap_or_default();
        assert!(!applied.ok && why.contains("#1 \"Yes\", #2 \"No\""), "{words:?}: {applied:?}");
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    hub.seen(|seen| {
        let asks = seen.asks(&thread);
        assert!(asks.len() == 1 && asks[0].1.state == AskState::Open, "still open: {asks:?}");
        assert!(!kinds(seen.list(&thread)).iter().any(|word| word == "action:Done"), "the harness was told nothing");
    });

    // An answer names an option by its id, and the harness is given its own
    // word for it.
    let yes = vec![AskAnswer { question: asked.questions[0].id.clone(), labels: vec!["#1".into()] }];
    let applied = hub.answer(&thread, &ask, yes.clone()).await;
    assert!(applied.ok, "{:?}", applied.error);
    // A second answer sent at once, before the first has taken effect, is
    // refused: the harness is given one answer.
    let applied = hub.answer(&thread, &ask, yes.clone()).await;
    assert!(!applied.ok, "{applied:?}");
    hub.turns_ended(&thread, 1, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let words = kinds(&list);
    let at = |word: &str| words.iter().position(|w| w == word).unwrap_or_else(|| panic!("no {word} in {words:?}"));
    // Asked and answered in the same entry, and the command returned only
    // after the answer. Whether the command shows as begun before the
    // answer or after it is the engine's to say: it writes the two down as
    // they come.
    assert!(at("ask:Open") < at("ask:Answered") && at("ask:Answered") < at("action:Done"), "{words:?}");
    assert!(at("action:Running") < at("action:Done"), "{words:?}");
    assert_eq!(list[at("ask:Open")].block, list[at("ask:Answered")].block, "one entry, updated");
    assert!(words.contains(&"action:Done".to_owned()) && words.last().map(String::as_str) == Some("ended:Completed"), "{words:?}");
    let (_, answered) = hub.seen(|seen| seen.asks(&thread)).remove(0);
    let given = vec![AskAnswer { question: asked.questions[0].id.clone(), labels: vec!["Yes".into()] }];
    assert_eq!(answered.answers, given, "the list holds what the harness was given: its own word");

    // An ask that was answered cannot be answered again.
    let applied = hub.answer(&thread, &ask, yes).await;
    assert!(!applied.ok, "{applied:?}");

    // Asked again and told no: the harness does not act.
    hub.start_turn(&thread, "Run the tests again").await;
    let (ask, asked) = hub
        .wait("the second ask", SOON, |seen| seen.asks(&thread).into_iter().nth(1).filter(|(_, detail)| detail.state == AskState::Open))
        .await;
    let no = vec![AskAnswer { question: asked.questions[0].id.clone(), labels: vec!["#2".into()] }];
    assert!(hub.answer(&thread, &ask, no).await.ok);
    hub.turns_ended(&thread, 2, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let actions = kinds(&list).iter().filter(|word| word.as_str() == "action:Running").count();
    assert_eq!(actions, 1, "refused leave, the harness ran nothing: {:?}", kinds(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// Each run the stand-in harness was given: its prompt, and the session it
/// was told to resume (`null`: a fresh one). See `ZERON_MOCK_PROMPT_LOG`.
/// Only whole lines: the stand-in appends each with more than one write,
/// and a run being logged now is read the next time.
fn runs_logged(log: &std::path::Path) -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let whole = text.rfind('\n').map_or("", |end| &text[..end]);
    whole
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// [`runs_saying`] while the stand-in may still be writing to its log:
/// only whole lines are read (a run being logged now is counted next time).
fn runs_saying_so_far(log: &std::path::Path, words: &str) -> usize {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let whole = text.rfind('\n').map_or("", |end| &text[..end]);
    whole
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|run| run["prompt"].as_str().is_some_and(|prompt| prompt.contains(words)))
        .count()
}

/// A member's steer held for a turn that is then stopped waits for the
/// thread's next turn. If that turn begins a new version of the thread
/// (the member edited a message, perhaps the steer itself), the steer was
/// for the version it replaces: it is dropped, never given into the new one,
/// and nothing is held any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_steer_is_dropped_when_the_next_turn_begins_a_new_version() {
    let scratch = Scratch::new("steer-fork");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "20")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered, stopped, then edited", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    let steer = hub.steer(&thread, "Use the old plan").await;
    hub.wait("word that the steer is held", SOON, |seen| (seen.held(&thread) == [steer.clone()]).then_some(())).await;
    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("the steer still held after the stop", SOON, |seen| (seen.held(&thread) == [steer.clone()]).then_some(())).await;

    // The member edits a message: the next turn begins a version.
    let (id, mut frame) = hub.turn_frame(&thread, "Use the new plan, long", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fork = Some(Fork { earlier: "member: Start the long work".into(), carryover: false });
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the edited turn's end", Duration::from_secs(60), |seen| (seen.ended(&thread).len() >= 2).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let said = joined(&list);
    assert!(!said.iter().any(|line| line.starts_with("text:") && line.contains("Use the old plan")), "the dropped steer was given: {said:?}");
    assert_eq!(turn_starts(&list), 2, "no turn began for it: {:?}", outline(&list));
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
}

/// B112 on a fork: another thread's question for the running turn
/// (`ephemeral: Some(true)`) and its durable message (`Some(false)`), both
/// held by the node while the turn's command runs, belong to the version
/// of the thread that turn is in. The member edits a message while that
/// turn still runs: the edited turn begins a new version, and
/// `drop_held_for_fork` takes both out of what is held. The question misses
/// its turn as only for it (`turn_only`: dropped, never handed back), the
/// durable message is dropped as the member's is, nothing is held any more,
/// neither reaches the new version's run or its runtime, and no turn begins
/// for either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_peer_question_is_dropped_when_an_edit_begins_a_new_version() {
    let scratch = Scratch::new("steer-peer-question-fork");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "15"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Asked, then edited", STAND_IN).await;
    let asker = asker();
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    let question = hub.peers_steer(&thread, &asker, "Which month did you pick", Some(true)).await;
    let durable = hub.peers_steer(&thread, &asker, "Use the March figures", Some(false)).await;
    hub.wait("word that both are held", SOON, |seen| (seen.held(&thread) == [question.clone(), durable.clone()]).then_some(())).await;
    assert!(hub.answer_to(&question).await.ok, "the question is taken for the running turn");
    assert!(hub.answer_to(&durable).await.ok);

    // The member edits a message while the turn runs: no stop first.
    let (id, mut frame) = hub.turn_frame(&thread, "Use the new plan", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fork = Some(Fork { earlier: "member: Start the long work".into(), carryover: false });
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the edited turn, given", Duration::from_secs(60), |_| (runs_saying(&log, "Use the new plan") == 1).then_some(())).await;
    hub.wait("the thread at rest", Duration::from_secs(90), |seen| (seen.ended(&thread).len() >= 2 && seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    // Longer than it takes to give a held message: one left would have
    // gone into the new version, or begun a turn, by now.
    tokio::time::sleep(Duration::from_secs(5)).await;

    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 2, "no run began for either: {runs:?}");
    assert!(runs[1]["resume"].is_null(), "the version begins in a fresh session: {runs:?}");
    for words in ["Which month did you pick", "Use the March figures"] {
        assert_eq!(runs_saying(&log, words), 0, "{words:?} reached no run: {runs:?}");
    }
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    for words in ["Which month did you pick", "Use the March figures"] {
        assert_eq!(said_back(&list, words), 0, "{words:?} reached the new version's runtime: {:?}", joined(&list));
    }
    assert!(!message_texts(&list).contains(&"Which month did you pick".to_owned()), "a dropped question is never listed: {:?}", outline(&list));
    assert_eq!(turn_starts(&list), 2, "no turn began for either: {:?}", outline(&list));
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
}

/// A stand-in harness that reads a steer only between turns
/// (`TurnBoundary`), whose turns each run one command for six seconds, and
/// which logs every run it is started with: a steer goes to the engine,
/// which queues it until the turn ends, as it queues one for any harness
/// while an update is pending or the turn cannot be steered. The runtime is
/// kept between turns, and answers a later prompt with `Heard: <prompt>`.
fn turn_boundary_env(log: &std::path::Path) -> [(&'static str, &str); 5] {
    [
        ("ZERON_MOCK_TURN_BOUNDARY", "1"),
        ("ZERON_MOCK_LONG_TOOL", "1"),
        ("ZERON_MOCK_TOOL_SECS", "6"),
        ("ZERON_MOCK_STEER_WAITS", "1"),
        ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()),
    ]
}

/// The runs the stand-in harness was started with whose prompt holds
/// `words`. A runtime it keeps across turns is given each later prompt by
/// its mailbox, not as a run: see [`said_back`] for those.
fn runs_saying(log: &std::path::Path, words: &str) -> usize {
    runs_logged(log).iter().filter(|run| run["prompt"].as_str().is_some_and(|prompt| prompt.contains(words))).count()
}

/// How often the agent's words in the list hold `words`. The stand-in
/// harness answers every prompt after its runtime's first with
/// `Heard: <prompt>`, so a prompt given into a runtime it kept shows here.
fn said_back(list: &[pill_proto::wire::EntryFrame], words: &str) -> usize {
    joined(list).iter().filter(|line| line.starts_with("text:") && line.contains(words)).count()
}

/// #3162 R2, the control: on a harness that reads a steer only between
/// turns, the member's steer is queued by the engine, not held by the node,
/// and is given once the turn it was sent into ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_the_engine_queues_for_a_turn_boundary_is_given_when_the_turn_ends() {
    let scratch = Scratch::new("steer-turn-boundary");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &turn_boundary_env(&log));
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered between turns", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    hub.steer(&thread, "Use the old plan").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty(), "the engine queues it, not the node");
        assert_eq!(said_back(seen.list(&thread), "Use the old plan"), 0, "not given mid-turn: {:?}", joined(seen.list(&thread)));
    });
    assert_eq!(runs_saying(&log, "Use the old plan"), 0, "not given mid-turn: {:?}", runs_logged(&log));

    hub.wait("the steer, given once the turn ended", Duration::from_secs(60), |seen| (said_back(seen.list(&thread), "Use the old plan") >= 1).then_some(())).await;
    hub.wait("the thread at rest", Duration::from_secs(60), |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(said_back(&list, "Use the old plan"), 1, "given once: {:?}", joined(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// #3162 R2: the member's steer the engine queues for the running turn
/// (here on a turn-boundary stand-in) belongs to that version of the
/// thread. The member then edits a message while the turn still runs, the
/// conversation before the edit being `earlier`: the edited turn begins a
/// new version, which ends the running turn. The queued steer is dropped
/// from the engine's queue first, never given into the new version on its
/// own, and no turn begins for it. Checks what holds either way and gives
/// back the runs logged and the thread's list.
async fn fork_over_a_queued_steer(name: &str, earlier: &str) -> (Vec<serde_json::Value>, Vec<pill_proto::wire::EntryFrame>) {
    let scratch = Scratch::new(name);
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &turn_boundary_env(&log));
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered between turns, then edited", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    hub.steer(&thread, "Use the old plan").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    hub.seen(|seen| assert!(seen.held(&thread).is_empty(), "the engine queues it, not the node"));

    // The member edits a message while the turn runs: no stop first.
    let (id, mut frame) = hub.turn_frame(&thread, "Use the new plan", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fork = Some(Fork { earlier: earlier.into(), carryover: false });
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    hub.wait("the edited turn, given", Duration::from_secs(60), |_| (runs_saying(&log, "Use the new plan") == 1).then_some(())).await;
    hub.wait("the thread at rest", Duration::from_secs(60), |seen| (seen.ended(&thread).len() >= 2 && seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    // Longer than a turn: a steer left in the engine's queue would have
    // begun one by now.
    tokio::time::sleep(Duration::from_secs(8)).await;
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 2, "no run began for it: {runs:?}");
    assert!(runs[0]["prompt"].as_str().is_some_and(|prompt| !prompt.contains("Use the old plan")), "the first run was never given it: {runs:?}");
    assert!(runs[1]["resume"].is_null(), "the version begins in a fresh session: {runs:?}");
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    // Nor was it given into the version's runtime, which answers every
    // later prompt it is given.
    assert_eq!(said_back(&list, "Use the old plan"), 0, "the dropped steer reached the harness on its own: {:?}", joined(&list));
    assert_eq!(turn_starts(&list), 2, "no turn began for it: {:?}", outline(&list));
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
    (runs, list)
}

/// #3162 R2, the steer reaching the new version: the edit comes before
/// the steer, so the conversation before it does not hold the steer, and
/// the steer reaches no run at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_the_engine_queues_is_dropped_when_an_edit_begins_a_new_version() {
    let (runs, _) = fork_over_a_queued_steer("steer-turn-boundary-fork", "member: Start the long work").await;
    assert!(runs.iter().all(|run| run["prompt"].as_str().is_some_and(|prompt| !prompt.contains("Use the old plan"))), "the dropped steer began a run: {runs:?}");
}

/// #3162 R2, the steer arriving twice: the edit comes after the steer, so
/// the conversation before it holds the steer. The steer reaches the new
/// version exactly once, as part of that conversation in the fork's
/// prompt, and never again on its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_the_engine_queues_before_an_edited_message_arrives_once_through_the_new_version() {
    let (runs, _) = fork_over_a_queued_steer("steer-turn-boundary-fork-after", "member: Start the long work\nmember: Use the old plan").await;
    let forked = runs[1]["prompt"].as_str().unwrap();
    assert_eq!(forked.matches("Use the old plan").count(), 1, "once, in the conversation before the edit: {forked}");
    assert!(forked.contains("Use the new plan"), "with the edited message: {forked}");
}

/// A turn that begins a new version of a thread (`fork` on its frame)
/// starts its harness's session afresh, once: the harness is given the
/// conversation before the edit and the edited message, in a new session;
/// the same frame again (a hub sending it after a restart) changes
/// nothing; and the next turn goes on in that new session, unforked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_begins_a_version_starts_one_fresh_session_once() {
    let scratch = Scratch::new("fork-once");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Runs again from an edit", STAND_IN).await;
    hub.start_turn(&thread, "First question").await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.start_turn(&thread, "Second question").await;
    hub.turns_ended(&thread, 2, SOON).await;
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert!(runs[0]["resume"].is_null(), "{runs:?}");
    let before = runs[1]["resume"].as_str().expect("the second turn resumes the first's session").to_owned();

    // The member edits the second message: its turn begins a version.
    let (id, mut frame) = hub.turn_frame(&thread, "Second question, edited", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fork = Some(Fork { earlier: "member: First question".into(), carryover: false });
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    hub.turns_ended(&thread, 3, SOON).await;
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert!(runs[2]["resume"].is_null(), "the version begins in a fresh session: {runs:?}");
    let forked = runs[2]["prompt"].as_str().unwrap();
    assert!(forked.contains("member: First question"), "the earlier conversation goes with it: {forked}");
    assert!(forked.ends_with("Second question, edited"), "{forked}");
    assert_eq!(forked.matches("The member's edited message:").count(), 1, "{forked}");

    // The same frame again, as a hub sends it after a restart: the node has
    // done it, so the harness runs nothing and no session starts afresh.
    assert!(hub.send(&frame));
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(runs_logged(&log).len(), 3, "{:?}", runs_logged(&log));

    // The next turn goes on in the new session, and is not forked.
    hub.start_turn(&thread, "Third question").await;
    hub.turns_ended(&thread, 4, SOON).await;
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 4, "{runs:?}");
    let after = runs[3]["resume"].as_str().expect("the next turn resumes the version's session");
    assert_ne!(after, before, "not the session from before the edit");
    let next = runs[3]["prompt"].as_str().unwrap();
    assert!(next.ends_with("Third question") && !next.contains("edited message") && !next.contains("First question"), "{next}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A version begun from an edited message starts a session afresh, so the
/// thread's tools key goes with the one before it, as in a rotation: the hub
/// counts such a turn as the rotation, if one was due.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_begins_a_version_retires_the_tools_key() {
    let scratch = Scratch::new("fork-key");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Runs again from an edit", STAND_IN).await;
    hub.start_turn(&thread, "First question").await;
    hub.turns_ended(&thread, 1, SOON).await;
    let (at, old) = tool_server_of(&node, &thread).expect("its key");
    let mut relay = ToolClient::start_with(&at, &old).await.unwrap();
    let session = http_tool_request(&at, &old, None, "initialize").await.1.expect("a session");

    let (id, mut frame) = hub.turn_frame(&thread, "First question, edited", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fork = Some(Fork { earlier: "member: First question".into(), carryover: false });
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    hub.turns_ended(&thread, 2, SOON).await;
    until("the relay it had open ended", SOON, || relay.ended()).await;
    tools_key_retired(&node, &thread, &old, &session).await;
    node.stop();
}

/// A rotation takes the thread's tools key away, wherever it was copied to:
/// what it had opened (a relay, a session over HTTP) ends, nothing opens
/// with it again, and the fresh session's run is given another. Neither key
/// is ever said in the thread's list, the one retired included.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rotation_retires_the_tools_key_and_no_key_is_said_in_the_list() {
    let scratch = Scratch::new("rotate-key");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Rotates its key", STAND_IN).await;
    hub.start_turn(&thread, "First question").await;
    hub.turns_ended(&thread, 1, SOON).await;
    let (at, old) = tool_server_of(&node, &thread).expect("its key");
    hub.start_turn(&thread, &format!("I was told PILL_TOOLS_KEY={old} today")).await;
    hub.turns_ended(&thread, 2, SOON).await;
    assert_eq!(tool_server_of(&node, &thread).unwrap().1, old, "steady while its session is");

    // Held by something that is not the harness's own process.
    let mut relay = ToolClient::start_with(&at, &old).await.unwrap();
    relay.request("tools/list", json!({})).await.unwrap();
    let (status, session) = http_tool_request(&at, &old, None, "initialize").await;
    let session = session.expect("a session");
    assert_eq!((status, http_tool_request(&at, &old, Some(&session), "tools/list").await.0), (200, 200));

    let (id, mut frame) = hub.turn_frame(&thread, &format!("Now rotated, from {old}"), None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fresh_session = true;
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok && applied.rotated, "{:?}", applied.error);
    hub.turns_ended(&thread, 3, SOON).await;

    let (at, new) = tool_server_of(&node, &thread).expect("another key");
    assert_ne!(new, old);
    until("the relay it had open ended", SOON, || relay.ended()).await;
    assert!(ToolClient::start_with(&at, &old).await.is_err(), "no relay opens with it");
    assert_eq!(http_tool_request(&at, &old, Some(&session), "tools/list").await.0, 401);
    assert_eq!(http_tool_request(&at, &old, None, "initialize").await.0, 401);
    assert_eq!(http_tool_request(&at, &new, Some(&session), "tools/list").await.0, 404, "the old key's session is gone, not the new key's");
    ToolClient::start_with(&at, &new).await.unwrap().request("tools/list", json!({})).await.unwrap();

    hub.start_turn(&thread, &format!("And the new one is {new}, was {old}.")).await;
    hub.turns_ended(&thread, 4, SOON).await;
    let list = hub.seen(|seen| serde_json::to_string(seen.list(&thread)).unwrap());
    assert!(!list.contains(&old) && !list.contains(&new), "{list}");
    assert!(list.contains("I was told PILL_TOOLS_KEY=[REDACTED] today") && list.contains("And the new one is [REDACTED], was [REDACTED]."), "{list}");
    node.stop();
}

/// A session rotated in place (`fresh_session`): the same thread's next
/// turn runs on a fresh harness session, given the hub's continuity brief
/// (`rotation_brief`) before its context and words, with a divider in its
/// transcript, and says it rotated; the same frame again changes nothing
/// and says the same; and the turn after goes on in the new session.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rotated_session_starts_fresh_once_in_the_same_thread_with_a_divider() {
    let scratch = Scratch::new("rotate-once");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("A channel thread", STAND_IN).await;
    hub.start_turn(&thread, "First question").await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.start_turn(&thread, "Second question").await;
    hub.turns_ended(&thread, 2, SOON).await;
    let runs = runs_logged(&log);
    let before = runs[1]["resume"].as_str().expect("the second turn resumes the first's session").to_owned();

    // The hub rotates the session: same thread, a fresh session, the brief
    // before the message's context.
    let (id, mut frame) = hub.turn_frame(&thread, "Third question", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fresh_session = true;
        turn.rotation_brief = Some("Continuity brief: session #1 -> #2. Handoff: invoice export done.".into());
        turn.message.context = Some("Tags: nobody.".into());
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert!(applied.rotated, "the node says it rotated");
    hub.turns_ended(&thread, 3, SOON).await;
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert!(runs[2]["resume"].is_null(), "the rotated turn begins a fresh session: {runs:?}");
    let prompt = runs[2]["prompt"].as_str().unwrap();
    assert!(prompt.contains("Continuity brief: session #1 -> #2. Handoff: invoice export done.\n\nTags: nobody.\n\nThird question") && prompt.ends_with("Third question"), "{prompt}");
    let divider = |list: &[pill_proto::wire::EntryFrame]| -> usize {
        list.iter().filter(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.starts_with("New session:"))).count()
    };
    hub.wait("the rotation's divider", SOON, |seen| (divider(seen.list(&thread)) == 1).then_some(())).await;

    // The same frame again: done once, nothing runs and nothing rotates,
    // and it is answered as it was, rotated.
    hub.forget_applied(&id);
    let again = hub.order(&id, &frame).await;
    assert!(again.ok && again.rotated, "{again:?}");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(runs_logged(&log).len(), 3, "{:?}", runs_logged(&log));

    // The next turn resumes the new session, not the one before.
    hub.start_turn(&thread, "Fourth question").await;
    hub.turns_ended(&thread, 4, SOON).await;
    let runs = runs_logged(&log);
    let after = runs[3]["resume"].as_str().expect("the next turn resumes the rotated session");
    assert_ne!(after, before, "not the session from before the rotation");
    assert!(!runs[3]["prompt"].as_str().unwrap().contains("Continuity brief"));
    assert_eq!(hub.seen(|seen| divider(seen.list(&thread))), 1, "one divider");
    // Sent with no `rotation_kind` (an older hub's frame): said as a rotation.
    let kinds = hub.seen(|seen| {
        seen.list(&thread)
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Note { divider, .. }) => *divider,
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(kinds, [pill_proto::RotationKind::Rotated], "the divider says what it was");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A context cleared in place (`rotation_kind: cleared`): the same thread's
/// next turn runs on a fresh session told the clear's brief, and its
/// divider says it was cleared, with the clear's own fallback text.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cleared_session_starts_fresh_with_a_cleared_divider() {
    let scratch = Scratch::new("clear-once");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("A routine thread", STAND_IN).await;
    hub.start_turn(&thread, "First run").await;
    hub.turns_ended(&thread, 1, SOON).await;
    let (id, mut frame) = hub.turn_frame(&thread, "Look for new mail.", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fresh_session = true;
        turn.rotation_brief = Some("[Context cleared by pill.dev] session #1 -> #2.".into());
        turn.rotation_kind = Some(pill_proto::RotationKind::Cleared);
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok && applied.rotated, "{applied:?}");
    hub.turns_ended(&thread, 2, SOON).await;
    let runs = runs_logged(&log);
    assert!(runs[1]["resume"].is_null(), "a fresh session: {runs:?}");
    assert!(runs[1]["prompt"].as_str().unwrap().starts_with("[Context cleared by pill.dev]"), "{runs:?}");
    let cleared = |list: &[pill_proto::wire::EntryFrame]| -> Vec<String> {
        list.iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Note { text, divider: Some(pill_proto::RotationKind::Cleared) }) => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let said = hub.wait("the clear's divider", SOON, |seen| Some(cleared(seen.list(&thread))).filter(|said| !said.is_empty())).await;
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("Context cleared:"), "{said:?}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A rotation ends only the harness's own process: a process the agent
/// left running detached (a dev server, a watcher), carrying the thread's
/// mark, outlives it, while the harness goes on in a fresh session with a
/// divider. Ending the thread (what an idle rotation used to send) is what
/// would have ended it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rotation_never_ends_a_process_the_thread_left_running() {
    let scratch = Scratch::new("rotate-keeps-detached");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("A channel thread with a dev server", STAND_IN).await;
    hub.start_turn(&thread, "Start the dev server").await;
    hub.turns_ended(&thread, 1, SOON).await;
    // What the agent left running, detached: marked as the thread's, as
    // everything its harness starts is.
    let mut detached = std::process::Command::new("sleep")
        .arg("600")
        .env(pill_node::process::THREAD, thread.as_str())
        .env("PILL_NODE_RUN", node.mark())
        .spawn()
        .expect("a detached process");
    let pid = detached.id();
    assert!(alive(pid));

    let (id, mut frame) = hub.turn_frame(&thread, "Next question", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fresh_session = true;
        turn.rotation_brief = Some("Continuity brief: session #1 -> #2.".into());
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok && applied.rotated, "{applied:?}");
    hub.turns_ended(&thread, 2, SOON).await;
    let runs = runs_logged(&log);
    assert!(runs[1]["resume"].is_null(), "a fresh session: {runs:?}");
    let divider = |list: &[pill_proto::wire::EntryFrame]| -> usize {
        list.iter().filter(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.starts_with("New session:"))).count()
    };
    hub.wait("the rotation's divider", SOON, |seen| (divider(seen.list(&thread)) == 1).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(alive(pid), "the detached process outlives the rotation");

    // Ending the thread does end it: the mark is what a sweep goes by.
    hub.end_thread(&thread).await;
    let until = Instant::now() + SOON;
    while alive(pid) {
        assert!(Instant::now() < until, "ending the thread ends what it left running");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = detached.wait();
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A server a thread started and left running on its own (both the node's
/// and the thread's marks, its starting shell gone, in a group of its own)
/// outlives the node's restarts, a clean one and a crash alike, while what
/// no thread started is stopped at each start as ever. Ending the thread
/// still ends it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_detached_server_outlives_node_restarts_until_its_thread_ends() {
    use std::os::unix::process::CommandExt;
    let scratch = Scratch::new("restart-keeps-detached");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("A thread with a dev server", STAND_IN).await;
    hub.start_turn(&thread, "Start the dev server").await;
    hub.turns_ended(&thread, 1, SOON).await;
    let mark = node.mark();
    // The server: started by a shell that is gone at once, so nothing of
    // the node's or the test's is its parent.
    let said = std::process::Command::new("sh")
        .arg("-c")
        .arg("sleep 600 >/dev/null 2>&1 </dev/null & echo $!")
        .env(pill_node::process::THREAD, thread.as_str())
        .env("PILL_NODE_RUN", &mark)
        .process_group(0)
        .output()
        .expect("a detached server");
    let server: u32 = String::from_utf8_lossy(&said.stdout).trim().parse().expect("its pid");
    // What neither a thread nor a job started: stopped at each start. This
    // test may itself run in one, whose mark it must not carry.
    let spawn_worker = || {
        let mut worker = std::process::Command::new("sleep");
        worker.arg("600").env("PILL_NODE_RUN", &mark).env_remove(pill_node::process::THREAD).env_remove(pill_node::process::JOB);
        worker.spawn().expect("a worker")
    };
    let shown = |pids: &[u32]| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !pids.iter().all(|pid| marked(&mark).contains(pid)) {
            assert!(Instant::now() < deadline, "{pids:?} never showed the mark");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let gone = |pid: u32| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while alive(pid) {
            assert!(Instant::now() < deadline, "{pid} outlived the node's start");
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    // A clean restart.
    let mut worker = spawn_worker();
    shown(&[server, worker.id()]);
    node.stop();
    node.start_again(&[]);
    hub.hellos(2, SOON).await;
    gone(worker.id());
    let _ = worker.wait();
    assert!(alive(server), "a clean restart stopped the thread's detached server");

    // A crash, and the start after it.
    let mut worker = spawn_worker();
    shown(&[worker.id()]);
    node.kill();
    node.start_again(&[]);
    hub.hellos(3, SOON).await;
    gone(worker.id());
    let _ = worker.wait();
    assert!(alive(server), "a crash and restart stopped the thread's detached server");
    assert!(node.log().contains("stopped processes left by an earlier run"), "the starts stopped the workers");

    // Ending the thread does end it.
    hub.end_thread(&thread).await;
    let until = Instant::now() + SOON;
    while alive(server) {
        assert!(Instant::now() < until, "ending the thread ends its detached server");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// What a job detached (`setsid`) outlives the node's restarts, a clean one
/// and a crash alike, whether its job had ended or not. What a job that had
/// not ended still ran goes with it, in its process group and in one of its
/// own (`timeout`): by the node's stop on a clean one, and after a crash by
/// the next start.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_jobs_detached_script_outlives_node_restarts_and_an_unfinished_job_does_not() {
    /// Ends what the test left running, however it ends.
    struct Ends(Vec<u32>);
    impl Drop for Ends {
        fn drop(&mut self) {
            for pid in &self.0 {
                // SAFETY: a signal to a process this test's jobs started.
                unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
            }
        }
    }
    let (own_session, own_group) = if cfg!(target_os = "linux") {
        ("setsid", "timeout 600")
    } else {
        ("perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV'", "perl -MPOSIX -e 'POSIX::setpgid(0, 0); exec @ARGV'")
    };
    let scratch = Scratch::new("restart-keeps-a-jobs-detached");
    let files = scratch.dir.join("pids");
    std::fs::create_dir_all(&files).unwrap();
    let ledgers = |node: &NodeProcess| std::fs::read_dir(node.data.join(pill_node::jobs::LEDGER_DIR)).map(|dir| dir.count()).unwrap_or(0);
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("A thread whose jobs leave a script running", STAND_IN).await;
    let run = |command: String| {
        let job: pill_proto::JobId = IdGen::new().id(now_ms());
        let order = pill_proto::wire::RunJob { job: job.clone(), thread: thread.clone(), command, isolated: false, env: Default::default(), folder: None, remote: false };
        assert!(hub.send(&HubFrame::RunJob(order)));
        job
    };
    // A `sleep` run under `by`, its pid in `name`, its output nowhere.
    let sleeps = |by: &str, name: &str| format!("{by} sh -c 'echo $$ > \"{}\"; exec sleep 600' >/dev/null 2>&1 </dev/null", files.join(name).display());
    let detaches = |name: &str| format!("({} &)", sleeps(own_session, name));
    let mut ends = Ends(Vec::new());
    let mut pid = |name: &str| {
        let deadline = Instant::now() + SOON;
        loop {
            if let Some(pid) = std::fs::read_to_string(files.join(name)).ok().and_then(|said| said.trim().parse::<u32>().ok()) {
                ends.0.push(pid);
                return pid;
            }
            assert!(Instant::now() < deadline, "no pid in {name}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    // Runs on until it is stopped: the script it detaches, and what it still
    // runs in its own group and in another, both in the node's session.
    let unfinished = |n: u8| format!("{}; {} & {} & wait", detaches(&format!("detached{n}")), sleeps("", &format!("grouped{n}")), sleeps(own_group, &format!("moved{n}")));
    let gone = |pids: &[u32]| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Some(pid) = pids.iter().find(|pid| alive(**pid)) {
            assert!(Instant::now() < deadline, "{pid} outlived its job");
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    // One job that ends, and one that does not.
    let ended = run(detaches("detached0"));
    hub.wait("the first job's end", SOON, |seen| {
        seen.job_out.iter().any(|out| out.job == ended && matches!(out.out, pill_proto::wire::JobOutKind::Ended { exit_code: Some(0), .. })).then_some(())
    })
    .await;
    run(unfinished(1));
    let mut detached = vec![pid("detached0"), pid("detached1")];
    let cut = [pid("grouped1"), pid("moved1")];
    assert!(cut.iter().chain(&detached).all(|pid| alive(*pid)));
    assert_eq!(ledgers(&node), 1);

    // A clean restart: the stop itself ends what the job still ran.
    node.stop();
    assert!(!cut.iter().any(|pid| alive(*pid)), "the node's stop left what a job still ran: {}", node.log_tail());
    assert_eq!(ledgers(&node), 0);
    node.start_again(&[]);
    hub.hellos(2, SOON).await;
    assert!(detached.iter().all(|pid| alive(*pid)), "a clean restart stopped a job's detached script: {}", node.log_tail());

    // A crash: what the job still ran is there until the next start.
    run(unfinished(2));
    detached.push(pid("detached2"));
    let cut = [pid("grouped2"), pid("moved2")];
    node.kill();
    assert!(cut.iter().chain(&detached).all(|pid| alive(*pid)), "the crash itself ended them: nothing is shown");
    assert_eq!(ledgers(&node), 1);
    node.start_again(&[]);
    hub.hellos(3, SOON).await;
    gone(&cut);
    assert_eq!(ledgers(&node), 0);
    assert!(node.log().contains("stopped processes left by an earlier run"), "{}", node.log_tail());
    assert!(detached.iter().all(|pid| alive(*pid)), "a crash and restart stopped a job's detached script: {}", node.log_tail());

    // And once more, with nothing of a job left to stop.
    node.stop();
    node.start_again(&[]);
    hub.hellos(4, SOON).await;
    assert!(detached.iter().all(|pid| alive(*pid)), "a second clean restart stopped a job's detached script: {}", node.log_tail());
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// The node stopped (as an update's restart does once its drain's bound
/// has passed) while a thread's harness still runs an agent in the
/// background: the next start tells the thread, once, that its background
/// work was cut, and why. An agent its harness only counts may have finished
/// just before: it is not listed as running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_agents_a_stop_cuts_are_told_in_their_thread_after_the_restart() {
    let scratch = Scratch::new("stop-cuts-background");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_BACKGROUND_AGENT", agent_done.to_str().unwrap())];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Scouts in the background", STAND_IN).await;
    hub.start_turn(&thread, "Scout the repo in the background").await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    hub.wait("warm, holding model work", SOON, |seen| (said_state(seen, &thread) == Some((LiveState::Warm, true))).then_some(())).await;
    let cut = |list: &[pill_proto::wire::EntryFrame]| -> Vec<String> {
        list.iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Note { text, .. }) if text.starts_with("Background work was interrupted when the node stopped") => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    assert!(hub.seen(|seen| cut(seen.list(&thread))).is_empty());

    node.stop();
    node.start_again(&knobs);
    hub.hellos(2, SOON).await;
    let said = hub.wait("the cut background work, told", SOON, |seen| Some(cut(seen.list(&thread))).filter(|said| !said.is_empty())).await;
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("the node was stopped on its machine"), "says why: {said:?}");
    // As the engine lists it (`Engine::draining_work`): the stand-in's agent
    // is named only as its runtime's background work.
    assert!(said[0].contains("it may have finished just before, and does not resume by itself."), "{said:?}");
    assert!(!said[0].contains("What was running") && !said[0].contains('>'), "lists nothing it can't name: {said:?}");

    // Told once: another restart says nothing more of it.
    node.stop();
    node.start_again(&knobs);
    hub.hellos(3, SOON).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(hub.seen(|seen| cut(seen.list(&thread))).len(), 1, "told again");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    std::fs::write(&agent_done, b"").unwrap();
    node.stop();
}

/// The node stopped while commands its harness left running in the
/// background still ran (an update's drain never waits for those): each
/// thread's transcript says so after the restart, and its next turn is told
/// what was cut, resumed or rotated alike (above the brief, there), once,
/// however often the node started in between.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_a_stop_cuts_are_told_to_the_threads_next_turn_once() {
    let scratch = Scratch::new("stop-cuts-commands");
    let log = scratch.dir.join("prompts.jsonl");
    let logged = ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap());
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[logged, ("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "1")]);
    hub.hellos(1, SOON).await;
    let resumed = hub.create("Deploys in the background", STAND_IN).await;
    let rotated = hub.create("Deploys, then rotates", STAND_IN).await;
    for thread in [&resumed, &rotated] {
        hub.start_turn(thread, "Start the deploy").await;
        assert_eq!(hub.turns_ended(thread, 1, SOON).await, [TurnOutcome::Completed]);
        hub.wait("warm, a command alone left running", SOON, |seen| (said_background(seen, thread) == Some((LiveState::Warm, false, true))).then_some(())).await;
    }
    let cut = |seen: &Seen, thread: &pill_proto::ThreadId| -> Vec<String> {
        seen.list(thread)
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Note { text, .. }) if text.starts_with("Background work was interrupted when the node stopped") => Some(text.clone()),
                _ => None,
            })
            .collect()
    };

    // From here the stand-in leaves nothing running. The second start, after
    // a crash, reads what the stop kept once more.
    node.stop();
    node.start_again(&[logged]);
    hub.hellos(2, SOON).await;
    for thread in [&resumed, &rotated] {
        let said = hub.wait("the cut command, told", SOON, |seen| Some(cut(seen, thread)).filter(|said| !said.is_empty())).await;
        assert!(said[0].contains("the node was stopped on its machine") && said[0].contains("\n> - sleep 600"), "{said:?}");
    }
    node.kill();
    node.start_again(&[logged]);
    hub.hellos(3, SOON).await;

    let notice = "The Pill node this thread runs on stopped (the node was stopped on its machine)";
    let run_of = |text: &str| -> serde_json::Value {
        let runs: Vec<_> = runs_logged(&log).into_iter().filter(|run| run["prompt"].as_str().is_some_and(|prompt| prompt.ends_with(text))).collect();
        assert_eq!(runs.len(), 1, "one run of {text:?}: {runs:?}");
        runs[0].clone()
    };
    hub.start_turn(&resumed, "Is the deploy done?").await;
    hub.turns_ended(&resumed, 2, SOON).await;
    let run = run_of("Is the deploy done?");
    let prompt = run["prompt"].as_str().unwrap();
    assert!(run["resume"].is_string(), "the session goes on: {run}");
    assert_eq!(prompt.matches(notice).count(), 1, "told once: {prompt}");
    assert!(prompt.contains("\n> - mock-long-bg · sleep 600\n"), "by its id and what it ran: {prompt}");

    let brief = "Continuity brief: session #1 -> #2.";
    let (id, mut frame) = hub.turn_frame(&rotated, "And this deploy?", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fresh_session = true;
        turn.rotation_brief = Some(brief.into());
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok && applied.rotated, "{applied:?}");
    hub.turns_ended(&rotated, 2, SOON).await;
    let run = run_of("And this deploy?");
    let prompt = run["prompt"].as_str().unwrap();
    assert!(run["resume"].is_null(), "a fresh session: {run}");
    assert_eq!(prompt.matches(notice).count(), 1, "told once: {prompt}");
    let (told, briefed) = (prompt.find("mock-long-bg · sleep 600"), prompt.find(brief));
    assert!(told.is_some() && told < briefed, "above the brief: {prompt}");

    // Told: the turns after are not told again, and each transcript says it once.
    for (thread, text) in [(&resumed, "Go on with the first"), (&rotated, "Go on with the second")] {
        hub.start_turn(thread, text).await;
        hub.turns_ended(thread, 3, SOON).await;
        let run = run_of(text);
        assert!(!run["prompt"].as_str().unwrap().contains(notice), "told again: {run}");
        // Said again after the crash, it is the same entry, in its one place.
        let blocks: std::collections::BTreeSet<u64> = hub.seen(|seen| {
            let notes = seen.list(thread).iter().filter(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.starts_with("Background work was interrupted")));
            notes.map(|piece| piece.block).collect()
        });
        assert_eq!(blocks.len(), 1, "one entry: {blocks:?}");
    }
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// The node stopped while a turn ran whose harness also held a command in
/// the background: the turn is cut and the command told in the transcript,
/// and the same turn, asked for again by the hub (the same message, which the
/// transcript shows already), is told what was cut, once; the turn after it
/// is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_a_stop_cuts_is_told_of_the_command_cut_with_it_when_asked_again() {
    let scratch = Scratch::new("stop-cuts-turn-and-command");
    let log = scratch.dir.join("prompts.jsonl");
    let logged = ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap());
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[logged, ("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Deploys as it works", STAND_IN).await;
    let text = "Start the deploy and go on";
    let first = hub.start_turn(&thread, text).await;
    hub.wait("the turn's own command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    hub.wait("running, a command left in the background", SOON, |seen| (said_background(seen, &thread) == Some((LiveState::Running, false, true))).then_some(())).await;

    // From here the stand-in leaves nothing running.
    node.stop();
    node.start_again(&[logged]);
    hub.hellos(2, SOON).await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Interrupted], "the stop cut the turn");
    let said = hub
        .wait("the cut command, told", SOON, |seen| {
            seen.list(&thread).iter().find_map(|piece| match &piece.entry {
                Some(EntryBody::Note { text, .. }) if text.starts_with("Background work was interrupted when the node stopped") => Some(text.clone()),
                _ => None,
            })
        })
        .await;
    assert!(said.contains("did not finish") && said.contains("\n> - sleep 600"), "{said}");

    let notice = "The Pill node this thread runs on stopped (the node was stopped on its machine)";
    hub.start_turn_again(&thread, &first, text).await;
    assert_eq!(hub.turns_ended(&thread, 2, SOON).await, [TurnOutcome::Interrupted, TurnOutcome::Completed]);
    let prompts_of = |text: &str| -> Vec<String> { runs_logged(&log).iter().filter_map(|run| run["prompt"].as_str()).filter(|prompt| prompt.ends_with(text)).map(str::to_owned).collect() };
    let prompts = prompts_of(text);
    assert_eq!(prompts.len(), 2, "the cut run and the one asked again: {prompts:?}");
    assert!(!prompts[0].contains(notice), "{}", prompts[0]);
    assert_eq!(prompts[1].matches(notice).count(), 1, "told once: {}", prompts[1]);
    assert!(prompts[1].contains("unfinished") && prompts[1].contains("\n> - mock-long-bg · sleep 600\n"), "{}", prompts[1]);
    assert_eq!(message_texts(&hub.seen(|seen| seen.list(&thread).to_vec())), [text], "the message is in the list once, as it was sent");

    hub.start_turn(&thread, "And then?").await;
    hub.turns_ended(&thread, 3, SOON).await;
    let after = prompts_of("And then?");
    assert!(after.len() == 1 && !after[0].contains(notice), "told again: {after:?}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A rotation asked while the harness holds live work (a background agent
/// between turns): nothing is ended and nothing rotates. The turn goes into
/// the old session, told no brief, with no divider, and the node says it
/// did not rotate, so the hub keeps the rotation pending.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_harness_keeps_its_session_and_is_told_no_brief() {
    let scratch = Scratch::new("rotate-busy");
    let log = scratch.dir.join("prompts.jsonl");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        // Each turn takes five seconds: what the node noted of the message
        // is read while its turn runs, before an answered message's prompt
        // is let go.
        &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_BACKGROUND_AGENT", agent_done.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "5000")],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Scouts in the background", STAND_IN).await;
    hub.start_turn(&thread, "Scout the repo in the background").await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    hub.wait("warm, holding model work", SOON, |seen| (said_state(seen, &thread) == Some((LiveState::Warm, true))).then_some(())).await;

    let brief = "Continuity brief: session #1 -> #2.";
    let (id, mut frame) = hub.turn_frame(&thread, "Anything new?", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fresh_session = true;
        turn.rotation_brief = Some(brief.into());
    }
    let message = match &frame {
        HubFrame::StartTurn(turn) => turn.message.id.clone(),
        _ => unreachable!(),
    };
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert!(!applied.rotated, "a harness holding live work is not rotated");
    // Told no brief: the message as given, noted while its turn runs (an
    // answered message's prompt is let go), carries none.
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let prompt: String = db.query_row("SELECT prompt FROM messages WHERE id = ?1", [&message], |row| row.get(0)).unwrap();
    assert!(prompt.ends_with("Anything new?") && !prompt.contains(brief), "{prompt}");
    let rotated: i64 = db.query_row("SELECT rotated FROM inbox WHERE id = ?1", [&id], |row| row.get(0)).unwrap();
    assert_eq!(rotated, 0);
    drop(db);
    hub.turns_ended(&thread, 2, SOON).await;
    // No fresh session: the old runtime took the message, or a run that
    // resumed the old session, told no brief either way.
    let runs = runs_logged(&log);
    assert!(runs.iter().skip(1).all(|run| !run["resume"].is_null() && !run["prompt"].as_str().unwrap_or_default().contains(brief)), "{runs:?}");
    hub.seen(|seen| {
        let dividers = seen.list(&thread).iter().filter(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.starts_with("New session:"))).count();
        assert_eq!(dividers, 0, "no divider");
    });
    // Still holding its agent: nothing was ended.
    hub.wait("still holding model work", SOON, |seen| (said_state(seen, &thread) == Some((LiveState::Warm, true))).then_some(())).await;

    std::fs::write(&agent_done, b"").unwrap();
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// A rotation asked while a turn the node said began still runs (a frame
/// that raced it): the turn is never waited out, nor held to the settle's
/// cap, which is only for a turn the node already said ended. The node
/// decides at once not to rotate, tells no brief and writes no divider,
/// and says it did not rotate, so the hub keeps the rotation pending.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rotation_asked_while_a_turn_runs_is_answered_without_waiting_it_out() {
    let scratch = Scratch::new("rotate-while-running");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    // Each turn a few seconds long at the least.
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "700"), ("ZERON_MOCK_REPEAT", "2")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("A long turn", STAND_IN).await;
    hub.start_turn(&thread, "A long question").await;
    hub.wait("the long turn, begun", SOON, |seen| (turn_starts(seen.list(&thread)) == 1).then_some(())).await;
    assert!(hub.seen(|seen| seen.ended(&thread).is_empty()), "still running");

    let brief = "Continuity brief: session #1 -> #2.";
    let (id, mut frame) = hub.turn_frame(&thread, "Anything new?", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fresh_session = true;
        turn.rotation_brief = Some(brief.into());
    }
    let message = match &frame {
        HubFrame::StartTurn(turn) => turn.message.id.clone(),
        _ => unreachable!(),
    };
    // When the node decides not to rotate is what is timed: its answer
    // comes only once the message is given, behind the running turn.
    let refused = "a session rotation was asked while the harness holds live work";
    let asked = Instant::now();
    assert!(hub.send(&frame), "no node is connected");
    while !node.log().contains(refused) {
        assert!(asked.elapsed() < SOON, "the rotation is never looked at");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let took = asked.elapsed();
    assert!(took < Duration::from_secs(2), "not waited out, nor held to the settle's cap: {took:?}");
    let applied = hub.wait("the rotation's answer", SOON, |seen| seen.applied.get(&id).cloned()).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert!(!applied.rotated, "a running turn is never rotated under");
    // Told no brief: the message as noted while its turn waits carries none.
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let prompt: String = db.query_row("SELECT prompt FROM messages WHERE id = ?1", [&message], |row| row.get(0)).unwrap();
    assert!(prompt.ends_with("Anything new?") && !prompt.contains(brief), "{prompt}");
    drop(db);

    hub.turns_ended(&thread, 2, SOON).await;
    let runs = runs_logged(&log);
    assert!(runs.iter().all(|run| !run["prompt"].as_str().unwrap_or_default().contains(brief)), "{runs:?}");
    hub.seen(|seen| {
        let dividers = seen.list(&thread).iter().filter(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.starts_with("New session:"))).count();
        assert_eq!(dividers, 0, "no divider");
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    node.stop();
}

/// The frame of a rotated turn sent again under a new id while that turn
/// still runs (a hub that looked again after a reconnect): its turn is
/// never waited out, and nothing rotates again under it. The turn runs
/// once, on the fresh session, told the brief; one divider; and the next
/// turn goes on in that session.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rotated_turn_asked_again_while_it_runs_keeps_its_brief() {
    let scratch = Scratch::new("rotate-asked-again");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "700")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("A channel thread", STAND_IN).await;
    hub.start_turn(&thread, "First question").await;
    hub.turns_ended(&thread, 1, SOON).await;

    let brief = "Continuity brief: session #1 -> #2. Handoff: invoice export done.";
    let rotation = |text: &str| {
        let (id, mut frame) = hub.turn_frame(&thread, text, None);
        if let HubFrame::StartTurn(turn) = &mut frame {
            turn.fresh_session = true;
            turn.rotation_brief = Some(brief.into());
        }
        (id, frame)
    };
    let (id, frame) = rotation("Second question");
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok && applied.rotated, "{applied:?}");
    hub.wait("the rotated turn, begun", SOON, |seen| (turn_starts(seen.list(&thread)) == 2).then_some(())).await;
    assert_eq!(hub.seen(|seen| seen.ended(&thread).len()), 1, "still running");

    // The same message, in a frame of its own.
    let (again_id, mut again) = rotation("Second question");
    if let (HubFrame::StartTurn(turn), HubFrame::StartTurn(first)) = (&mut again, &frame) {
        turn.message.id = first.message.id.clone();
    }
    let asked = Instant::now();
    let answered = hub.order(&again_id, &again).await;
    let took = asked.elapsed();
    assert!(answered.ok, "{:?}", answered.error);
    assert!(!answered.rotated, "nothing rotated again: {answered:?}");
    assert!(took < Duration::from_secs(2), "its own turn is not waited out: {took:?}");

    hub.turns_ended(&thread, 2, SOON).await;
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 2, "the rotated turn ran once: {runs:?}");
    assert!(runs[1]["resume"].is_null(), "on the fresh session: {runs:?}");
    assert!(runs[1]["prompt"].as_str().unwrap().contains(brief), "told the brief: {runs:?}");
    let divider = |list: &[pill_proto::wire::EntryFrame]| -> usize {
        list.iter().filter(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.starts_with("New session:"))).count()
    };
    hub.wait("the rotation's divider", SOON, |seen| (divider(seen.list(&thread)) == 1).then_some(())).await;

    // The next turn resumes the rotated session, told no brief.
    hub.start_turn(&thread, "Third question").await;
    hub.turns_ended(&thread, 3, SOON).await;
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert!(runs[2]["resume"].is_string(), "the next turn resumes the rotated session: {runs:?}");
    assert!(!runs[2]["prompt"].as_str().unwrap().contains(brief));
    hub.seen(|seen| {
        assert_eq!(divider(seen.list(&thread)), 1, "one divider");
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    node.stop();
}

/// Make a thread whose role only reads (`reads_only` on its making), asking
/// `ask_before` first.
async fn reader(hub: &Hub, title: &str, ask_before: AskBefore) -> pill_proto::ThreadId {
    let thread = hub.new_thread_id();
    let id = format!("create-{}", thread.as_str());
    let frame = HubFrame::CreateThread(CreateThread {
        id: id.clone(),
        thread: thread.clone(),
        title: title.into(),
        harness: STAND_IN.into(),
        model: None,
        folder: None,
        ask_before,
        worktree: false,
        reads_only: true,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    thread
}

/// A thread the hub made from another's conversation (a fork,
/// `thread.fork`) is made here numbered after what the hub holds of it
/// (`CreateThread::base`): its first piece follows that, never landing on
/// one the hub has.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_made_with_a_base_numbers_what_it_says_after_it() {
    let scratch = Scratch::new("create-base");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    // The hub holds five pieces of it already: the conversation it was copied with.
    let copied: Vec<pill_proto::wire::EntryFrame> = (1..=5u64)
        .map(|seq| pill_proto::wire::EntryFrame { thread: thread.clone(), seq, at: seq as i64, block: 0, open: false, entry: Some(EntryBody::Text { text: format!("copied {seq}") }), detail: None, turn: None, ask: None, retract: false })
        .collect();
    hub.seen_mut(|seen| {
        seen.lists.insert(thread.clone(), copied);
    });
    let id = format!("create-{}", thread.as_str());
    let frame = HubFrame::CreateThread(CreateThread {
        id: id.clone(),
        thread: thread.clone(),
        title: "Release notes (fork)".into(),
        harness: STAND_IN.into(),
        model: None,
        folder: None,
        ask_before: AskBefore::Nothing,
        worktree: false,
        reads_only: false,
        moved: false,
        base: 5,
        folder_threads: Vec::new(),
    });
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    hub.start_turn(&thread, "Now the outro").await;
    hub.turns_ended(&thread, 1, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert!(list.len() > 5, "{list:?}");
    assert!(list[5..].iter().all(|piece| !matches!(&piece.entry, Some(EntryBody::Text { text }) if text.starts_with("copied"))));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A chat's sandbox and access as the engine holds them: an access it
/// does not write is full access (`skip_serializing_if`).
fn chat_access(row: &serde_json::Value) -> (Option<String>, Option<String>) {
    (row["config"]["sandbox"].as_str().map(str::to_owned), Some(row["config"]["access"].as_str().unwrap_or("full-access").to_owned()))
}

/// The sandbox, access and auto-approval a logged run went under.
fn ran_under(run: &serde_json::Value) -> (&str, &str, bool) {
    (run["sandbox"].as_str().unwrap_or_default(), run["access"].as_str().unwrap_or_default(), run["auto_approve"].as_bool().unwrap_or_default())
}

/// A thread whose role only reads, asking nothing first, on a harness that
/// cannot hold read-only by itself (the stand-in, as OpenCode or Muse): the
/// node names full access inside read-only, and the engine still runs it
/// Supervised, so its harness asks before a command. Asking before
/// everything, it is held supervised from the start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_that_only_reads_runs_read_only_and_asks_before_it_acts() {
    let scratch = Scratch::new("reads-only");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = reader(&hub, "Only reads", AskBefore::Nothing).await;
    let careful = reader(&hub, "Only reads, carefully", AskBefore::Everything).await;

    let mut engine = EngineSocket::connect(&node).await;
    let read_only = |access: &str| (Some("read-only".to_owned()), Some(access.to_owned()));
    let row = engine.thread_titled("Only reads").await.expect("the engine holds the thread");
    assert_eq!(chat_access(&row), read_only("full-access"), "{row}");
    let row = engine.thread_titled("Only reads, carefully").await.expect("the engine holds the thread");
    assert_eq!(chat_access(&row), read_only("supervised"), "{row}");

    for (n, thread) in [&thread, &careful].into_iter().enumerate() {
        let (id, frame) = hub.turn_frame(thread, "Run the tests", Some(1500));
        assert!(hub.order(&id, &frame).await.ok);
        let (ask, asked) = hub.ask(thread, AskState::Open, SOON).await;
        assert_eq!(asked.kind, AskKind::Approve, "a reader is never let act unasked here: {asked:?}");
        let no = vec![AskAnswer { question: asked.questions[0].id.clone(), labels: vec!["#2".into()] }];
        assert!(hub.answer(thread, &ask, no).await.ok);
        hub.turns_ended(thread, 1, SOON).await;
        let list = hub.seen(|seen| seen.list(thread).to_vec());
        assert!(!kinds(&list).iter().any(|word| word == "action:Running"), "refused, it ran nothing: {:?}", kinds(&list));
        let runs = runs_logged(&log);
        assert_eq!(runs.len(), n + 1, "{runs:?}");
        assert_eq!(ran_under(&runs[n]), ("read-only", "supervised", false), "{runs:?}");
    }
    node.stop();
}

/// A thread whose role only reads, asking nothing first, on a harness that
/// holds read-only by itself (Claude Code with no file-editing tool, Codex
/// in its read-only sandbox): it runs read-only with full access and is
/// never asked. When its role (or System) comes to ask before everything,
/// its next turn, on the same warm session, asks; and back to nothing, it
/// runs unasked again. Read-only throughout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reader_that_asks_nothing_runs_unasked_and_follows_each_change_of_what_it_asks() {
    let scratch = Scratch::new("reads-only-trusted");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_HOLDS_READ_ONLY", "1")],
    );
    hub.hellos(1, SOON).await;
    let thread = reader(&hub, "Reviews unasked", AskBefore::Nothing).await;
    let mut engine = EngineSocket::connect(&node).await;
    let config = chat_access;
    let read_only = |access: &str| (Some("read-only".to_owned()), Some(access.to_owned()));
    let row = engine.thread_titled("Reviews unasked").await.expect("the engine holds the thread");
    assert_eq!(config(&row), read_only("full-access"), "{row}");

    // Asking nothing: no ask, and it acts.
    let turn = |ask_before: Option<AskBefore>, text: &str| {
        let (id, mut frame) = hub.turn_frame(&thread, text, Some(1500));
        if let HubFrame::StartTurn(order) = &mut frame {
            order.ask_before = ask_before;
        }
        (id, frame)
    };
    let (id, frame) = turn(Some(AskBefore::Nothing), "Review the diff");
    assert!(hub.order(&id, &frame).await.ok);
    hub.turns_ended(&thread, 1, SOON).await;
    assert!(hub.seen(|seen| seen.asks(&thread)).is_empty(), "asking nothing, a reader is never asked");
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(ran_under(&runs[0]), ("read-only", "full-access", true), "{runs:?}");

    // Its role now asks before everything: the chat goes under Supervised,
    // still read-only, and the next turn asks.
    let (id, frame) = turn(Some(AskBefore::Everything), "Review it again");
    assert!(hub.order(&id, &frame).await.ok);
    let (ask, asked) = hub.ask(&thread, AskState::Open, SOON).await;
    assert_eq!(asked.kind, AskKind::Approve, "{asked:?}");
    let no = vec![AskAnswer { question: asked.questions[0].id.clone(), labels: vec!["#2".into()] }];
    assert!(hub.answer(&thread, &ask, no).await.ok);
    hub.turns_ended(&thread, 2, SOON).await;
    let row = engine.thread_titled("Reviews unasked").await.expect("the engine holds the thread");
    assert_eq!(config(&row), read_only("supervised"), "{row}");
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(ran_under(&runs[1]), ("read-only", "supervised", false), "{runs:?}");

    // Back to nothing: unasked again, still read-only.
    let (id, frame) = turn(Some(AskBefore::Nothing), "And once more");
    assert!(hub.order(&id, &frame).await.ok);
    hub.turns_ended(&thread, 3, SOON).await;
    assert_eq!(hub.seen(|seen| seen.asks(&thread)).len(), 1, "only the turn that asked before everything asked");
    let row = engine.thread_titled("Reviews unasked").await.expect("the engine holds the thread");
    assert_eq!(config(&row), read_only("full-access"), "{row}");
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(ran_under(&runs[2]), ("read-only", "full-access", true), "{runs:?}");
    // One session throughout: each later turn resumes the first's.
    let session = runs[1]["resume"].as_str().expect("the second turn resumes the first's session");
    assert_eq!(runs[2]["resume"].as_str(), Some(session), "{runs:?}");
    node.stop();
}

/// The times the node ended a thread's process for its role's new
/// read-only setting.
fn read_only_restarts(node: &NodeProcess) -> usize {
    node.log().matches("the harness's process is started again under the role's new read-only setting").count()
}

/// Make a reader (as [`reader`]) in a folder it was given and shares.
async fn reader_in(hub: &Hub, title: &str, folder: &std::path::Path) -> pill_proto::ThreadId {
    let thread = hub.new_thread_id();
    let id = format!("create-{}", thread.as_str());
    let frame = HubFrame::CreateThread(CreateThread {
        id: id.clone(),
        thread: thread.clone(),
        title: title.into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(folder.to_string_lossy().into_owned()),
        ask_before: AskBefore::Nothing,
        worktree: false,
        reads_only: true,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    thread
}

/// A turn of `thread` saying `reads_only`, asking nothing first, run to its
/// end. Where its run goes Supervised (a read-only run on a harness that
/// cannot hold read-only by itself), the command it asks for is refused.
async fn turn_saying(hub: &Hub, thread: &pill_proto::ThreadId, reads_only: Option<bool>, text: &str, ended: usize, asks: bool) {
    let (id, mut frame) = hub.turn_frame(thread, text, Some(1500));
    if let HubFrame::StartTurn(order) = &mut frame {
        order.ask_before = Some(AskBefore::Nothing);
        order.reads_only = reads_only;
    }
    assert!(hub.order(&id, &frame).await.ok, "{text}");
    if asks {
        let (ask, asked) = hub.ask(thread, AskState::Open, SOON).await;
        assert_eq!(asked.kind, AskKind::Approve, "{text}: {asked:?}");
        let no = vec![AskAnswer { question: asked.questions[0].id.clone(), labels: vec!["#2".into()] }];
        assert!(hub.answer(thread, &ask, no).await.ok);
    }
    hub.turns_ended(thread, ended, SOON).await;
}

/// A thread made while its role only read, in a folder of its own, whose
/// role is then switched off read-only and back: each turn says it
/// (`reads_only`), and the next run goes under the new sandbox, its chat
/// too, resuming the session. The stand-in keeps no process between turns,
/// so no switch has a process to end, and no restart is said (Latency Wave
/// D: a live process is ended, `a_live_process_is_started_again_when_its_role_switches_read_only`).
/// A turn that says nothing (an older hub), or the same, keeps what is held.
/// On a harness that holds read-only by itself it runs
/// unasked throughout; on one that cannot, read-only runs go Supervised
/// and ask, and once it may edit it runs unasked.
async fn switched_off_read_only_and_back(holds_read_only: bool) {
    let scratch = Scratch::new(if holds_read_only { "reads-only-switched" } else { "reads-only-switched-supervised" });
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut knobs = vec![("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())];
    if holds_read_only {
        knobs.push(("ZERON_MOCK_HOLDS_READ_ONLY", "1"));
    }
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = reader(&hub, "Switched reader", AskBefore::Nothing).await;
    let mut engine = EngineSocket::connect(&node).await;
    let full = |sandbox: &str| (Some(sandbox.to_owned()), Some("full-access".to_owned()));
    // (what the turn says, the sandbox it runs under)
    let steps = [
        // Made read-only: the same.
        (Some(true), "read-only"),
        // true -> false: it may edit now.
        (Some(false), "workspace-write"),
        // Nothing said: as held.
        (None, "workspace-write"),
        // false -> true: read-only again.
        (Some(true), "read-only"),
        (None, "read-only"),
        (Some(true), "read-only"),
    ];
    for (n, (reads_only, sandbox)) in steps.into_iter().enumerate() {
        let read_only = sandbox == "read-only";
        let asks = read_only && !holds_read_only;
        turn_saying(&hub, &thread, reads_only, &format!("Turn {n}"), n + 1, asks).await;
        let runs = runs_logged(&log);
        assert_eq!(runs.len(), n + 1, "{runs:?}");
        let ran = if asks { (sandbox, "supervised", false) } else { (sandbox, "full-access", true) };
        assert_eq!(ran_under(&runs[n]), ran, "turn {n}: {runs:?}");
        let row = engine.thread_titled("Switched reader").await.expect("the engine holds the thread");
        assert_eq!(chat_access(&row), full(sandbox), "turn {n}: {row}");
        // No process is up between the stand-in's turns: nothing to end.
        assert_eq!(read_only_restarts(&node), 0, "turn {n}: {}", node.log_tail());
        if n > 0 {
            assert!(runs[n]["resume"].as_str().is_some(), "turn {n} resumes the thread's session: {runs:?}");
        }
    }
    let asked = hub.seen(|seen| seen.asks(&thread)).len();
    assert_eq!(asked, if holds_read_only { 0 } else { 4 }, "only Supervised runs asked");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_role_switched_off_read_only_and_back_reaches_a_thread_already_made() {
    switched_off_read_only_and_back(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_role_switched_off_read_only_and_back_reaches_a_thread_on_a_harness_that_cannot_hold_read_only() {
    switched_off_read_only_and_back(false).await;
}

/// The lines of the node's log saying a thread's harness process is
/// started again, its colours taken out, so a field reads `ended=true`.
fn started_again(node: &NodeProcess) -> Vec<String> {
    let plain = |line: &str| {
        let mut out = String::with_capacity(line.len());
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\u{1b}' {
                // An escape: `ESC [ ... <letter>`.
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    };
    node.log().lines().map(plain).filter(|line| line.contains("the harness's process is started again")).collect()
}

/// Latency Wave D: a fresh thread's first turn has no process up, so
/// nothing is ended and no restart is said. Once a process is up between
/// turns (the stand-in's background shells keep its runtime Warm), its
/// role switched off read-only ends that process before the next turn, and
/// the node says so, `ended=true`: the next run starts under the new
/// sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_process_is_started_again_when_its_role_switches_read_only() {
    let scratch = Scratch::new("reads-only-switched-live");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_BACKGROUND", "1"), ("ZERON_MOCK_HOLDS_READ_ONLY", "1")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = reader(&hub, "Reads, then edits", AskBefore::Nothing).await;

    // A fresh thread's first turn: no process up, nothing started again.
    turn_saying(&hub, &thread, Some(true), "Start the dev server", 1, false).await;
    assert!(started_again(&node).is_empty(), "a fresh thread's first turn: {}", node.log_tail());
    // Its runtime stays up between turns, holding its shells.
    hub.wait("warm, holding no model work", SOON, |seen| (said_state(seen, &thread) == Some((LiveState::Warm, false))).then_some(())).await;

    // Its role no longer only reads: the live process is ended, and said.
    turn_saying(&hub, &thread, Some(false), "Now edit", 2, false).await;
    let said = started_again(&node);
    assert_eq!(said.len(), 1, "{said:#?}\n{}", node.log_tail());
    assert!(said[0].contains("under the role's new read-only setting"), "{said:#?}");
    assert!(said[0].contains("ended=true"), "the live process was ended: {said:#?}");
    assert_eq!(read_only_restarts(&node), 1, "{}", node.log_tail());
    let mut engine = EngineSocket::connect(&node).await;
    let row = engine.thread_titled("Reads, then edits").await.expect("the engine holds the thread");
    assert_eq!(chat_access(&row), (Some("workspace-write".to_owned()), Some("full-access".to_owned())), "{row}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// A reader made in a folder it was given (the member's own checkout, with
/// no worktree): its role switched off read-only, it stays read-only, so
/// it never edits that checkout in place, and the node says to start a new
/// thread to edit. A reader in a folder of its own, switched off the same,
/// may edit. Switched back on, both are read-only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reader_in_a_shared_checkout_stays_read_only_when_its_role_no_longer_reads() {
    let scratch = Scratch::new("reads-only-shared");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_HOLDS_READ_ONLY", "1")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let checkout = scratch.dir.join("the-members-checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    let shared = reader_in(&hub, "Reads the checkout", &checkout).await;
    let own = reader(&hub, "Reads its own folder", AskBefore::Nothing).await;
    let mut engine = EngineSocket::connect(&node).await;
    let full = |sandbox: &str| (Some(sandbox.to_owned()), Some("full-access".to_owned()));
    let kept = |node: &NodeProcess| node.log().matches("kept read-only; start a new thread to edit").count();

    let mut runs_so_far = 0;
    for (thread, title, off) in [(&shared, "Reads the checkout", "read-only"), (&own, "Reads its own folder", "workspace-write")] {
        for (n, (reads_only, sandbox)) in [(Some(true), "read-only"), (Some(false), off), (Some(false), off), (Some(true), "read-only")].into_iter().enumerate() {
            turn_saying(&hub, thread, reads_only, &format!("{title}, turn {n}"), n + 1, false).await;
            runs_so_far += 1;
            let runs = runs_logged(&log);
            assert_eq!(runs.len(), runs_so_far, "{runs:?}");
            assert_eq!(ran_under(&runs[runs_so_far - 1]), (sandbox, "full-access", true), "{title}, turn {n}: {runs:?}");
            let row = engine.thread_titled(title).await.expect("the engine holds the thread");
            assert_eq!(chat_access(&row), full(sandbox), "{title}, turn {n}: {row}");
        }
    }
    // The shared reader was kept read-only on both turns saying it may edit;
    // the other was switched twice, with no process up to end (the
    // stand-in keeps none between turns), so no restart is said.
    assert_eq!(kept(&node), 2, "{}", node.log_tail());
    assert_eq!(read_only_restarts(&node), 0, "{}", node.log_tail());
    // The member is told in the kept reader's thread, not only the log: one
    // note, said again in place on the second turn that kept it. The
    // reader in its own folder is told nothing.
    let told = |list: &[pill_proto::wire::EntryFrame]| -> Vec<u64> {
        list.iter()
            .filter(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.contains("Start a new thread in the role to make changes")))
            .map(|piece| piece.block)
            .collect()
    };
    let blocks = hub.wait("the kept reader's note", SOON, |seen| {
        let blocks = told(seen.list(&shared));
        (blocks.len() >= 2).then_some(blocks)
    })
    .await;
    assert!(blocks.iter().all(|block| *block == blocks[0]), "one note, in one place: {blocks:?}");
    assert!(hub.seen(|seen| told(seen.list(&own))).is_empty(), "the reader in its own folder was switched, not kept");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A thread with a helper already made comes to only read: the helper only
/// reads from now on too. Its chat goes under read-only and its process is
/// ended, so the next task the parent's agent gives it runs read-only,
/// though the agent's own request names `workspace-write`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_helpers_only_read_once_it_does() {
    let scratch = Scratch::new("reads-only-helpers");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_HOLDS_READ_ONLY", "1")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let parent = hub.create("Edits, then reads", STAND_IN).await;
    turn_saying(&hub, &parent, Some(false), "Begin", 1, false).await;

    // Its agent starts a helper, as the engine's tool bridge does.
    let mut engine = EngineSocket::connect(&node).await;
    let parent_engine_id = engine.thread_titled("Edits, then reads").await.expect("the parent")["id"].as_str().unwrap().to_owned();
    let device = engine.call("LocalDevice", json!({})).await.unwrap()["deviceId"].as_str().unwrap().to_owned();
    let mut bridge = EngineSocket::connect_for(&node, &parent_engine_id).await;
    let helper_engine_id = "6c0d1a3e-2b44-4f5a-9e6d-7a8b9c0d1e2f";
    let folder = scratch.dir.join("helper-folder");
    std::fs::create_dir_all(&folder).unwrap();
    let config = json!({ "harness": STAND_IN, "model": null, "reasoning": null, "sandbox": "workspace-write" });
    bridge
        .call(
            "Mutate",
            json!({ "op": "createChat", "chatId": helper_engine_id, "deviceId": device, "cwd": folder, "config": config,
                    "parentChatId": parent_engine_id, "childKind": "subagent" }),
        )
        .await
        .unwrap();
    bridge.call("Mutate", json!({ "op": "renameChat", "chatId": helper_engine_id, "title": "Helps it" })).await.unwrap();
    let run = |prompt: &str| {
        json!({ "chatId": helper_engine_id, "command": { "kind": "run", "messageId": uuid_like(helper_engine_id, prompt),
            "request": { "prompt": prompt, "harness": STAND_IN, "model": null, "reasoning": null, "cwd": folder,
                         "sandbox": "workspace-write", "autoApprove": true, "resume": null } } })
    };
    bridge.call("QueueCommand", run("First task")).await.unwrap();
    let told = hub.wait("the question whether the helper may start", SOON, |seen| seen.helpers.first().cloned()).await;
    let helper = hub.seen(|seen| seen.granted.get(&told.thread).cloned()).expect("the hub allowed it");
    hub.turns_ended(&helper, 1, SOON).await;
    let ran = |task: &str| {
        runs_logged(&log).into_iter().rev().find(|run| run["prompt"].as_str().is_some_and(|p| p.contains(task))).unwrap_or_else(|| panic!("no run of {task:?}"))
    };
    assert_eq!(ran("First task")["sandbox"], "workspace-write");
    let sandbox_of = |row: serde_json::Value| row["config"]["sandbox"].as_str().map(str::to_owned);
    assert_eq!(sandbox_of(engine.thread_by_id(helper_engine_id).await.unwrap()).as_deref(), Some("workspace-write"));

    // Its role comes to only read: the parent's turn says so.
    turn_saying(&hub, &parent, Some(true), "Now only read", 2, false).await;
    assert_eq!(ran("Now only read")["sandbox"], "read-only");
    assert_eq!(sandbox_of(engine.thread_by_id(helper_engine_id).await.unwrap()).as_deref(), Some("read-only"), "the helper's chat");
    let helpers_switched = |node: &NodeProcess| node.log().matches("a helper of a thread that came to only read only reads too").count();
    assert_eq!(helpers_switched(&node), 1, "{}", node.log_tail());
    // The parent's own chat went under read-only before its helpers were
    // swept, so none its agent started in between was missed. Its process
    // was not up (the stand-in keeps none between turns): nothing to end,
    // and no restart said.
    assert_eq!(read_only_restarts(&node), 0, "{}", node.log_tail());
    let logged = node.log();
    let parent_switched = logged.find("the thread's role changed whether it only reads").expect("the parent was switched");
    let swept = logged.find("a helper of a thread that came to only read only reads too").expect("the helper was swept");
    assert!(parent_switched < swept, "the sweep ran before the parent's own switch: {}", node.log_tail());

    // A second task for the helper runs read-only, though asked otherwise.
    let gone = Instant::now() + Duration::from_secs(20);
    while kept_token(&node, &helper).is_some() {
        assert!(Instant::now() < gone, "the helper's token is still kept after its turn");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let mut parents_bridge = EngineSocket::connect_for(&node, &parent_engine_id).await;
    parents_bridge.call("QueueCommand", run("Second task")).await.expect("the hub allows it again");
    hub.wait("the helper's second task", SOON, |seen| (seen.ended(&helper).len() >= 2).then_some(())).await;
    assert_eq!(ran("Second task")["sandbox"], "read-only", "{:?}", runs_logged(&log));

    // Said again, nothing more is switched.
    turn_saying(&hub, &parent, Some(true), "Still only read", 3, false).await;
    assert_eq!(helpers_switched(&node), 1, "{}", node.log_tail());
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A helper whose own role comes to only read while the thread it helps
/// still edits: no turn of the parent's says so, but the hub's leave for
/// its next task does (`HelperGrant::reads_only`). Its chat goes under
/// read-only before the run is let go, so that task runs read-only though
/// the agent asks for `workspace-write`. A leave never clears it again: it
/// shares its folder. The parent still edits throughout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helpers_leave_that_says_it_only_reads_runs_it_read_only() {
    let scratch = Scratch::new("reads-only-helper-leave");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_HOLDS_READ_ONLY", "1")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let parent = hub.create("Edits throughout", STAND_IN).await;
    turn_saying(&hub, &parent, Some(false), "Begin", 1, false).await;

    let mut engine = EngineSocket::connect(&node).await;
    let parent_engine_id = engine.thread_titled("Edits throughout").await.expect("the parent")["id"].as_str().unwrap().to_owned();
    let device = engine.call("LocalDevice", json!({})).await.unwrap()["deviceId"].as_str().unwrap().to_owned();
    let mut bridge = EngineSocket::connect_for(&node, &parent_engine_id).await;
    let helper_engine_id = "7d1e2b4f-3c55-4a6b-8f7e-8b9c0d1e2f30";
    let folder = scratch.dir.join("helper-folder");
    std::fs::create_dir_all(&folder).unwrap();
    let config = json!({ "harness": STAND_IN, "model": null, "reasoning": null, "sandbox": "workspace-write" });
    bridge
        .call(
            "Mutate",
            json!({ "op": "createChat", "chatId": helper_engine_id, "deviceId": device, "cwd": folder, "config": config,
                    "parentChatId": parent_engine_id, "childKind": "subagent" }),
        )
        .await
        .unwrap();
    bridge.call("Mutate", json!({ "op": "renameChat", "chatId": helper_engine_id, "title": "Helps in a role of its own" })).await.unwrap();
    let run = |prompt: &str| {
        json!({ "chatId": helper_engine_id, "command": { "kind": "run", "messageId": uuid_like(helper_engine_id, prompt),
            "request": { "prompt": prompt, "harness": STAND_IN, "model": null, "reasoning": null, "cwd": folder,
                         "sandbox": "workspace-write", "autoApprove": true, "resume": null } } })
    };
    let ran = |task: &str| {
        runs_logged(&log).into_iter().rev().find(|run| run["prompt"].as_str().is_some_and(|p| p.contains(task))).unwrap_or_else(|| panic!("no run of {task:?}"))
    };
    let sandbox_of = |row: serde_json::Value| row["config"]["sandbox"].as_str().map(str::to_owned);
    let by_leave = |node: &NodeProcess| node.log().matches("the hub's leave says the thread only reads now").count();

    // Its role edits: the leave says so, and the task edits.
    hub.grant_reads_only(Some(false));
    bridge.call("QueueCommand", run("First task")).await.unwrap();
    let told = hub.wait("the question whether the helper may start", SOON, |seen| seen.helpers.first().cloned()).await;
    let helper = hub.seen(|seen| seen.granted.get(&told.thread).cloned()).expect("the hub allowed it");
    hub.turns_ended(&helper, 1, SOON).await;
    assert_eq!(ran("First task")["sandbox"], "workspace-write");

    // Its role comes to only read; the parent's does not. The next leave
    // says so: the task runs read-only, and its chat is read-only.
    // Then its role edits again: a leave never clears it.
    for (n, (said, task)) in [(Some(true), "Second task"), (Some(false), "Third task"), (None, "Fourth task")].into_iter().enumerate() {
        let gone = Instant::now() + Duration::from_secs(20);
        while kept_token(&node, &helper).is_some() {
            assert!(Instant::now() < gone, "the helper's token is still kept after its turn");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        hub.grant_reads_only(said);
        let mut parents_bridge = EngineSocket::connect_for(&node, &parent_engine_id).await;
        parents_bridge.call("QueueCommand", run(task)).await.expect("the hub allows it again");
        hub.wait("the helper's next task", SOON, |seen| (seen.ended(&helper).len() >= n + 2).then_some(())).await;
        assert_eq!(ran(task)["sandbox"], "read-only", "{task}: {:?}", runs_logged(&log));
        assert_eq!(sandbox_of(engine.thread_by_id(helper_engine_id).await.unwrap()).as_deref(), Some("read-only"), "{task}: the helper's chat");
    }
    assert_eq!(by_leave(&node), 1, "switched once, by the first leave that said it: {}", node.log_tail());

    // The parent still edits.
    turn_saying(&hub, &parent, Some(false), "Still edit", 2, false).await;
    assert_eq!(ran("Still edit")["sandbox"], "workspace-write");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A reader whose chat the engine still holds under the rule before this
/// one: an older node made every reader's chat read-only and Supervised,
/// though its row says it asks nothing. On its next turn after the node
/// starts again, asking the same as its last, the chat goes under full
/// access inside read-only, so its helpers and a steer that begins a turn
/// go unasked too; and the turn runs unasked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reader_made_under_the_older_rule_is_set_again_on_its_next_turn() {
    let scratch = Scratch::new("reads-only-older");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_HOLDS_READ_ONLY", "1")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    // Made asking before everything: its chat is read-only and Supervised.
    let thread = reader(&hub, "Swept before", AskBefore::Everything).await;
    let read_only = |access: &str| (Some("read-only".to_owned()), Some(access.to_owned()));
    {
        let mut engine = EngineSocket::connect(&node).await;
        let row = engine.thread_titled("Swept before").await.expect("the engine holds the thread");
        assert_eq!(chat_access(&row), read_only("supervised"), "{row}");
    }
    // As an older node left it: the row asks nothing, the chat Supervised.
    node.stop();
    {
        let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
        let changed = db.execute("UPDATE threads SET ask_before = 'nothing' WHERE thread = ?1", [thread.as_str()]).unwrap();
        assert_eq!(changed, 1, "the node's row of the thread");
    }
    node.start_again(&knobs);
    hub.hellos(2, SOON).await;
    let mut engine = EngineSocket::connect(&node).await;
    let row = engine.thread_titled("Swept before").await.expect("the engine holds the thread");
    assert_eq!(chat_access(&row), read_only("supervised"), "nothing set it again before a turn: {row}");

    // A turn asking nothing, as the row: set again, and never asked.
    let (id, mut frame) = hub.turn_frame(&thread, "Sweep again", Some(1500));
    if let HubFrame::StartTurn(order) = &mut frame {
        order.ask_before = Some(AskBefore::Nothing);
    }
    assert!(hub.order(&id, &frame).await.ok);
    hub.turns_ended(&thread, 1, SOON).await;
    assert!(hub.seen(|seen| seen.asks(&thread)).is_empty(), "asking nothing, a reader is never asked");
    let row = engine.thread_titled("Swept before").await.expect("the engine holds the thread");
    assert_eq!(chat_access(&row), read_only("full-access"), "{row}");
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(ran_under(&runs[0]), ("read-only", "full-access", true), "{runs:?}");
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_a_harness_asks_is_answered_or_closed_unanswered() {
    let scratch = Scratch::new("question");
    let hub = Hub::start().await;
    // The stand-in agent asks two questions in every turn.
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_QUESTION", "1")],
    );
    hub.hellos(1, SOON).await;
    // It asks nothing before it acts: a question is asked all the same.
    let thread = hub.create("Has questions", STAND_IN).await;
    hub.start_turn(&thread, "Plan it").await;

    let (ask, asked) = hub.ask(&thread, AskState::Open, SOON).await;
    assert_eq!(asked.kind, AskKind::Input);
    assert_eq!(asked.questions.len(), 2);
    assert!(!asked.questions[0].many && asked.questions[1].many, "{:?}", asked.questions);
    assert_eq!(asked.questions[0].options.len(), 3);
    let chosen = vec![
        AskAnswer { question: asked.questions[0].id.clone(), labels: vec![asked.questions[0].options[1].clone()] },
        AskAnswer {
            question: asked.questions[1].id.clone(),
            labels: vec![asked.questions[1].options[0].clone(), asked.questions[1].options[2].clone()],
        },
    ];
    // The hub names each option by its id. One label that names none, and
    // none of the answers is given.
    let by_id = |last: &str| {
        vec![
            AskAnswer { question: asked.questions[0].id.clone(), labels: vec!["#2".into()] },
            AskAnswer { question: asked.questions[1].id.clone(), labels: vec!["#1".into(), last.to_owned()] },
        ]
    };
    let applied = hub.answer(&thread, &ask, by_id("#9")).await;
    assert!(!applied.ok && applied.error.as_deref().unwrap_or_default().contains("none of the options"), "{applied:?}");
    // The first question takes one option.
    let two = vec![AskAnswer { question: asked.questions[0].id.clone(), labels: vec!["#1".into(), "#2".into()] }];
    let applied = hub.answer(&thread, &ask, two).await;
    assert!(!applied.ok && applied.error.as_deref().unwrap_or_default().contains("takes one option"), "{applied:?}");
    assert!(hub.answer(&thread, &ask, by_id("#3")).await.ok);
    hub.turns_ended(&thread, 1, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let said: String = list.iter().filter_map(|piece| match &piece.entry { Some(EntryBody::Text { text }) => Some(text.as_str()), _ => None }).collect();
    for label in chosen.iter().flat_map(|answer| &answer.labels) {
        assert!(said.contains(label.as_str()), "the harness was not given {label:?}: {said}");
    }
    let (_, answered) = hub.seen(|seen| seen.asks(&thread)).remove(0);
    assert_eq!((answered.state, &answered.answers), (AskState::Answered, &chosen));

    // The next one is closed with no answer: the harness is told so, and
    // the ask is withdrawn.
    hub.start_turn(&thread, "Plan it again").await;
    let (ask, _) = hub
        .wait("the second ask", SOON, |seen| seen.asks(&thread).into_iter().nth(1).filter(|(_, detail)| detail.state == AskState::Open))
        .await;
    assert!(hub.answer(&thread, &ask, Vec::new()).await.ok);
    hub.turns_ended(&thread, 2, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    let (_, closed) = hub.seen(|seen| seen.asks(&thread)).remove(1);
    assert_eq!(closed.state, AskState::Withdrawn);
    assert!(closed.answers.is_empty());
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// B53: a parent's turn holds room at its place while its agent's call to
/// start a helper is held. If the node held that call while the hub queued
/// the helper for room, a full place whose turns each wait on such a helper
/// would never free any. So a queued helper is withdrawn at once and the
/// call fails with the reason, while the turn that asked still runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_helper_is_withdrawn_at_once_so_a_full_place_cannot_deadlock() {
    let scratch = Scratch::new("queued");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "30")],
    );
    hub.hellos(1, SOON).await;
    // A time limit far past what the call may take: only the hub's word
    // that it is queued can end the call this soon.
    hub.behave(None, Some(120_000)).await;
    hub.leave(Leave::Queue);
    let parent = hub.create("The one that asks", STAND_IN).await;
    // The turn that asks is running, so it holds its room the whole time.
    hub.start_turn(&parent, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        (kinds(seen.list(&parent)).last().map(String::as_str) == Some("action:Running")).then_some(())
    })
    .await;
    let mut asker = Asker::of(&node, &scratch, "The one that asks").await;
    let chat = "b0516273-8e9f-4a01-82b3-4e5f60718293";
    let asked_at = std::time::Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(15), asker.start(chat, "Waits for room", "Find the answer"))
        .await
        .expect("the call that asked for a queued helper returns at once: it never waits for room while its turn holds some");
    let took = asked_at.elapsed();
    let why = result.expect_err("a queued helper is not started");
    assert!(why.contains("was not started: its role has no room; it was not queued"), "{why}");
    let asked = hub.seen(|seen| seen.helpers.first().cloned()).expect("the hub was asked");
    assert_eq!(asked.parent, parent);
    // The hub is told the question is withdrawn, so it is taken out of the
    // queue and never starts with nobody to run it.
    let told = hub.wait("word that the question is withdrawn", SOON, |seen| seen.withdrawn.first().cloned()).await;
    assert_eq!((&told.helper, &told.parent), (&asked.thread, &parent));
    // The turn that asked is still running: the call came back while it
    // held its room, not because it ended.
    assert!(hub.seen(|seen| seen.ended(&parent).is_empty()), "the call returned only after {took:?}, once the turn ended");
    assert!(asker.engine.thread_by_id(chat).await.is_none(), "the thread made for the run is still in the engine");
    // Leave that comes now is told that nothing waits for it.
    let late = HubFrame::HelperGranted(HelperGrant {
        id: "late-leave".into(),
        helper: asked.thread.clone(),
        thread: hub.new_thread_id(),
        token: "too-late".into(),
        model: None,
        harness: None,
        quiet_after_ms: None,
        reads_only: None,
    });
    let applied = hub.order("late-leave", &late).await;
    assert!(!applied.ok && applied.error.as_deref().unwrap_or_default().contains("nothing waits"), "{applied:?}");

    // Asked again with room, the same turn starts its helper.
    hub.leave(Leave::Grant);
    let again = "c1627384-9fa0-4b12-93c4-5f6071829304";
    asker.start(again, "Has room now", "Find the answer").await.expect("the hub allowed it");
    let helper = hub.wait("the second question's leave", SOON, |seen| seen.granted.values().next().cloned()).await;
    hub.turns_ended(&helper, 1, SOON).await;
    assert_eq!(message_texts(&hub.seen(|seen| seen.list(&helper).to_vec())), ["Find the answer"]);
    hub.seen(|seen| {
        assert_eq!(seen.withdrawn.len(), 1, "{:?}", seen.withdrawn);
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.interrupt(&parent).await;
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unanswered_helper_is_withdrawn_when_the_turn_that_asked_ends() {
    let scratch = Scratch::new("withdrawn");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "9")],
    );
    hub.hellos(1, SOON).await;
    // The hub says nothing, and has far longer than the turn to say it.
    hub.behave(None, Some(120_000)).await;
    hub.leave(Leave::Silent);
    let parent = hub.create("The one that asks", STAND_IN).await;
    // The turn that asks ends by itself while the hub has not answered.
    hub.start_turn(&parent, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        (kinds(seen.list(&parent)).last().map(String::as_str) == Some("action:Running")).then_some(())
    })
    .await;
    let mut asker = Asker::of(&node, &scratch, "The one that asks").await;
    let first = "d2738495-a0b1-4c23-a4d5-607182930415";
    let start = tokio::spawn(async move {
        let result = asker.start(first, "Unanswered while the turn ends", "Find the answer").await;
        (asker, result)
    });
    let asked = hub.wait("the question", SOON, |seen| seen.helpers.first().cloned()).await;
    let (mut asker, result) = start.await.unwrap();
    let why = result.expect_err("nothing is left to take the helper's answer");
    assert!(why.contains("ended first"), "{why}");
    let told = hub.wait("word that the question is withdrawn", SOON, |seen| seen.withdrawn.first().cloned()).await;
    assert_eq!((&told.helper, &told.parent), (&asked.thread, &parent));
    // The word of the turn's end and the word that the question is
    // withdrawn travel apart: either may arrive first.
    assert_eq!(hub.turns_ended(&parent, 1, SOON).await, [TurnOutcome::Completed]);
    assert!(asker.engine.thread_by_id(first).await.is_none(), "the thread is still in the engine");
    // Leave that comes now is told that nothing waits for it.
    let late = HubFrame::HelperGranted(HelperGrant {
        id: "late-leave".into(),
        helper: asked.thread.clone(),
        thread: hub.new_thread_id(),
        token: "too-late".into(),
        model: None,
        harness: None,
        quiet_after_ms: None,
        reads_only: None,
    });
    let applied = hub.order("late-leave", &late).await;
    assert!(!applied.ok && applied.error.as_deref().unwrap_or_default().contains("nothing waits"), "{applied:?}");

    // The turn that asks is stopped while the hub has not answered.
    hub.start_turn(&parent, "Do the long work again").await;
    hub.wait("the agent's command, running again", SOON, |seen| {
        (seen.ended(&parent).len() == 1 && kinds(seen.list(&parent)).last().map(String::as_str) == Some("action:Running")).then_some(())
    })
    .await;
    let second = "e384a5b6-c1d2-4e34-b5f6-718293a41526";
    let start = tokio::spawn(async move { asker.start(second, "Unanswered while the turn is stopped", "Find the answer").await.map(|_| ()) });
    let asked = hub.wait("the second question", SOON, |seen| seen.helpers.get(1).cloned()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!start.is_finished());
    hub.interrupt(&parent).await;
    let why = start.await.unwrap().expect_err("the turn that asked was stopped");
    assert!(why.contains("ended first"), "{why}");
    let told = hub.wait("word that the second question is withdrawn", SOON, |seen| seen.withdrawn.get(1).cloned()).await;
    assert_eq!((&told.helper, &told.parent), (&asked.thread, &parent));
    hub.seen(|seen| {
        assert_eq!(seen.lists.len(), 1, "no helper ever ran: {:?}", seen.lists.keys().collect::<Vec<_>>());
        assert!(seen.granted.is_empty());
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&parent).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// The last state the node said of `thread`, with whether it holds model
/// work in the background.
fn said_state(seen: &Seen, thread: &pill_proto::ThreadId) -> Option<(LiveState, bool)> {
    seen.states.iter().rev().find(|state| &state.thread == thread).map(|state| (state.state, state.holds_work))
}

/// B119: between turns, a harness's background agent (model work its
/// runtime holds with no turn running, as Claude Code's subagents) calls the
/// thread's tools through the node, and the hub answers. Once the agent has
/// ended, the thread can call nothing until its next turn, and the hub is
/// not asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_background_agent_between_turns_calls_the_threads_tools_until_it_ends() {
    let scratch = Scratch::new("tools-bg-agent");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_BACKGROUND_AGENT", agent_done.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    let thread = hub.create_with("Scouts in the background", STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Scout the repo in the background").await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    // The turn has ended and the runtime holds its agent: warm, holding
    // model work.
    hub.wait("warm, holding model work", SOON, |seen| (said_state(seen, &thread) == Some((LiveState::Warm, true))).then_some(())).await;

    // The agent's call reaches the hub, and the hub's answer is its result.
    let mut harness = ToolClient::start(&node, &thread).await;
    let asked = hub.seen(|seen| seen.calls.len());
    assert_eq!(plain(&harness.call("say_back", "between turns").await), Ok("the hub heard between turns"));
    hub.seen(|seen| {
        assert_eq!(seen.calls.len(), asked + 1, "the hub was asked once");
        let call = seen.calls.last().unwrap();
        assert_eq!((&call.thread, call.tool.as_str(), &call.arguments), (&thread, "say_back", &json!({ "word": "between turns" })));
    });

    // The agent ends: the runtime holds no model work, and the thread can
    // call nothing until its next turn.
    std::fs::write(&agent_done, b"").unwrap();
    hub.wait("warm, holding nothing", SOON, |seen| (said_state(seen, &thread) == Some((LiveState::Warm, false))).then_some(())).await;
    let why = harness.call("say_back", "after the agent").await.expect_err("no turn running, no background agent");
    assert!(why.contains("turn has ended"), "{why}");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked + 1, "the hub was not asked");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// `itm_01MAMQZYN887PR4Y2JNV4FZ1RP`: a peer's answer that begins the next
/// turn in a session already running says the turn began at once, while the
/// model still thinks (the stand-in says nothing for four seconds), so the
/// hub knows of it before it calls anything: once, after the answer, and
/// ended once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peers_answer_that_begins_a_turn_in_a_live_session_says_so_before_the_agent_speaks() {
    let scratch = Scratch::new("live-turn-start");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_BACKGROUND_AGENT", agent_done.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "4000")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Asks a peer", STAND_IN).await;
    let peer = hub.create("The peer", STAND_IN).await;
    hub.start_turn(&thread, "Ask the other thread").await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    hub.wait("warm, its session alive", SOON, |seen| (seen.state(&thread) == Some(LiveState::Warm)).then_some(())).await;

    hub.peers_steer(&thread, &peer, "The answer is 42", Some(false)).await;
    let given = Instant::now();
    let list = hub.wait("the next turn's start", SOON, |seen| (turn_starts(seen.list(&thread)) == 2).then(|| seen.list(&thread).to_vec())).await;
    assert!(given.elapsed() < Duration::from_secs(3), "said once begun, not with its first words: {:?}", given.elapsed());
    let kinds_then = kinds(&list);
    assert_eq!(kinds_then.last().map(String::as_str), Some("started"), "nothing of the turn is said yet: {:?}", outline(&list));
    assert_eq!(message_texts(&list).last().map(String::as_str), Some("The answer is 42"), "after the answer it takes: {:?}", outline(&list));

    assert_eq!(hub.turns_ended(&thread, 2, SOON).await, [TurnOutcome::Completed, TurnOutcome::Completed]);
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(turn_starts(&list), 2, "said once: {:?}", outline(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    hub.end_thread(&peer).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// Step 4 of `itm_01MAMQZYN887PR4Y2JNV4FZ1RP`: the same for an answer given
/// while the turn that asked still runs. The stand-in says its first words,
/// then nothing for four seconds, ends that turn with the answer unread and
/// parks; parked, it takes the answer as its next turn and thinks for four
/// seconds more. That turn's start is said as it begins, never with its
/// first words, and once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peers_answer_a_running_turn_ended_without_begins_the_next_before_the_agent_speaks() {
    let scratch = Scratch::new("live-turn-start-running");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_BACKGROUND_AGENT", agent_done.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "4000")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Asks a peer", STAND_IN).await;
    let peer = hub.create("The peer", STAND_IN).await;
    hub.start_turn(&thread, "Ask the other thread").await;
    hub.wait("the turn's first words", SOON, |seen| kinds(seen.list(&thread)).iter().any(|kind| kind.starts_with("text")).then_some(())).await;
    let answer = hub.peers_steer(&thread, &peer, "The answer is 42", Some(false)).await;
    assert!(hub.answer_to(&answer).await.ok);
    assert!(hub.seen(|seen| seen.ended(&thread).is_empty()), "the premise: given while the turn runs");

    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    let over = Instant::now();
    let list = hub.wait("the next turn's start", SOON, |seen| (turn_starts(seen.list(&thread)) == 2).then(|| seen.list(&thread).to_vec())).await;
    assert!(over.elapsed() < Duration::from_secs(3), "said once begun, not with its first words: {:?}", over.elapsed());
    let kinds_then = kinds(&list);
    assert_eq!(kinds_then.last().map(String::as_str), Some("started"), "nothing of the turn is said yet: {:?}", outline(&list));

    assert_eq!(hub.turns_ended(&thread, 2, SOON).await, [TurnOutcome::Completed, TurnOutcome::Completed]);
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(turn_starts(&list), 2, "said once: {:?}", outline(&list));
    assert_eq!(message_texts(&list), ["Ask the other thread", "The answer is 42"], "{:?}", outline(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    hub.end_thread(&peer).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// `itm_01MAP9S65551AMC1KXRDV42E5J`: the same for a peer's question for the
/// running turn alone, which the engine drops should the run go unread, on
/// an agent that confirms a message only with its turn's first words
/// (Antigravity, by ACP). Sent to the parked agent as its next prompt, it
/// has that turn's start said then, seconds ahead of those words, and once.
/// (That none is said where the run goes instead: `completed_with_a_steer_untaken`.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_only_steer_sent_to_a_parked_agent_begins_the_next_before_it_speaks() {
    let scratch = Scratch::new("live-turn-start-turn-only");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_BACKGROUND_AGENT", agent_done.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "4000"), ("ZERON_MOCK_STEERED_LATE", "1")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Is asked by a peer", STAND_IN).await;
    let peer = hub.create("The peer", STAND_IN).await;
    hub.start_turn(&thread, "Do the work").await;
    hub.wait("the turn's first words", SOON, |seen| kinds(seen.list(&thread)).iter().any(|kind| kind.starts_with("text")).then_some(())).await;
    let question = hub.peers_steer(&thread, &peer, "Which branch is it on?", Some(true)).await;
    assert!(hub.answer_to(&question).await.ok);
    assert!(hub.seen(|seen| seen.ended(&thread).is_empty()), "the premise: given while the turn runs");

    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    let over = Instant::now();
    let list = hub.wait("the next turn's start", SOON, |seen| (turn_starts(seen.list(&thread)) == 2).then(|| seen.list(&thread).to_vec())).await;
    assert!(over.elapsed() < Duration::from_secs(3), "said once sent, not with its first words: {:?}", over.elapsed());
    assert_eq!(kinds(&list).last().map(String::as_str), Some("started"), "nothing of the turn is said yet: {:?}", outline(&list));

    assert_eq!(hub.turns_ended(&thread, 2, SOON).await, [TurnOutcome::Completed, TurnOutcome::Completed]);
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&list);
    assert_eq!(turn_starts(&list), 2, "said once: {:?}", outline(&list));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    hub.end_thread(&peer).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// B119: commands and shells a harness left running between turns (a dev
/// server, a watcher) hold work but ask no model: they never keep the
/// thread's tools open. A call is refused as the turn's end, and the hub is
/// not asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_background_shell_alone_between_turns_calls_nothing() {
    let scratch = Scratch::new("tools-bg-shell");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_BACKGROUND", "1")]);
    hub.hellos(1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    let thread = hub.create_with("Leaves shells running", STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Start the dev server and the watchers").await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    // Warm, its shells still running (the stand-in lists them before its
    // turn ends), and holding no model work.
    hub.wait("warm, holding no model work", SOON, |seen| (said_state(seen, &thread) == Some((LiveState::Warm, false))).then_some(())).await;
    hub.seen(|seen| assert!(!seen.states.iter().any(|state| state.thread == thread && state.holds_work), "a shell is never model work"));
    // The shells are live: the engine lists all three of the thread's.
    let mut engine = EngineSocket::connect(&node).await;
    let chat = engine.thread_titled("Leaves shells running").await.expect("the engine holds the thread")["id"].as_str().unwrap().to_owned();
    let mut sessions = serde_json::Value::Null;
    let mut listed = 0;
    let until = Instant::now() + SOON;
    while listed != 3 {
        assert!(Instant::now() < until, "the three shells are not listed live: {sessions}");
        tokio::time::sleep(Duration::from_millis(100)).await;
        sessions = engine.call("WatchSessions", json!({})).await.unwrap_or_default();
        listed = sessions.as_array().into_iter().flatten().find(|session| session["chatId"] == chat.as_str()).and_then(|session| session["backgroundTasks"].as_array()).map_or(0, Vec::len);
    }

    let mut harness = ToolClient::start(&node, &thread).await;
    let asked = hub.seen(|seen| seen.calls.len());
    let why = harness.call("say_back", "from a shell").await.expect_err("only shells run between turns");
    assert!(why.contains("turn has ended"), "{why}");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked, "the hub was not asked");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// B119: a stop of a turn whose harness keeps its background agent (it
/// stops the turn in place): while the node clears up after it, the
/// agent's calls are refused as the stop's (`CANCELLED_BY_STOP`), though
/// model work is still held, and the hub is not asked. Once the clearing up
/// is done (the node could not tell the agent from the turn's own work, so
/// it ended the thread's processes, the agent with them), a call is refused
/// as the turn's end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_under_way_refuses_a_kept_background_agents_calls() {
    let scratch = Scratch::new("tools-bg-agent-stop");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    // A turn lasts a minute unless it is stopped: the stop lands while it runs.
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_BACKGROUND_AGENT", agent_done.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "60000")],
    );
    hub.hellos(1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    let thread = hub.create_with("Scouts, then is stopped", STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Scout the repo in the background, then wait").await;
    hub.wait("the turn running", SOON, |seen| (seen.state(&thread) == Some(LiveState::Running)).then_some(())).await;

    // In the turn, a call reaches the hub.
    let mut harness = ToolClient::start(&node, &thread).await;
    let asked = hub.seen(|seen| seen.calls.len());
    assert_eq!(plain(&harness.call("say_back", "in the turn").await), Ok("the hub heard in the turn"));
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked + 1);

    // Stopped in place: the turn ends, the agent is kept, and while the
    // node clears up (a few seconds) a call is the stop's, not the hub's.
    hub.interrupt(&thread).await;
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    assert_ne!(ended[0], TurnOutcome::Completed, "a turn that was stopped did not complete");
    let why = harness.call("say_back", "while it stops").await.expect_err("a stop is under way");
    assert!(why.contains(pill_node::tools::CANCELLED_BY_STOP), "{why}");
    hub.wait("warm after the stop, holding model work", SOON, |seen| {
        seen.states.iter().any(|state| state.thread == thread && state.state == LiveState::Warm && state.holds_work).then_some(())
    })
    .await;
    assert!(hub.seen(|seen| seen.ended_after_stop.iter().all(|told| told.thread != thread)), "the call came before the clearing up was done");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked + 1, "the hub was not asked");

    // The clearing up is done: the agent the node could not reach is ended
    // with the thread's processes, and the thread holds nothing.
    let told = hub.wait("what was ended after the stop", SOON, |seen| seen.ended_after_stop.iter().find(|told| told.thread == thread).cloned()).await;
    assert!(told.processes, "{told:?}");
    hub.wait("holding no model work", SOON, |seen| said_state(seen, &thread).is_some_and(|(_, holds)| !holds).then_some(())).await;
    let why = harness.call("say_back", "after the stop").await.expect_err("no turn running, no background agent");
    assert!(why.contains("turn has ended"), "{why}");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked + 1, "the hub was not asked");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// The shell the stand-in lists as an earlier turn's, beside its background
/// agent (`ZERON_MOCK_BACKGROUND_AGENT` with `ZERON_MOCK_BACKGROUND=1`).
const OLDER_SHELL: &str = "mock-older-shell";

/// The stand-in with a background agent that works until a file is at
/// `agent_done`, a shell an earlier turn left running beside it, and turns
/// that last a minute unless they are stopped.
fn agent_beside_older_shell(agent_done: &std::path::Path) -> [(&'static str, &str); 3] {
    [("ZERON_MOCK_BACKGROUND_AGENT", agent_done.to_str().unwrap()), ("ZERON_MOCK_BACKGROUND", "1"), ("ZERON_MOCK_DELAY_MS", "60000")]
}

/// The last state the node said of `thread`: its run state, whether it
/// holds model work, and whether it holds background work of any kind.
fn said_background(seen: &Seen, thread: &pill_proto::ThreadId) -> Option<(LiveState, bool, bool)> {
    seen.states.iter().rev().find(|state| &state.thread == thread).map(|state| (state.state, state.holds_work, state.holds_background))
}

/// The ids of the background shells the engine lists live for `chat`.
async fn shells_listed(engine: &mut EngineSocket, chat: &str) -> Vec<String> {
    let sessions = engine.call("WatchSessions", json!({})).await.unwrap_or_default();
    sessions
        .as_array()
        .into_iter()
        .flatten()
        .find(|session| session["chatId"] == chat)
        .and_then(|session| session["backgroundTasks"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|task| task["id"].as_str().map(str::to_owned))
        .collect()
}

/// Wait until the engine lists `id` live among `chat`'s background shells.
async fn shell_listed(engine: &mut EngineSocket, chat: &str, id: &str) {
    let until = Instant::now() + SOON;
    loop {
        let listed = shells_listed(engine, chat).await;
        if listed.iter().any(|listed| listed == id) {
            return;
        }
        assert!(Instant::now() < until, "{id} is not listed live: {listed:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The engine's id for the thread titled `title`.
async fn chat_titled(engine: &mut EngineSocket, title: &str) -> String {
    engine.thread_titled(title).await.expect("the engine holds the thread")["id"].as_str().unwrap().to_owned()
}

/// B119 N4: a stop of a turn whose harness keeps its background agent while
/// a shell an earlier turn left running is listed too. That listed shell is
/// not the turn's, and the agent is listed nowhere, so the node cannot tell
/// the agent from the turn's own work: it refuses the agent's calls as the
/// stop's, then ends the thread's processes, the agent with them, and says
/// so. The agent never regains the thread's tools.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_ends_a_kept_background_agent_though_an_earlier_turns_shell_is_listed() {
    let scratch = Scratch::new("tools-bg-agent-older-shell-stop");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &agent_beside_older_shell(&agent_done));
    hub.hellos(1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    let title = "Scouts beside an older shell, then is stopped";
    let thread = hub.create_with(title, STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Scout the repo in the background, then wait").await;
    hub.wait("the turn running", SOON, |seen| (seen.state(&thread) == Some(LiveState::Running)).then_some(())).await;
    let mut engine = EngineSocket::connect(&node).await;
    let chat = chat_titled(&mut engine, title).await;
    shell_listed(&mut engine, &chat, OLDER_SHELL).await;

    // In the turn, a call reaches the hub.
    let mut harness = ToolClient::start(&node, &thread).await;
    let asked = hub.seen(|seen| seen.calls.len());
    assert_eq!(plain(&harness.call("say_back", "in the turn").await), Ok("the hub heard in the turn"));
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked + 1);

    // Stopped in place: the agent and the older shell are kept, and while
    // the node clears up a call is the stop's, not the hub's.
    let states_before = hub.seen(|seen| seen.states.len());
    hub.interrupt(&thread).await;
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    assert_ne!(ended[0], TurnOutcome::Completed, "a turn that was stopped did not complete");
    let why = harness.call("say_back", "while it stops").await.expect_err("a stop is under way");
    assert!(why.contains(pill_node::tools::CANCELLED_BY_STOP), "{why}");
    hub.wait("warm after the stop, holding model work and background work", SOON, |seen| {
        seen.states[states_before..].iter().any(|state| state.thread == thread && state.state == LiveState::Warm && state.holds_work && state.holds_background).then_some(())
    })
    .await;
    assert!(hub.seen(|seen| seen.ended_after_stop.iter().all(|told| told.thread != thread)), "the call came before the clearing up was done");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked + 1, "the hub was not asked");

    // The clearing up does not stop at the older shell: the agent it could
    // not reach is ended with the thread's processes, and the thread holds
    // nothing.
    let told = hub.wait("what was ended after the stop", SOON, |seen| seen.ended_after_stop.iter().find(|told| told.thread == thread).cloned()).await;
    assert!(told.processes, "{told:?}");
    hub.wait("holding no work of any kind", SOON, |seen| said_background(seen, &thread).is_some_and(|(_, model, background)| !model && !background).then_some(())).await;
    let why = harness.call("say_back", "after the stop").await.expect_err("no turn running, no background agent");
    assert!(why.contains("turn has ended"), "{why}");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked + 1, "the hub was not asked");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// B119 N4: a stop of a turn while only a shell an earlier turn left
/// running is listed, and no agent works. Nothing of the turn's is left:
/// the clearing up is done at once, a message held meanwhile goes well
/// before the node would insist, nothing is ended, and the older shell runs
/// on with the harness warm.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_leaves_an_earlier_turns_listed_shell_alone() {
    let scratch = Scratch::new("tools-older-shell-stop");
    let agent_done = scratch.dir.join("background-agent-done");
    // The agent is done before it begins: the shell is all there is.
    std::fs::write(&agent_done, b"").unwrap();
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &agent_beside_older_shell(&agent_done));
    hub.hellos(1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    let title = "Has an older shell, then is stopped";
    let thread = hub.create_with(title, STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Wait a while").await;
    hub.wait("the turn running", SOON, |seen| (seen.state(&thread) == Some(LiveState::Running)).then_some(())).await;
    let mut engine = EngineSocket::connect(&node).await;
    let chat = chat_titled(&mut engine, title).await;
    shell_listed(&mut engine, &chat, OLDER_SHELL).await;
    let mut harness = ToolClient::start(&node, &thread).await;
    let asked = hub.seen(|seen| seen.calls.len());

    hub.interrupt(&thread).await;
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    // As the clearing up starts its clock: once the stopped turn has ended.
    let after_turn = Instant::now();
    assert_ne!(ended[0], TurnOutcome::Completed, "a turn that was stopped did not complete");
    let why = harness.call("say_back", "after the stop").await.expect_err("no turn running, no background agent");
    assert!(why.contains("turn has ended") && !why.contains(pill_node::tools::CANCELLED_BY_STOP), "{why}");
    // Warm, holding the shell and no model work.
    hub.wait("warm, holding the older shell alone", SOON, |seen| (said_background(seen, &thread) == Some((LiveState::Warm, false, true))).then_some(())).await;

    // The clearing up is done at once: a message held while it went on
    // begins its turn well before the node would have insisted.
    let states_before = hub.seen(|seen| seen.states.len());
    hub.start_turn(&thread, "And the next thing").await;
    hub.wait("the next turn running", SOON, |seen| {
        seen.states[states_before..].iter().any(|state| state.thread == thread && state.state == LiveState::Running).then_some(())
    })
    .await;
    assert!(after_turn.elapsed() < pill_node::stop::ASKED, "the clearing up held the next message for {:?}", after_turn.elapsed());

    // Nothing was ended, the hub was told nothing, and the older shell runs on.
    tokio::time::sleep((pill_node::stop::ASKED + Duration::from_secs(2)).saturating_sub(after_turn.elapsed())).await;
    assert!(hub.seen(|seen| seen.ended_after_stop.iter().all(|told| told.thread != thread)), "nothing of the turn's was left to end");
    assert!(shells_listed(&mut engine, &chat).await.iter().any(|id| id == OLDER_SHELL), "the older shell runs on");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked, "the hub was not asked");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// B119 N4: a stop of a turn whose kept background agent ends by itself
/// before the node would insist, while a shell an earlier turn left running
/// is listed. The agent's calls are the stop's while it works; once it has
/// ended the clearing up is done with nothing ended, and the older shell
/// runs on with the harness warm.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kept_background_agent_that_ends_during_a_stop_leaves_an_earlier_turns_shell_running() {
    let scratch = Scratch::new("tools-bg-agent-older-shell-drains");
    let agent_done = scratch.dir.join("background-agent-done");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &agent_beside_older_shell(&agent_done));
    hub.hellos(1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    let title = "Scouts beside an older shell, then is stopped and drains";
    let thread = hub.create_with(title, STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Scout the repo in the background, then wait").await;
    hub.wait("the turn running", SOON, |seen| (seen.state(&thread) == Some(LiveState::Running)).then_some(())).await;
    let mut engine = EngineSocket::connect(&node).await;
    let chat = chat_titled(&mut engine, title).await;
    shell_listed(&mut engine, &chat, OLDER_SHELL).await;
    let mut harness = ToolClient::start(&node, &thread).await;
    let asked = hub.seen(|seen| seen.calls.len());

    hub.interrupt(&thread).await;
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    // As the clearing up starts its clock: once the stopped turn has ended.
    let after_turn = Instant::now();
    assert_ne!(ended[0], TurnOutcome::Completed, "a turn that was stopped did not complete");
    let why = harness.call("say_back", "while it stops").await.expect_err("a stop is under way");
    assert!(why.contains(pill_node::tools::CANCELLED_BY_STOP), "{why}");

    // The agent ends by itself, well before the node would insist.
    std::fs::write(&agent_done, b"").unwrap();
    assert!(after_turn.elapsed() < pill_node::stop::ASKED / 2, "the agent was to end well before the node insisted: {:?}", after_turn.elapsed());
    hub.wait("warm, holding the older shell alone", SOON, |seen| (said_background(seen, &thread) == Some((LiveState::Warm, false, true))).then_some(())).await;
    let why = harness.call("say_back", "after the agent").await.expect_err("no turn running, no background agent");
    assert!(why.contains("turn has ended"), "{why}");

    // Nothing was ended, the hub was told nothing, and the older shell runs on.
    tokio::time::sleep((pill_node::stop::ASKED + Duration::from_secs(2)).saturating_sub(after_turn.elapsed())).await;
    assert!(hub.seen(|seen| seen.ended_after_stop.iter().all(|told| told.thread != thread)), "the agent ended by itself: nothing was left to end");
    assert_eq!(hub.seen(|seen| said_background(seen, &thread)), Some((LiveState::Warm, false, true)));
    assert!(shells_listed(&mut engine, &chat).await.iter().any(|id| id == OLDER_SHELL), "the older shell runs on");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked, "the hub was not asked");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

/// HC-1E: a harness that speaks the tool protocol over HTTP reaches the
/// node's tool server on the relays' own port with the thread's key as a
/// bearer token, with no `pill-node tools` process of its own: it is listed
/// exactly what a relay is, and its calls go to the hub the same way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hubs_tools_are_listed_and_called_over_http_with_no_relay_process() {
    let scratch = Scratch::new("tools-http");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    let offered = vec![pill_proto::wire::ToolSpec { reads: true, ..tool("say_back", "Gives a word back.") }, tool("refuse_it", "Is always refused.")];
    let thread = hub.create_with("Calls the hub's tools over HTTP", STAND_IN, AskBefore::Nothing, offered).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the turn, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let deadline = Instant::now() + SOON;
    let (at, key) = loop {
        match tool_server_of(&node, &thread) {
            Some(found) => break found,
            None if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
            None => panic!("the node made no tool server for {thread}"),
        }
    };
    let url = format!("http://{at}/mcp");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let rpc = |session: Option<&str>, body: serde_json::Value| {
        let mut request = client.post(&url).bearer_auth(&key).header("accept", "application/json").header("content-type", "application/json").body(body.to_string());
        if let Some(session) = session {
            request = request.header("mcp-session-id", session);
        }
        request
    };

    // A key no thread has is refused, and opens nothing.
    let refused = client.post(&url).bearer_auth("tk_not_a_threads").body(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {} }).to_string()).send().await.unwrap();
    assert_eq!(refused.status(), 401);

    let hello = rpc(None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "an-http-harness", "version": "0" } } })).send().await.unwrap();
    assert_eq!(hello.status(), 200);
    let session = hello.headers().get("mcp-session-id").expect("a session").to_str().unwrap().to_owned();
    let hello: serde_json::Value = serde_json::from_str(&hello.text().await.unwrap()).unwrap();
    assert_eq!((hello["result"]["serverInfo"]["name"].as_str(), hello["result"]["protocolVersion"].as_str()), (Some("pill"), Some("2025-06-18")), "{hello}");
    assert_eq!(rpc(Some(&session), json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).send().await.unwrap().status(), 202);

    // Listed exactly what a relay is listed, byte for byte.
    let listed: serde_json::Value = serde_json::from_str(&rpc(Some(&session), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).send().await.unwrap().text().await.unwrap()).unwrap();
    let mut relay = ToolClient::start(&node, &thread).await;
    let relayed = relay.request("tools/list", json!({})).await.unwrap();
    assert_eq!(listed["result"], relayed, "the same list over HTTP as over a relay");
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert_eq!(names, ["say_back", "refuse_it"]);

    // A call goes to the hub as the thread's, and its answer comes back.
    let called: serde_json::Value = serde_json::from_str(
        &rpc(Some(&session), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "say_back", "arguments": { "word": "hello" } } })).send().await.unwrap().text().await.unwrap(),
    )
    .unwrap();
    assert_eq!(called["result"]["content"][0]["text"], "the hub heard hello", "{called}");
    assert_eq!(called["result"]["isError"], false);
    let call = hub.seen(|seen| seen.calls.iter().rev().find(|call| call.tool == "say_back").cloned()).expect("the call, at the hub");
    assert_eq!((&call.thread, &call.arguments), (&thread, &json!({ "word": "hello" })));
    // A tool the thread was not given never reaches the hub.
    let asked = hub.seen(|seen| seen.calls.len());
    let missing: serde_json::Value = serde_json::from_str(
        &rpc(Some(&session), json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "not_one_of_its_tools", "arguments": {} } })).send().await.unwrap().text().await.unwrap(),
    )
    .unwrap();
    assert_eq!(missing["result"]["isError"], true, "{missing}");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked);

    // Ended by the harness: the session is gone.
    assert_eq!(client.delete(&url).bearer_auth(&key).header("mcp-session-id", &session).send().await.unwrap().status(), 200);
    assert_eq!(rpc(Some(&session), json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" })).send().await.unwrap().status(), 404);

    drop(relay);
    hub.end_thread(&thread).await;
    node.stop();
}

/// HC-1E Review 1 P1: a harness that ends its HTTP session (`DELETE`)
/// gives up its calls as a relay's harness exiting does: the node stops
/// waiting on them, and a hub that takes cancels is told at once, long
/// before the call's own wait runs out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ending_an_http_tool_session_gives_up_its_calls_and_tells_the_hub() {
    let scratch = Scratch::new("tools-http-end");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    // The hub's welcome says it takes cancels: the node is let reconnect.
    hub.takes_cancels(true);
    let hellos = hub.seen(|seen| seen.hellos.len());
    hub.cut();
    hub.hellos(hellos + 1, SOON).await;
    hub.tool_gives("say_back", Outcome::Silent);
    let thread = hub.create_with("Ends its HTTP session mid-call", STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the turn, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let deadline = Instant::now() + SOON;
    let (at, key) = loop {
        match tool_server_of(&node, &thread) {
            Some(found) => break found,
            None if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
            None => panic!("the node made no tool server for {thread}"),
        }
    };
    let url = format!("http://{at}/mcp");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let hello = client
        .post(&url)
        .bearer_auth(&key)
        .header("accept", "application/json")
        .body(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }).to_string())
        .send()
        .await
        .unwrap();
    let session = hello.headers().get("mcp-session-id").expect("a session").to_str().unwrap().to_owned();

    // A call the hub never answers, its answer awaited as an event stream.
    let sent = hub.seen(|seen| seen.calls.len());
    let waiting = client
        .post(&url)
        .bearer_auth(&key)
        .header("mcp-session-id", &session)
        .header("accept", "application/json, text/event-stream")
        .body(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "say_back", "arguments": { "word": "ended with its session" } } }).to_string())
        .send()
        .await
        .unwrap();
    let at_hub = hub.wait("the call, at the hub", SOON, |seen| seen.calls[sent..].iter().find(|call| call.arguments["word"] == "ended with its session").cloned()).await;

    // The harness ends its session: the call is given up, and the hub told.
    let began = Instant::now();
    assert_eq!(client.delete(&url).bearer_auth(&key).header("mcp-session-id", &session).send().await.unwrap().status(), 200);
    let told = hub.wait("the hub, told of the session's call", SOON, |seen| seen.cancelled_calls.iter().find(|cancel| cancel.call == at_hub.call).cloned()).await;
    assert_eq!(told.thread, thread);
    assert!(began.elapsed() < Duration::from_secs(10), "told {:?} after the end, not at its 30 s wait", began.elapsed());
    // Its response ends too, saying the session ended.
    let said = tokio::time::timeout(SOON, waiting.text()).await.expect("the response ends").unwrap();
    assert!(said.contains("the tool session ended"), "{said}");

    hub.end_thread(&thread).await;
    node.stop();
}

/// HC-2A: a harness on HTTP keeps one session for its whole process, as
/// Claude Code does across its warm turns: its stream of notices tells it
/// when the thread's list changes, and the new list is what it is listed.
/// When the thread's processes are ended (its end, here), its sessions end
/// with them though the harness never sent a `DELETE` (a harness killed
/// never does): its stream ends, its call under way is given up, and the
/// hub is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http_tool_session_hears_list_changes_and_ends_with_its_threads_processes() {
    let scratch = Scratch::new("tools-http-lifecycle");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    hub.takes_cancels(true);
    let hellos = hub.seen(|seen| seen.hellos.len());
    hub.cut();
    hub.hellos(hellos + 1, SOON).await;
    hub.tool_gives("say_back", Outcome::Silent);
    let thread = hub.create_with("Keeps its HTTP session for its process", STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the turn, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let deadline = Instant::now() + SOON;
    let (at, key) = loop {
        match tool_server_of(&node, &thread) {
            Some(found) => break found,
            None if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
            None => panic!("the node made no tool server for {thread}"),
        }
    };
    let url = format!("http://{at}/mcp");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let rpc = |session: Option<&str>, body: serde_json::Value| {
        let mut request = client.post(&url).bearer_auth(&key).header("accept", "application/json, text/event-stream").header("content-type", "application/json").body(body.to_string());
        if let Some(session) = session {
            request = request.header("mcp-session-id", session);
        }
        request
    };
    let hello = rpc(None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "0" } } })).send().await.unwrap();
    let session = hello.headers().get("mcp-session-id").expect("a session").to_str().unwrap().to_owned();
    assert_eq!(rpc(Some(&session), json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).send().await.unwrap().status(), 202);
    // Its stream of notices, held open as Claude Code holds it.
    let mut notices = client.get(&url).bearer_auth(&key).header("mcp-session-id", &session).header("accept", "text/event-stream").send().await.unwrap();
    assert_eq!(notices.status(), 200);
    let names = |said: String| -> Vec<String> {
        let message: serde_json::Value = said.lines().find_map(|line| line.strip_prefix("data: ")).map(|data| serde_json::from_str(data).unwrap()).unwrap_or_else(|| serde_json::from_str(&said).unwrap());
        message["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str().map(str::to_owned)).collect()
    };
    let listed = rpc(Some(&session), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).send().await.unwrap().text().await.unwrap();
    assert_eq!(names(listed), ["say_back"]);

    // The list changes: told over the stream, and listed the new one.
    hub.tools(&thread, vec![tool("say_back", "Gives a word back."), tool("added_later", "Was not there before.")]).await;
    let mut heard = String::new();
    let until = Instant::now() + SOON;
    while !heard.contains("notifications/tools/list_changed") {
        let left = until.saturating_duration_since(Instant::now());
        let chunk = tokio::time::timeout(left, notices.chunk()).await.expect("told of the change in time").unwrap().expect("the stream stays open");
        heard.push_str(&String::from_utf8_lossy(&chunk));
    }
    let listed = rpc(Some(&session), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).send().await.unwrap().text().await.unwrap();
    assert_eq!(names(listed), ["say_back", "added_later"]);

    // A call the hub never answers, under way as the thread ends.
    let sent = hub.seen(|seen| seen.calls.len());
    let waiting = rpc(Some(&session), json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "say_back", "arguments": { "word": "under way at the end" } } })).send().await.unwrap();
    let at_hub = hub.wait("the call, at the hub", SOON, |seen| seen.calls[sent..].iter().find(|call| call.arguments["word"] == "under way at the end").cloned()).await;

    // Its processes end with the thread: the session goes with them.
    hub.end_thread(&thread).await;
    let told = hub.wait("the hub, told of the call", SOON, |seen| seen.cancelled_calls.iter().find(|cancel| cancel.call == at_hub.call).cloned()).await;
    assert_eq!(told.thread, thread);
    tokio::time::timeout(SOON, waiting.text()).await.expect("the call's response ends").unwrap();
    let until = Instant::now() + SOON;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, notices.chunk()).await.expect("the stream of notices ends with the session") {
            Ok(Some(_)) => continue,
            Ok(None) | Err(_) => break,
        }
    }
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hubs_tools_are_listed_and_called_through_the_nodes_tool_server() {
    let scratch = Scratch::new("tools");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")],
    );
    hub.hellos(1, SOON).await;
    hub.tools_wait(2500).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    hub.tool_gives("refuse_it", Outcome::Error("this thread's role may not do that".into()));
    hub.tool_gives("never_answered", Outcome::Silent);
    let offered = vec![
        pill_proto::wire::ToolSpec { label: Some("Gave a word back".into()), reads: true, ..tool("say_back", "Gives a word back.") },
        tool("refuse_it", "Is always refused."),
        tool("never_answered", "Is never answered."),
        // The node's own tool's name, offered by the hub: never listed or
        // passed on (the stand-in's runtime does not wake its agent).
        tool("wait_on_background", "Is the node's name."),
    ];
    let thread = hub.create_with("Calls the hub's tools", STAND_IN, AskBefore::Nothing, offered).await;
    let other = hub.create_with("Has no tools", STAND_IN, AskBefore::Nothing, Vec::new()).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.start_turn(&other, "Start the long work too").await;
    hub.wait("both turns, running", SOON, |seen| {
        [&thread, &other].iter().all(|thread| kinds(seen.list(thread)).last().map(String::as_str) == Some("action:Running")).then_some(())
    })
    .await;

    // A harness starts the node's tool server and is shown exactly the
    // thread's tools, each with what it is for and the shape of its input.
    let mut harness = ToolClient::start(&node, &thread).await;
    // The hub's `wait_on_background` is not among them: that name is the
    // node's own tool, and this thread's agent is not offered it.
    assert_eq!(harness.list().await, ["say_back", "refuse_it", "never_answered"]);
    let listed = harness.request("tools/list", json!({})).await.unwrap();
    assert_eq!(listed["tools"][0]["description"], "Gives a word back.");
    assert_eq!(listed["tools"][0]["inputSchema"]["required"], json!(["word"]));
    // A tool that only reads is said to, the way tool servers say it. The
    // hub's words for a person are for the thread's list, not the harness.
    assert_eq!(listed["tools"][0]["annotations"], json!({ "readOnlyHint": true }));
    assert!(listed["tools"][1].get("annotations").is_none() && listed["tools"][0].get("label").is_none(), "{listed}");
    let mut bare = ToolClient::start(&node, &other).await;
    assert!(bare.list().await.is_empty(), "a thread is shown its own tools and no other's");

    // A call goes to the hub with the thread, the tool and its arguments,
    // and the hub's answer is the tool's result.
    assert_eq!(plain(&harness.call("say_back", "hello").await), Ok("the hub heard hello"));
    let call = hub.seen(|seen| seen.calls[0].clone());
    assert_eq!((&call.thread, call.tool.as_str(), &call.arguments), (&thread, "say_back", &json!({ "word": "hello" })));
    // An error with its reason.
    assert_eq!(plain(&harness.call("refuse_it", "x").await), Err("this thread's role may not do that"));
    // No answer in time: the harness is told the hub did not answer.
    let began = Instant::now();
    let why = harness.call("never_answered", "x").await.expect_err("nobody answered");
    assert!(why.contains("the hub did not answer"), "{why}");
    assert!(began.elapsed() >= Duration::from_millis(2400) && began.elapsed() < Duration::from_secs(15), "{:?}", began.elapsed());
    // An answer that comes too late is told that nothing waits for it.
    let unanswered = hub.seen(|seen| seen.calls.iter().find(|call| call.tool == "never_answered").cloned()).unwrap();
    let late = HubFrame::ToolResult(pill_proto::wire::ToolResult { id: "late-result".into(), call: unanswered.call, thread: thread.clone(), content: "late".into(), error: None, images: Vec::new() });
    let applied = hub.order("late-result", &late).await;
    assert!(!applied.ok && applied.error.as_deref().unwrap_or_default().contains("nothing waits"), "{applied:?}");
    // A tool the thread was not given never reaches the hub.
    let asked = hub.seen(|seen| seen.calls.len());
    let why = harness.call("not_one_of_its_tools", "x").await.expect_err("no such tool");
    assert!(why.contains("no tool named not_one_of_its_tools"), "{why}");
    let why = bare.call("say_back", "x").await.expect_err("another thread's tool");
    assert!(why.contains("no tool named say_back"), "{why}");
    // `wait_on_background` is the node's alone, and only for an agent its
    // runtime wakes as background work ends: this thread's is not, so the
    // call is refused, though the hub offered a tool of that name.
    let why = harness.call("wait_on_background", "x").await.expect_err("not offered to a stand-in's thread");
    assert!(why.contains("no tool named wait_on_background"), "{why}");
    let why = bare.call("wait_on_background", "x").await.expect_err("nor to a thread with no tools");
    assert!(why.contains("no tool named wait_on_background"), "{why}");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked);
    // What the protocol asks of a server besides: an answer to a ping, and
    // an error for a method it does not have.
    assert_eq!(harness.request("ping", json!({})).await.unwrap(), json!({}));
    assert!(harness.request("resources/list", json!({})).await.unwrap_err().contains("-32601"));

    // The connection drops in the middle of a call: the hub has the call
    // and has not answered. The call is sent again after the reconnect,
    // under the same id, and the hub does it once.
    hub.tools_wait(30_000).await;
    hub.tool_gives("say_back", Outcome::Silent);
    let done = hub.calls_done();
    let sent = hub.seen(|seen| seen.calls.len());
    let waiting = harness.begin("say_back", "again").await;
    hub.wait("the call, at the hub", SOON, |seen| (seen.calls.len() > sent).then_some(())).await;
    hub.cut();
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    assert_eq!(plain(&harness.outcome(waiting, SOON).await), Ok("the hub heard again"));
    hub.seen(|seen| {
        let again: Vec<&pill_proto::wire::ToolCallFrame> = seen.calls[sent..].iter().collect();
        assert!(again.len() >= 2, "sent before the drop and again after it: {again:?}");
        assert!(again.iter().all(|call| call.call == again[0].call && call.tool == "say_back"), "one call, however often it was sent: {again:?}");
        assert!(seen.hellos.len() >= 2, "the node came back");
    });
    assert_eq!(hub.calls_done(), done + 1, "a call that is sent twice is done once");

    // The harness cancels a call (its turn interrupted): nothing answers
    // it, and it is not sent to the hub again after a reconnect.
    hub.tool_gives("say_back", Outcome::Silent);
    let sent = hub.seen(|seen| seen.calls.len());
    let cancelled = harness.begin("say_back", "cancelled").await;
    hub.wait("the call to cancel, at the hub", SOON, |seen| (seen.calls.len() > sent).then_some(())).await;
    harness.cancel(cancelled).await;
    // A ping answered after the cancel: the node has read the cancel.
    assert_eq!(harness.request("ping", json!({})).await.unwrap(), json!({}));
    let hellos = hub.seen(|seen| seen.hellos.len());
    hub.cut();
    hub.hellos(hellos + 1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    // The answer to a call sent again comes within this, as above.
    assert!(harness.answer(cancelled, Duration::from_secs(3)).await.is_err(), "a cancelled call is not answered");
    hub.seen(|seen| {
        let again: Vec<&pill_proto::wire::ToolCallFrame> = seen.calls[sent..].iter().filter(|call| call.arguments["word"] == "cancelled").collect();
        assert_eq!(again.len(), 1, "sent once, never again once cancelled: {again:?}");
    });
    assert_eq!(plain(&harness.call("say_back", "after").await), Ok("the hub heard after"), "the harness's other calls go on");
    // This hub's welcome never said `cancel_tool_call`: it was not told.
    hub.seen(|seen| assert!(seen.cancelled_calls.is_empty(), "a hub from before is never sent a cancel: {:?}", seen.cancelled_calls));

    // B48 follow-up (P2-1): a hub that takes cancels is told of a call
    // given up on, by its id and thread: cancelled by the harness, or its
    // relay gone. An answered call is never said.
    hub.takes_cancels(true);
    let hellos = hub.seen(|seen| seen.hellos.len());
    hub.cut();
    hub.hellos(hellos + 1, SOON).await;
    hub.tool_gives("say_back", Outcome::Silent);
    let sent = hub.seen(|seen| seen.calls.len());
    let cancelled = harness.begin("say_back", "cancelled at the hub").await;
    let at_hub = hub.wait("the call to cancel, at the hub", SOON, |seen| seen.calls[sent..].iter().find(|call| call.arguments["word"] == "cancelled at the hub").cloned()).await;
    harness.cancel(cancelled).await;
    let told = hub.wait("the hub, told of the cancel", SOON, |seen| seen.cancelled_calls.first().cloned()).await;
    assert_eq!((told.call.as_str(), &told.thread), (at_hub.call.as_str(), &thread));
    let mut gone = ToolClient::start(&node, &thread).await;
    let sent = hub.seen(|seen| seen.calls.len());
    let _ = gone.begin("say_back", "its relay gone").await;
    let at_hub = hub.wait("the relay's call, at the hub", SOON, |seen| seen.calls[sent..].iter().find(|call| call.arguments["word"] == "its relay gone").cloned()).await;
    drop(gone);
    let told = hub.wait("the hub, told of the relay's call", SOON, |seen| seen.cancelled_calls.get(1).cloned()).await;
    assert_eq!((told.call.as_str(), &told.thread), (at_hub.call.as_str(), &thread));
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    assert_eq!(plain(&harness.call("say_back", "answered").await), Ok("the hub heard answered"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    hub.seen(|seen| assert_eq!(seen.cancelled_calls.len(), 2, "an answered call is never said: {:?}", seen.cancelled_calls));

    // The list changes: the harness is told, and sees the new one. The
    // tools the hub took away are still listed to the session, as retired
    // stubs: a harness that resumes it (Claude Code) never reads one name
    // gone as the whole server disconnected.
    hub.tools(&thread, vec![tool("say_back", "Gives a word back."), tool("added_later", "Was not there before.")]).await;
    harness.noticed("notifications/tools/list_changed", SOON).await;
    assert_eq!(harness.list().await, ["say_back", "added_later", "never_answered", "refuse_it"]);
    let listed = harness.request("tools/list", json!({})).await.unwrap();
    assert_eq!(listed["tools"][1]["description"], "Was not there before.");
    for stub in &listed["tools"].as_array().unwrap()[2..] {
        assert_eq!(stub["description"], pill_node::tools::RETIRED_DESCRIPTION, "{stub}");
        assert_eq!(stub["inputSchema"], json!({ "type": "object" }), "{stub}");
    }
    hub.tool_gives("added_later", Outcome::Content("new: {word}".into()));
    assert_eq!(plain(&harness.call("added_later", "w").await), Ok("new: w"));
    // A call of a retired tool is answered by the node, at once, with an
    // error that says so; the hub is never asked (`never_answered` would
    // have kept it waiting).
    let asked = hub.seen(|seen| seen.calls.len());
    for name in ["refuse_it", "never_answered"] {
        let began = Instant::now();
        let why = harness.call(name, "x").await.expect_err("it was taken away");
        assert!(began.elapsed() < Duration::from_secs(2), "{name}: {:?}", began.elapsed());
        let said: serde_json::Value = serde_json::from_str(&why).unwrap_or_else(|_| panic!("{name}: not JSON: {why}"));
        assert_eq!((said["error"].as_str(), said["tool"].as_str()), (Some("tool_retired"), Some(name)), "{said}");
        assert!(said["message"].as_str().unwrap().contains("every other tool it lists still works"), "{said}");
    }
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked, "the hub was not asked");
    assert!(bare.notices.is_empty(), "another thread's list did not change");

    // A thread whose turn has ended can call nothing, and the hub is not
    // asked. A retired tool still says it is retired: it does nothing.
    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 1, SOON).await;
    let asked = hub.seen(|seen| seen.calls.len());
    let why = harness.call("say_back", "after the turn").await.expect_err("its turn has ended");
    assert!(why.contains("turn has ended"), "{why}");
    let why = harness.call("refuse_it", "after the turn").await.expect_err("still retired");
    assert!(why.contains("\"tool_retired\""), "{why}");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked, "the hub was not asked");

    // Offered again, a tool is the hub's again: listed as the hub words it,
    // once, and its calls go to the hub (with no turn running, refused
    // before the hub, as the hub's tools are).
    hub.tools(&thread, vec![tool("say_back", "Gives a word back."), tool("added_later", "Was not there before."), tool("refuse_it", "Is offered again.")]).await;
    let listed = harness.request("tools/list", json!({})).await.unwrap();
    let names: Vec<&str> = listed["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["say_back", "added_later", "refuse_it", "never_answered"]);
    assert_eq!(listed["tools"][2]["description"], "Is offered again.");
    assert_eq!(listed["tools"][3]["description"], pill_node::tools::RETIRED_DESCRIPTION);
    let why = harness.call("refuse_it", "x").await.expect_err("no turn running");
    assert!(why.contains("turn has ended"), "the hub's tool again, not the stub: {why}");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked, "the hub was not asked");

    // The thread's next turn starts its harness's session afresh (the
    // stand-in keeps no session to resume): the node lets the retired
    // names go, through the run's own preparing, and lists the hub's list
    // alone. Its calls of the tool offered again reach the hub.
    let ran = hub.seen(|seen| kinds(seen.list(&thread)).iter().filter(|kind| *kind == "action:Running").count());
    hub.start_turn(&thread, "Start the long work again").await;
    hub.wait("the next turn, running", SOON, |seen| {
        (kinds(seen.list(&thread)).iter().filter(|kind| *kind == "action:Running").count() > ran).then_some(())
    })
    .await;
    assert_eq!(harness.list().await, ["say_back", "added_later", "refuse_it"], "a fresh session is listed no stub");
    let why = harness.call("never_answered", "x").await.expect_err("never offered to this session");
    assert!(why.contains("no tool named never_answered"), "{why}");
    assert_eq!(plain(&harness.call("refuse_it", "x").await), Err("this thread's role may not do that"), "the hub's answer");
    assert_eq!(hub.seen(|seen| seen.calls.len()), asked + 1, "the re-offered tool went to the hub");
    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 2, SOON).await;

    // A key that is no thread's is shown nothing.
    let (at, _) = tool_server_of(&node, &thread).unwrap();
    assert!(ToolClient::start_with(&at, "not-a-key").await.is_err());

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    hub.end_thread(&other).await;
    node.stop();
    assert_nothing_marked(&node.mark());
}

fn uuid_like(a: &str, b: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (a, b).hash(&mut hasher);
    let n = hasher.finish();
    format!("{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", n as u32, (n >> 32) as u16, (n >> 48) as u16 & 0xfff, n as u16 & 0xfff, n & 0xffff_ffff_ffff)
}

/// The node says in its hello what its machine can do with an Isolated VM:
/// here, with no guest image installed, that it cannot, and why. A turn that
/// is to run isolated is refused, never run on the machine instead, and the
/// member's VM settings are kept in the node's folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hello_says_whether_an_isolated_vm_can_run_and_an_isolated_turn_never_runs_bare() {
    let scratch = Scratch::new("microvm");
    let hub = Hub::start().await;
    let node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let hello = hub.seen(|seen| seen.hellos[0].clone());
    assert!(hello.features.iter().any(|f| f == "microvm"));
    let report = hello.microvm.expect("the hello says what the machine can do");
    assert!(!report.available, "{report:?}");
    assert!(!report.reason.unwrap_or_default().is_empty());
    assert!(report.active.is_empty());

    let thread = hub.create("Isolated work", STAND_IN).await;
    let (id, mut frame) = hub.turn_frame(&thread, "Run something", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.isolated = Some(pill_proto::vm::Isolation { key: thread.to_string(), compartment: None, label: "Isolated work".into(), network: None });
    }
    let applied = hub.order(&id, &frame).await;
    assert!(!applied.ok);
    assert!(applied.error.unwrap_or_default().contains("Isolated VM"));

    let off = pill_proto::vm::VmSettings { enabled: false, idle_sleep_ms: 15 * 60_000, memory_mb: 4096, ..Default::default() };
    let applied = hub.order("settings-vm", &HubFrame::Settings(Settings { id: "settings-vm".into(), vm: Some(off), ..Settings::default() })).await;
    assert!(applied.ok, "{:?}", applied.error);
    let kept: pill_proto::vm::VmSettings = serde_json::from_slice(&std::fs::read(node.data.join("vm/config.json")).unwrap()).unwrap();
    assert_eq!(kept, off);
    let said = hub.wait("the VM's settings reported", SOON, |seen| seen.vm_reports.iter().rev().find(|r| r.settings == off).cloned()).await;
    assert!(!said.settings.enabled);
}

/// itm_01M9WJFWDFS60Y1ZD7Q7PFK1KP: settings changed and changed back
/// (`A → B → A`), the second `A` under the very id of the first (a hub that
/// names settings by what they hold), are taken each time through the
/// node's line: never passed over as a frame done once. The VM's settings
/// kept in the node's folder and reported to the hub follow `A`, `B`, `A`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settings_changed_back_under_the_same_id_are_taken_again() {
    let scratch = Scratch::new("settings-aba");
    let hub = Hub::start().await;
    let node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let vm = |memory_mb: u32| pill_proto::vm::VmSettings { memory_mb, ..Default::default() };
    let cua = |pip_enabled: bool| pill_proto::cua::ComputerUseSettings { pip_enabled, ..Default::default() };
    let a = Settings { id: "settings:a".into(), vm: Some(vm(4096)), computer_use: Some(cua(true)), ..Settings::default() };
    let b = Settings { id: "settings:b".into(), vm: Some(vm(3072)), computer_use: Some(cua(false)), ..Settings::default() };
    let kept = || -> pill_proto::vm::VmSettings { serde_json::from_slice(&std::fs::read(node.data.join("vm/config.json")).unwrap()).unwrap() };
    for (n, settings) in [&a, &b, &a].into_iter().enumerate() {
        // The same id again: the answer before it is forgotten, so this
        // one's is waited for.
        hub.seen_mut(|seen| seen.applied.remove(&settings.id));
        let applied = hub.order(&settings.id, &HubFrame::Settings(settings.clone())).await;
        assert!(applied.ok, "settings {n}: {:?}", applied.error);
        let want = settings.vm.unwrap();
        assert_eq!(kept(), want, "settings {n}: the VM's settings kept");
        let said = hub.wait(&format!("settings {n}: the VM's settings reported"), SOON, |seen| seen.vm_reports.last().filter(|r| r.settings == want).cloned()).await;
        assert_eq!(said.settings.memory_mb, want.memory_mb);
    }
    assert_eq!(kept().memory_mb, 4096, "back on A");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
}

/// Memory's standing instruction, which the hub puts first among every
/// turn's rules (`StartTurn::turn_rules`; a message's tags stay in its own
/// context): the harness is given it before the member's words, every turn;
/// the transcript keeps the words alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_recall_instruction_reaches_the_harness_and_never_the_transcript() {
    let scratch = Scratch::new("recall-context");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Message a friend", STAND_IN).await;
    const RECALL: &str = "[Recall] Always check Memory with `recall_ask` before anything outward-facing.";
    for (n, words) in ["Text Alex about Friday", "And remind Sam"].into_iter().enumerate() {
        let (id, mut frame) = hub.turn_frame(&thread, words, None);
        if let HubFrame::StartTurn(order) = &mut frame {
            order.turn_rules = vec![RECALL.to_owned()];
            if n == 1 {
                order.message.context = Some("[Tagged in this message]\n- @Opus".to_owned());
            }
        }
        let applied = hub.order(&id, &frame).await;
        assert!(applied.ok, "the turn was not started: {:?}", applied.error);
        hub.turns_ended(&thread, n + 1, SOON).await;
    }
    let runs = runs_logged(&log);
    assert_eq!(runs.len(), 2, "{runs:?}");
    let first = runs[0]["prompt"].as_str().unwrap();
    assert!(first.contains(&format!("- {RECALL}")) && first.ends_with("Text Alex about Friday"), "{first}");
    let second = runs[1]["prompt"].as_str().unwrap();
    assert!(second.contains(&format!("- {RECALL}")) && second.contains("[Tagged in this message]") && second.ends_with("And remind Sam"), "{second}");
    assert!(second.find(RECALL) < second.find("[Tagged in this message]"), "the rules come before the message: {second}");
    let pieces = hub.seen(|seen| seen.list(&thread).to_vec());
    let said = message_texts(&pieces);
    assert_eq!(said, ["Text Alex about Friday", "And remind Sam"], "the transcript keeps the words alone");
    assert!(!said.iter().any(|t| t.contains("[Recall]")), "{said:?}");
    node.stop();
}

/// A message that tags roles, models or projects: the node keeps its tags on the
/// message's entry, so the transcript draws it with them, and what the hub
/// says of them goes to the engine, never into the transcript.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_messages_tags_are_on_its_entry_and_the_directive_is_not() {
    let scratch = Scratch::new("mentions");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Compare drafts", STAND_IN).await;
    let tag = pill_proto::TurnMention::Model { model: "Opus".into(), harness: Some("claude".into()), effort: None, label: None };
    let (id, mut frame) = hub.turn_frame(&thread, "Have @Opus write one", None);
    if let HubFrame::StartTurn(order) = &mut frame {
        order.message.mentions = vec![tag.clone()];
        order.message.context = Some("[Tagged in this message]\nThis message tags models.".into());
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "the turn was not started: {:?}", applied.error);
    hub.turns_ended(&thread, 1, SOON).await;
    let pieces = hub.seen(|seen| seen.list(&thread).to_vec());
    match &pieces[0].entry {
        Some(EntryBody::Message { text, mentions, .. }) => {
            assert_eq!(text, "Have @Opus write one", "the transcript keeps the words alone");
            assert_eq!(mentions, &vec![tag]);
        }
        other => panic!("the first piece is not the message: {other:?}"),
    }
    assert!(!message_texts(&pieces).iter().any(|t| t.contains("Tagged in this message")), "{:?}", message_texts(&pieces));
}

/// A message the transcript shows already (`TurnMessage::silent`: its turn
/// failed before its harness answered, and the hub runs it again under an id
/// of its own) is given to the engine whole, its opening and the hub's note
/// with it, and its turn runs and ends as any other: only no second copy of
/// it is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_the_transcript_shows_already_runs_whole_and_is_not_shown_again() {
    let scratch = Scratch::new("shown-already");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Said once", STAND_IN).await;
    hub.start_turn(&thread, "Count the links").await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    let (id, mut frame) = hub.turn_frame(&thread, "Count the links", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.message.silent = true;
        turn.message.context = Some("[From Maya (member)]".into());
        turn.message.attachment_notes = Some("[Attachment att_1 path: /tmp/plan.pdf]".into());
        turn.turn_rules = vec!["Answer in one line.".into()];
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert_eq!(hub.turns_ended(&thread, 2, SOON).await, [TurnOutcome::Completed; 2]);
    let pieces = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_whole(&pieces);
    assert_eq!(message_texts(&pieces), ["Count the links"], "shown once: {:?}", kinds(&pieces));
    assert_eq!(turn_starts(&pieces), 2, "{:?}", kinds(&pieces));
    let given = prompt_log(&log);
    assert_eq!(given.len(), 2, "{given:?}");
    let prompt = given[1]["prompt"].as_str().unwrap_or_default();
    for part in ["Count the links", "[From Maya (member)]", "/tmp/plan.pdf", "Answer in one line."] {
        assert!(prompt.contains(part), "the engine was not given {part:?}: {prompt}");
    }
    node.stop();
}

/// A turn on a harness the engine has not got (an ACP agent whose adapter
/// was never added, or a name the engine does not know) is refused with
/// why, before anything runs, so the hub ends it failed rather than leaving
/// the thread running with nothing to end it. Asked again, it is refused
/// again; the node goes on running turns on the harnesses it has.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_on_a_harness_the_engine_has_not_got_is_refused_and_never_begins() {
    let scratch = Scratch::new("no-such-harness");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    for (harness, said) in [("acp.kimi", "not on this node"), ("no-such-harness", "knows no harness")] {
        // Made or not in the engine, the node keeps the thread.
        let (thread, _) = hub.try_create(&format!("On {harness}"), harness, AskBefore::Nothing).await;
        for attempt in 0..2 {
            let (id, frame) = hub.turn_frame(&thread, "Say something", None);
            let applied = hub.order(&id, &frame).await;
            assert!(!applied.ok, "{harness}, attempt {attempt}: the turn was taken");
            let why = applied.error.unwrap_or_default();
            assert!(why.contains(harness) && why.contains(said), "{harness}: {why}");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        hub.seen(|seen| assert_eq!(turn_starts(seen.list(&thread)), 0, "{harness}: a turn began: {:?}", kinds(seen.list(&thread))));
    }
    let thread = hub.create("Still runs", STAND_IN).await;
    hub.start_turn(&thread, "Say something").await;
    hub.turns_ended(&thread, 1, SOON).await;
    node.stop();
}

/// The engine's reason on each turn of `thread` that ended failed.
fn failed_turns(hub: &Hub, thread: &pill_proto::ThreadId) -> Vec<String> {
    hub.seen(|seen| {
        seen.list(thread)
            .iter()
            .filter_map(|piece| match &piece.turn {
                Some(TurnMark::Ended { outcome: TurnOutcome::Failed, error, .. }) => Some(error.clone().unwrap_or_default()),
                _ => None,
            })
            .collect()
    })
}

/// Words the engine takes as a run and then refuses before anything starts:
/// they call Codex's own skill, which no other harness can be sent.
fn refused_words() -> String {
    let skill = zeron_proto::invocation::Invocation::Skill {
        name: "review".into(),
        path: "harness-skill:codex/review".into(),
        command: Some(zeron_proto::invocation::SkillCommand { name: "review".into(), harness: zeron_proto::HarnessId::Codex }),
    };
    format!("Please {}", skill.link())
}

/// A run the engine takes up and then refuses (it rejects the command
/// before any session starts) while the order still waits: the refusal is
/// the order's, with the engine's reason, and no turn begins. Asked for
/// again, the message is run again, and refused again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_the_engine_refuses_while_the_order_waits_is_refused_with_the_engines_reason() {
    let scratch = Scratch::new("refused-run");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Refused", STAND_IN).await;
    let words = refused_words();
    let (first, frame) = hub.turn_frame(&thread, &words, None);
    let applied = hub.order(&first, &frame).await;
    assert!(!applied.ok, "the turn was taken");
    let why = applied.error.unwrap_or_default();
    assert!(why.contains("did not start the turn (rejected)") && why.contains("native to Codex"), "{why}");
    // Asked again for the same message: run again, and refused again.
    let (again, mut frame) = hub.turn_frame(&thread, &words, None);
    if let HubFrame::StartTurn(order) = &mut frame {
        order.message.id = format!("message-{first}");
    }
    let applied = hub.order(&again, &frame).await;
    assert!(!applied.ok, "asked again, the turn was taken");
    assert!(applied.error.unwrap_or_default().contains("native to Codex"));
    tokio::time::sleep(Duration::from_secs(1)).await;
    hub.seen(|seen| assert_eq!(turn_starts(seen.list(&thread)), 0, "a turn began: {:?}", kinds(seen.list(&thread))));
    // The node runs turns as before.
    hub.start_turn(&thread, "Say something").await;
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    assert_eq!(ended, [TurnOutcome::Completed]);
    node.stop();
}

/// The same refusal after the start of the turn stopped waiting (here it
/// waits for nothing, as a frame put back at start does): the turn was taken
/// as begun, so the node watches the run on and ends the turn failed, with
/// the engine's reason, never leaving the thread running. Asked for again,
/// the message is run again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_the_engine_refuses_after_the_order_stopped_waiting_ends_its_turn_failed() {
    let scratch = Scratch::new("refused-late");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5"), ("PILL_RUN_TAKEN_MS", "0")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Refused late", STAND_IN).await;
    let words = refused_words();
    let first = hub.start_turn(&thread, &words).await;
    let outcomes = hub.turns_ended(&thread, 1, SOON).await;
    assert_eq!(outcomes, [TurnOutcome::Failed]);
    let reasons = failed_turns(&hub, &thread);
    assert!(reasons.len() == 1 && reasons[0].contains("did not start the turn (rejected)") && reasons[0].contains("native to Codex"), "{reasons:?}");
    assert!(node.log().contains("the engine refused a run after its turn was taken as begun"), "{}", node.log_tail());
    // Asked again: run again, refused again, ended again.
    hub.start_turn_again(&thread, &first, &words).await;
    let outcomes = hub.turns_ended(&thread, 2, SOON).await;
    assert_eq!(outcomes, [TurnOutcome::Failed, TurnOutcome::Failed]);
    // A run the engine takes is not watched into a failure.
    hub.start_turn(&thread, "Say something").await;
    let outcomes = hub.turns_ended(&thread, 3, SOON).await;
    assert_eq!(outcomes, [TurnOutcome::Failed, TurnOutcome::Failed, TurnOutcome::Completed]);
    node.stop();
}

/// B67 follow-up P2-2: a message only for the running turn (the hub's own,
/// another thread's question for it) the engine has not decided on when the
/// node stops waiting (here it waits for nothing, as a frame put back at
/// start does) is never counted given: its frame waits for the engine's
/// word. Taken, it is answered done. Refused (an update of the harness
/// pending refuses every steer into the running turn), the hub's durable
/// own is handed back and what was only for the turn dropped, never
/// answered done before the engine said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_the_engine_has_not_decided_on_is_answered_with_its_word() {
    let scratch = Scratch::new("steer-pending-verdict");
    let update = scratch.dir.join("update");
    let hub = Hub::start().await;
    // The turn goes on a minute after its one-second command, with no
    // action in progress: what the hub sends goes straight to the engine.
    let knobs = [
        ("ZERON_MOCK_LONG_TOOL", "1"),
        ("ZERON_MOCK_TOOL_SECS", "1"),
        ("ZERON_MOCK_STEER_WAITS", "1"),
        ("ZERON_MOCK_AFTER_TOOL_MS", "60000"),
        ("PILL_RUN_TAKEN_MS", "0"),
        ("PILL_TEST_UPDATE_FILE", update.to_str().unwrap()),
    ];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Pending verdicts", STAND_IN).await;
    let asker = hub.create("The one that asks", STAND_IN).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, returned, its turn going on", SOON, |seen| {
        (sleep_block(seen.list(&thread), 1).is_some() && !command_runs(seen, &thread, 1) && seen.state(&thread) == Some(LiveState::Running)).then_some(())
    })
    .await;

    // Taken by the running turn: answered done, once the engine said so.
    let answer = hub.hubs_steer(&thread, "What happened: the member answered your ask", Some(false)).await;
    let applied = hub.answer_to(&answer).await;
    assert!(applied.ok, "taken by the running turn: {applied:?}\n{}", node.log_tail());
    let question = hub.peers_steer(&thread, &asker, "Which file did you change?", Some(true)).await;
    assert!(hub.answer_to(&question).await.ok, "taken by the running turn");
    assert!(
        node.log().contains("its word is watched for") || node.log().contains("the engine's word on it is awaited"),
        "never counted given before the engine's word:\n{}",
        node.log_tail()
    );

    // An update pending: the engine refuses every steer into the turn.
    std::fs::write(&update, "mock").unwrap();
    logged(&node, "the update, pending", "test knob: an update of the stand-in harness is pending").await;
    assert_eq!(hub.seen(|seen| seen.state(&thread)), Some(LiveState::Running), "the turn still runs");
    let refused = hub.hubs_steer(&thread, "What happened: another answer", Some(false)).await;
    let reminder = hub.hubs_steer(&thread, "Register what you are doing", Some(true)).await;
    let back = hub.answer_to(&refused).await;
    assert!(!back.ok, "refused by the engine: handed back to the hub, never answered done: {back:?}\n{}", node.log_tail());
    assert!(hub.answer_to(&reminder).await.ok, "only for the turn: dropped");
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert!(!message_texts(list).iter().any(|text| text.contains("another answer") || text.contains("Register what")), "never given: {:?}", outline(list));
        assert!(seen.held(&thread).is_empty(), "never held for a next turn");
    });
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    std::fs::remove_file(&update).unwrap();
    node.stop();
}

/// A harness the engine has (it knows it, and it resolves) whose program is
/// not on the machine: the engine takes the run, and its session fails to
/// start. The engine ends that turn failed itself, with why: the thread is
/// never left running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_whose_harness_program_is_missing_ends_failed_with_why() {
    let scratch = Scratch::new("missing-program");
    let missing = scratch.dir.join("no-devin-here");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("DEVIN_EXECUTABLE", missing.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("On devin", "devin").await;
    hub.start_turn(&thread, "Say something").await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Failed]);
    let reasons = failed_turns(&hub, &thread);
    assert!(reasons.len() == 1 && reasons[0].contains("no-devin-here"), "{reasons:?}");
    node.stop();
}

fn system_job(id: &str, effort: Option<&str>) -> pill_proto::wire::AskHarness {
    pill_proto::wire::AskHarness {
        id: id.into(),
        harness: STAND_IN.into(),
        model: None,
        effort: effort.map(str::to_owned),
        system: "Name the thread in a few words.".into(),
        prompt: "<message>\nfix the login redirect\n</message>".into(),
        auth: pill_proto::wire::TurnAuth::Account { grant: None },
        api_models: Vec::new(),
        token: None,
        read_only_thread: None,
        lane: None,
        keep_session: false,
        session_id: None,
        session_thread: None,
    }
}

/// A consult's turn that keeps its session warm (Detachable Ops Phase 2).
fn warm_consult(id: &str, prompt: &str, session: Option<&str>, thread: &str) -> pill_proto::wire::AskHarness {
    pill_proto::wire::AskHarness {
        system: "Answer the agent.".into(),
        prompt: prompt.into(),
        lane: Some(pill_proto::wire::AskLane::Consult),
        keep_session: true,
        session_id: session.map(str::to_owned),
        session_thread: Some(pill_proto::ThreadId::parse(thread).unwrap()),
        ..system_job(id, None)
    }
}

/// Detachable Ops Phase 2: a consult's turn that keeps its session is
/// answered naming it, its folder kept; a later turn of it goes on in it
/// (on the stand-in, which resumes nothing in a home of its own, given the
/// earlier turns before its question, never as a fresh question); another
/// thread's turn never reaches it; a turn paused is answered paused, its
/// session kept for the next; once the hub closes it, its folder goes and
/// a turn of it is answered `warm_session_expired`, never run afresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_consult_goes_on_in_its_session_until_it_is_closed() {
    let scratch = Scratch::new("warm-consult");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let (mine, theirs) = ("thr_01JD0000000000000000000041", "thr_01JD0000000000000000000042");
    let answer_of = |id: &'static str| move |seen: &Seen| seen.harness_answers.iter().find(|a| a.id == id).cloned();

    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:1", "Question:\nWhich lock first?", None, mine))));
    let first = hub.wait("the first turn's answer", SOON, answer_of("ask:consult:1")).await;
    assert!(first.error.is_none(), "{first:?}");
    let session = first.session_id.clone().expect("its session is named");
    assert!(session.starts_with("ws-"), "{session}");
    assert!(ephemeral.join(&session).is_dir(), "its folder is kept");
    let said = first.text.clone().unwrap_or_default();

    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:2", "Question:\nAnd the second?", Some(&session), mine))));
    let second = hub.wait("the second turn's answer", SOON, answer_of("ask:consult:2")).await;
    assert!(second.error.is_none(), "{second:?}");
    assert_eq!(second.session_id.as_deref(), Some(session.as_str()), "the same session");
    let runs = prompt_log(&log);
    assert_eq!(runs.len(), 2, "{runs:?}");
    let prompt = runs[1]["prompt"].as_str().unwrap_or_default();
    assert!(prompt.contains("<earlier_turns>") && prompt.contains("Which lock first?") && prompt.contains(said.trim()) && prompt.ends_with("Question:\nAnd the second?"), "{prompt}");

    // Another thread's turn never reaches it.
    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:3", "Question:\nPeek?", Some(&session), theirs))));
    let peek = hub.wait("another thread's turn", SOON, answer_of("ask:consult:3")).await;
    assert_eq!(peek.error.as_deref(), Some(pill_proto::wire::WARM_SESSION_GONE), "{peek:?}");
    assert_eq!(prompt_log(&log).len(), 2, "nothing ran for it");

    // Closed: its folder goes, and a turn of it is never run afresh.
    assert!(hub.send(&HubFrame::CloseAskSession(pill_proto::wire::CloseAskSession { session_id: session.clone() })));
    let by = Instant::now() + SOON;
    while ephemeral.join(&session).exists() && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!ephemeral.join(&session).exists(), "its folder is put away");
    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:4", "Question:\nStill there?", Some(&session), mine))));
    let gone = hub.wait("a turn of a closed session", SOON, answer_of("ask:consult:4")).await;
    assert_eq!((gone.error.as_deref(), gone.text.as_deref()), (Some(pill_proto::wire::WARM_SESSION_GONE), None), "{gone:?}");
    assert_eq!(prompt_log(&log).len(), 2, "never run afresh");
}

/// Detachable Ops Phase 2: a warm consult's turn paused is stopped where it
/// stands and answered paused, its session kept, and the next turn of it
/// goes on in it; a turn cancelled ends its session with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_consults_turn_paused_keeps_its_session_and_one_cancelled_ends_it() {
    let scratch = Scratch::new("warm-consult-pause");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "1500"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let mine = "thr_01JD0000000000000000000041";
    let answer_of = |id: &'static str| move |seen: &Seen| seen.harness_answers.iter().find(|a| a.id == id).cloned();

    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:p1", "Question:\nA long one?", None, mine))));
    let by = Instant::now() + SOON;
    while prompt_log(&log).is_empty() && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(hub.send(&HubFrame::CancelAsk(pill_proto::wire::CancelAsk { id: "ask:consult:p1".into(), keep_session: true })));
    let paused = hub.wait("the paused turn's answer", SOON, answer_of("ask:consult:p1")).await;
    assert_eq!(paused.error.as_deref(), Some(pill_proto::wire::ASK_PAUSED), "{paused:?}");
    assert!(paused.partial_text.is_some(), "what it said so far, if anything: {paused:?}");
    let session = paused.session_id.clone().expect("its session is kept");
    assert!(ephemeral.join(&session).is_dir());

    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:p2", "Question:\nGo on?", Some(&session), mine))));
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Cancelled, not paused: its session goes with it.
    assert!(hub.send(&HubFrame::CancelAsk(pill_proto::wire::CancelAsk { id: "ask:consult:p2".into(), keep_session: false })));
    let by = Instant::now() + SOON;
    while ephemeral.join(&session).exists() && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!ephemeral.join(&session).exists(), "a cancelled turn's session is put away");
    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:p3", "Question:\nStill?", Some(&session), mine))));
    let gone = hub.wait("a turn of the ended session", SOON, answer_of("ask:consult:p3")).await;
    assert_eq!(gone.error.as_deref(), Some(pill_proto::wire::WARM_SESSION_GONE), "{gone:?}");
}

/// Detachable Ops Phase 2 (P2-2): a later turn of a warm session paused
/// while it still waits its turn (every consult permit held) is answered
/// paused, naming its session, which is kept as it was: the next turn of it
/// goes on in it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_turn_paused_while_it_waits_its_turn_keeps_its_session() {
    let scratch = Scratch::new("warm-consult-queued-pause");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "700"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let mine = "thr_01JD0000000000000000000041";
    let answer_of = |id: String| move |seen: &Seen| seen.harness_answers.iter().find(|a| a.id == id).cloned();

    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:q1", "Question:\nFirst?", None, mine))));
    let first = hub.wait("the first turn", SOON, answer_of("ask:consult:q1".into())).await;
    let session = first.session_id.clone().expect("its session is named");
    // Every consult permit held by others' consults.
    for n in 0..pill_node::ask::CONSULT_AT_ONCE {
        let filler = pill_proto::wire::AskHarness { lane: Some(pill_proto::wire::AskLane::Consult), ..system_job(&format!("ask:consult:fill{n}"), None) };
        assert!(hub.send(&HubFrame::AskHarness(filler)));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:q2", "Question:\nQueued?", Some(&session), mine))));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(hub.send(&HubFrame::CancelAsk(pill_proto::wire::CancelAsk { id: "ask:consult:q2".into(), keep_session: true })));
    let paused = hub.wait("the queued turn, paused", SOON, answer_of("ask:consult:q2".into())).await;
    assert_eq!((paused.error.as_deref(), paused.session_id.as_deref(), paused.partial_text.as_deref()), (Some(pill_proto::wire::ASK_PAUSED), Some(session.as_str()), Some("")), "{paused:?}");
    assert!(ephemeral.join(&session).is_dir(), "its session is kept as it was");
    assert!(!prompt_log(&log).iter().any(|run| run["prompt"].as_str().is_some_and(|p| p.contains("Queued?"))), "it never ran");
    // The fillers end; the next turn goes on in the same session.
    for n in 0..pill_node::ask::CONSULT_AT_ONCE {
        hub.wait("a filler's answer", SOON, answer_of(format!("ask:consult:fill{n}"))).await;
    }
    assert!(hub.send(&HubFrame::AskHarness(warm_consult("ask:consult:q3", "Question:\nNow?", Some(&session), mine))));
    let next = hub.wait("the next turn", SOON, answer_of("ask:consult:q3".into())).await;
    assert!(next.error.is_none(), "{next:?}");
    assert_eq!(next.session_id.as_deref(), Some(session.as_str()));
}

/// Claude Code 2.1.353 as a warm consult's bare turns meet it: each launch
/// noted in `log` (the session it resumes, and whether it was told to skip
/// its transcript); a new session's turn answers in session `sess-gone`
/// (or, for a prompt holding `EMPTY-TRANSCRIPT`, `sess-empty`, its
/// transcript left holding no conversation); a resume finds no
/// conversation, says so and exits 1, as the CLI does once the transcript
/// is gone. The engine's update checker runs it too, whenever it likes
/// (`--version`, then `doctor` for its release channel, `update`): none of
/// those is a launch, and `doctor` names no channel, so no release is
/// looked up.
#[cfg(unix)]
fn transcript_losing_claude(dir: &std::path::Path, log: &std::path::Path) -> std::path::PathBuf {
    let exe = dir.join("claude");
    let script = format!(
        r#"#!/bin/sh
case "$1" in
  --version) echo '2.1.353 (Claude Code)'; exit 0 ;;
  doctor|update) exit 0 ;;
esac
resumed=
for arg in "$@"; do case "$arg" in --resume=*) resumed="${{arg#--resume=}}" ;; esac; done
printf 'resume=%s skip=%s\n' "${{resumed:-none}}" "${{CLAUDE_CODE_SKIP_PROMPT_HISTORY:-unset}}" >> '{log}'
read -r first || exit 1
while :; do
  case "$first" in
    *'"request_id":"zeron_initialize"'*)
      printf '%s\n' '{{"type":"control_response","response":{{"subtype":"success","request_id":"zeron_initialize","response":{{}}}}}}'
      read -r first || exit 1
      ;;
    *) break ;;
  esac
done
if [ -n "$resumed" ]; then
  echo "No conversation found with session ID: $resumed" >&2
  printf '%s\n' "{{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"num_turns\":0,\"session_id\":\"$resumed\",\"errors\":[\"No conversation found with session ID: $resumed\"]}}"
  exit 1
fi
case "$first" in
  *EMPTY-TRANSCRIPT*)
    sid=sess-empty
    mkdir -p "$CLAUDE_CONFIG_DIR/projects/p"
    printf '%s\n' '{{"type":"queue-operation","operation":"enqueue"}}' > "$CLAUDE_CONFIG_DIR/projects/p/$sid.jsonl"
    ;;
  *) sid=sess-gone ;;
esac
printf '%s\n' "{{\"type\":\"system\",\"subtype\":\"init\",\"model\":\"claude-fable-5\",\"tools\":[],\"cwd\":\"/tmp\",\"session_id\":\"$sid\"}}"
printf '%s\n' '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"The first answer."}}}}}}'
printf '%s\n' "{{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"The first answer.\",\"usage\":{{\"input_tokens\":1,\"output_tokens\":1}},\"session_id\":\"$sid\"}}"
exit 0
"#,
        log = log.display()
    );
    write_executable(&exe, script);
    exe
}

/// Itm 01MA16NM P2: a warm consult's later turn on Claude Code whose
/// harness session is gone (its transcript gone, the CLI's "No
/// conversation found"; or left holding no conversation, the driver's
/// "holds no conversation to resume") is answered `warm_session_expired`
/// ([`pill_proto::wire::WARM_SESSION_GONE`]), never a plain failure, and
/// the session is ended at once rather than kept for a turn that would
/// fail the same way: its folder goes, and the next turn of it is answered
/// gone without the CLI being started. Its first turn (P1) was never told
/// to skip its transcript.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_claude_follow_up_whose_session_is_gone_ends_its_warm_session() {
    let scratch = Scratch::new("warm-consult-gone");
    let log = scratch.dir.join("claude-launches.log");
    let claude = transcript_losing_claude(&scratch.dir, &log);
    let hub = Hub::start().await;
    let node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("CLAUDE_CODE_EXECUTABLE", claude.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/claude-code.json")).unwrap();
    let mut table: HarnessSettings = serde_json::from_str(&text).unwrap();
    table.models.insert("default".into(), "a-model".into());
    let settings = Settings { id: "warm-gone".into(), address: Some("http://127.0.0.1:9".into()), harnesses: vec![table], ..Settings::default() };
    let applied = hub.order("warm-gone", &HubFrame::Settings(settings)).await;
    assert!(applied.ok, "{:?}", applied.error);
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let mine = "thr_01JD0000000000000000000041";
    let answer_of = |id: String| move |seen: &Seen| seen.harness_answers.iter().find(|a| a.id == id).cloned();
    let consult = |id: &str, prompt: &str, session: Option<&str>| pill_proto::wire::AskHarness {
        harness: "claude-code".into(),
        auth: pill_proto::wire::TurnAuth::Api,
        token: Some("tk-warm-gone".into()),
        ..warm_consult(id, prompt, session, mine)
    };
    let launches = || std::fs::read_to_string(&log).unwrap_or_default().lines().map(str::to_owned).collect::<Vec<_>>();

    for (variant, first_prompt) in [("gone", "Question:\nWhich lock first?"), ("empty", "Question:\nEMPTY-TRANSCRIPT: which lock?")] {
        let before = launches().len();
        assert!(hub.send(&HubFrame::AskHarness(consult(&format!("ask:gone:{variant}:1"), first_prompt, None))));
        let first = hub.wait("the first turn", SOON, answer_of(format!("ask:gone:{variant}:1"))).await;
        assert!(first.error.is_none(), "{variant}: {first:?}\n{}", node.log_tail());
        let session = first.session_id.clone().expect("its session is named");
        assert!(ephemeral.join(&session).is_dir(), "{variant}: its folder is kept");
        let ran = launches();
        assert_eq!(ran[before..], [String::from("resume=none skip=unset")], "{variant}: a new session, never told to skip its transcript");

        assert!(hub.send(&HubFrame::AskHarness(consult(&format!("ask:gone:{variant}:2"), "Question:\nAnd then?", Some(&session)))));
        let second = hub.wait("the follow-up whose session is gone", SOON, answer_of(format!("ask:gone:{variant}:2"))).await;
        assert_eq!((second.error.as_deref(), second.text.as_deref()), (Some(pill_proto::wire::WARM_SESSION_GONE), None), "{variant}: {second:?}");
        let resumed = launches().len() - before;
        match variant {
            // The CLI asked, and said there is no conversation.
            "gone" => assert_eq!(launches()[before + 1..], [String::from("resume=sess-gone skip=unset")], "{variant}"),
            // The driver saw the transcript holds none: the CLI never asked.
            _ => assert_eq!(resumed, 1, "{variant}: {:?}", launches()),
        }
        let by = Instant::now() + SOON;
        while ephemeral.join(&session).exists() && Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!ephemeral.join(&session).exists(), "{variant}: the session is ended at once");

        let ran = launches().len();
        assert!(hub.send(&HubFrame::AskHarness(consult(&format!("ask:gone:{variant}:3"), "Question:\nStill there?", Some(&session)))));
        let third = hub.wait("a turn of the ended session", SOON, answer_of(format!("ask:gone:{variant}:3"))).await;
        assert_eq!(third.error.as_deref(), Some(pill_proto::wire::WARM_SESSION_GONE), "{variant}: {third:?}");
        assert_eq!(launches().len(), ran, "{variant}: never run afresh");
    }
}

fn prompt_log(path: &std::path::Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

fn left_in(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map(|entries| entries.count()).unwrap_or(0)
}

/// A system job runs bare: its instructions as the harness's system prompt,
/// its input alone as the user's message, no tool server; its folder is put
/// away after. An effort the harness has no level of is said, not dropped.
/// What an earlier run of the node left is swept at start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_job_runs_bare_and_says_an_effort_it_cannot_run() {
    let scratch = Scratch::new("system-job");
    let log = scratch.dir.join("prompts.jsonl");
    let stale = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR).join("ask_naming_0");
    std::fs::create_dir_all(&stale).unwrap();
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    assert!(!stale.exists(), "what an earlier run left is swept at start");

    assert!(hub.send(&HubFrame::AskHarness(system_job("ask:naming:1", None))));
    let answer = hub.wait("the system job's answer", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == "ask:naming:1").cloned()).await;
    assert!(answer.error.is_none() && answer.text.as_deref().is_some_and(|t| !t.trim().is_empty()), "{answer:?}");
    let runs = prompt_log(&log);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["prompt"], "<message>\nfix the login redirect\n</message>", "the input alone is the user's message");
    assert_eq!(runs[0]["bare_system_prompt"], "Name the thread in a few words.", "the instructions are the system prompt");
    assert_eq!(runs[0]["mcp"], false);
    assert_eq!(runs[0]["extra_mcp"], 0);
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let by = Instant::now() + SOON;
    while left_in(&ephemeral) > 0 && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(left_in(&ephemeral), 0, "the job's folder is put away");

    assert!(hub.send(&HubFrame::AskHarness(system_job("ask:naming:2", Some("turbo")))));
    let answer = hub.wait("the refused effort", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == "ask:naming:2").cloned()).await;
    let why = answer.error.unwrap_or_default();
    assert!(why.contains("no reasoning level named 'turbo'"), "{why}");
    assert_eq!(prompt_log(&log).len(), 1, "never run at another effort");
}

/// Every file under `dir`, at any depth.
fn files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() && !path.is_symlink() {
                dirs.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

/// The engine's run journals and their marks, wherever its profile keeps them
/// in the node's folder (every file in a `journals` folder).
fn journal_files(node: &std::path::Path) -> Vec<std::path::PathBuf> {
    files_under(node).into_iter().filter(|path| path.parent().and_then(|dir| dir.file_name()).is_some_and(|name| name == "journals")).collect()
}

/// Whether any journal file of the engine's holds `words`.
fn journaled(node: &std::path::Path, words: &str) -> Vec<std::path::PathBuf> {
    journal_files(node).into_iter().filter(|path| std::fs::read(path).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(words))).collect()
}

/// A thread idle since before its node noted what its harness is listed
/// (its harness never listed tools since; the node restarted in between)
/// is sent, at its next turn, a list that drops a tool. The session that
/// turn resumes was served the dropped tool by the list the order replaced,
/// so it is still listed to it, retired, and a call of it is the node's
/// `tool_retired`, never the hub's: Claude Code would otherwise read the
/// name gone as the whole `pill` server disconnected. The first order after
/// the restart comes by hash and drops a name only the first list had; the
/// order by list after it drops a name only the hashed list had, so each
/// kind of order is seen to keep the names it replaces on its own. A turn
/// that begins a version of the thread starts a fresh session, which is
/// listed the hub's list alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_dropped_by_a_resumed_turns_order_stays_listed_and_a_fresh_session_lists_clean() {
    let scratch = Scratch::new("tools-resumed");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let env = [("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    hub.hellos(1, SOON).await;
    let first = vec![tool("keep_it", "Stays."), tool("drop_by_hash", "Goes by hash.")];
    let thread = hub.create_with("Resumes its session", STAND_IN, AskBefore::Nothing, first).await;
    hub.start_turn(&thread, "First question").await;
    hub.turns_ended(&thread, 1, SOON).await;
    // Nothing has listed its tools: what its harness was served is only in
    // the thread's row.
    assert!(noted(&node, &thread).is_empty());
    node.stop();
    node.start_again(&env);
    hub.hellos(2, SOON).await;

    // The next turn's list comes by hash first: it drops a name only the
    // first list had, and adds one. No order by list comes before it, so
    // the name it drops is noted by the order by hash alone.
    let later = vec![tool("keep_it", "Stays."), tool("drop_it", "Goes.")];
    let hash = tool_catalog_hash(&later);
    assert!(hub.send(&HubFrame::ToolCatalog(ToolCatalog { hash: hash.clone(), tools: later.clone() })));
    let applied = hub.order("ref-later", &HubFrame::ToolsRef(ToolsRef { id: "ref-later".into(), thread: thread.clone(), hash })).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert_eq!(row_tools(&node, &thread), ["keep_it", "drop_it"]);
    assert_eq!(noted(&node, &thread), ["drop_by_hash", "keep_it"], "the order by hash notes the list it replaced");
    // Then a list drops the name only the hashed list had.
    hub.tools(&thread, vec![tool("keep_it", "Stays.")]).await;
    assert_eq!(row_tools(&node, &thread), ["keep_it"]);
    assert_eq!(noted(&node, &thread), ["drop_by_hash", "drop_it", "keep_it"], "the order by list notes the list it replaced");
    hub.start_turn(&thread, "Second question").await;
    hub.turns_ended(&thread, 2, SOON).await;
    let runs = runs_logged(&log);
    assert!(runs[1]["resume"].is_string(), "the second turn resumes the first's session: {runs:?}");

    let mut harness = ToolClient::start(&node, &thread).await;
    let listed = harness.request("tools/list", json!({})).await.unwrap();
    let names: Vec<&str> = listed["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["keep_it", "drop_by_hash", "drop_it"], "no name the session was served goes missing");
    assert_eq!(listed["tools"][0]["description"], "Stays.");
    assert_eq!(listed["tools"][1]["description"], pill_node::tools::RETIRED_DESCRIPTION);
    assert_eq!(listed["tools"][2]["description"], pill_node::tools::RETIRED_DESCRIPTION);
    for dropped in ["drop_by_hash", "drop_it"] {
        let why = harness.call(dropped, "x").await.expect_err("retired");
        let said: serde_json::Value = serde_json::from_str(&why).unwrap_or_else(|_| panic!("not JSON: {why}"));
        assert_eq!((said["error"].as_str(), said["tool"].as_str()), (Some("tool_retired"), Some(dropped)), "{said}");
    }
    hub.seen(|seen| assert!(seen.calls.is_empty(), "the hub was never asked: {:?}", seen.calls));

    // The member edits the second message: its turn begins a version, in a
    // fresh session, which is listed the hub's list alone.
    let (id, mut frame) = hub.turn_frame(&thread, "Second question, edited", None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fork = Some(Fork { earlier: "member: First question".into(), carryover: false });
    }
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    hub.turns_ended(&thread, 3, SOON).await;
    assert!(runs_logged(&log)[2]["resume"].is_null(), "the version begins in a fresh session");
    // The last session's tool server ended with its key: the fresh session's
    // process starts its own.
    until("the last session's tool server ended", SOON, || harness.ended()).await;
    let mut harness = ToolClient::start(&node, &thread).await;
    assert_eq!(harness.list().await, ["keep_it"], "a fresh session is listed no stub");
    let why = harness.call("drop_by_hash", "x").await.expect_err("never offered to this session");
    assert!(why.contains("no tool named drop_by_hash"), "{why}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A list of tools comes once, under its hash, and each thread names it by
/// that hash: the node keeps it once, lists it to every thread that names
/// it, and does not keep the orders whole once they are done. An order that
/// names a list the node does not hold says so, is not noted as done, and
/// is done when it comes again after the list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_of_tools_sent_once_by_hash_reaches_every_thread_that_names_it() {
    let scratch = Scratch::new("catalogs");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let a = hub.create("Names a list", STAND_IN).await;
    let b = hub.create("Names the same list", STAND_IN).await;
    let tools = vec![tool("say_back", "Gives a word back."), tool("look_up", "Looks a word up.")];
    let hash = tool_catalog_hash(&tools);
    let refer = |id: &str, thread: &pill_proto::ThreadId| HubFrame::ToolsRef(ToolsRef { id: id.into(), thread: thread.clone(), hash: hash.clone() });

    // Named before the node holds it: said, and not done.
    let missing = hub.order("tools-ref-a", &refer("tools-ref-a", &a)).await;
    assert!(!missing.ok);
    assert_eq!(missing.error.as_deref(), Some(format!("{TOOL_CATALOG_MISSING}{hash}").as_str()));

    // The list comes, and the same order sent again is done.
    assert!(hub.send(&HubFrame::ToolCatalog(ToolCatalog { hash: hash.clone(), tools: tools.clone() })));
    assert!(hub.send(&refer("tools-ref-a", &a)));
    hub.wait("the order sent again, done", SOON, |seen| seen.applied.get("tools-ref-a").filter(|applied| applied.ok).cloned()).await;
    let applied = hub.order("tools-ref-b", &refer("tools-ref-b", &b)).await;
    assert!(applied.ok, "{:?}", applied.error);
    // The list sent again changes nothing.
    assert!(hub.send(&HubFrame::ToolCatalog(ToolCatalog { hash: hash.clone(), tools: tools.clone() })));

    hub.start_turn(&a, "Begin").await;
    hub.turns_ended(&a, 1, SOON).await;
    assert_eq!(ToolClient::start(&node, &a).await.list().await, ["say_back", "look_up"]);
    hub.start_turn(&b, "Begin").await;
    hub.turns_ended(&b, 1, SOON).await;
    assert_eq!(ToolClient::start(&node, &b).await.list().await, ["say_back", "look_up"]);

    // A whole list, as an older hub sends it, is kept once among the lists
    // too: the same list is the same row.
    hub.tools(&a, tools.clone()).await;
    assert_eq!(ToolClient::start(&node, &a).await.list().await, ["say_back", "look_up"]);

    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let lists: i64 = db.query_row("SELECT COUNT(*) FROM tool_catalogs", [], |row| row.get(0)).unwrap();
    assert_eq!(lists, 1, "one list, however many threads name it");
    for thread in [&a, &b] {
        let (named, whole): (Option<String>, String) =
            db.query_row("SELECT tools_hash, tools FROM threads WHERE thread = ?1", [thread.to_string()], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        // Named by hash, and the row left without the list: a node not on
        // a trial serves it through the list the row names.
        assert_eq!(named.as_deref(), Some(hash.as_str()));
        assert_eq!(whole, "", "the row holds the list once, among the lists by hash");
    }
    let held: String = db.query_row("SELECT tools FROM tool_catalogs WHERE hash = ?1", [&hash], |row| row.get(0)).unwrap();
    assert_eq!(serde_json::from_str::<Vec<ToolSpec>>(&held).unwrap(), tools);
    let kept: i64 = db.query_row("SELECT COUNT(*) FROM inbox WHERE done = 1 AND frame != ''", [], |row| row.get(0)).unwrap();
    assert_eq!(kept, 0, "a done order is kept by its id alone");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// The tools a thread's row holds, as the node serves them: the row's own
/// list, else the one it names.
fn row_tools(node: &NodeProcess, thread: &pill_proto::ThreadId) -> Vec<String> {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let text: String = db
        .query_row(
            "SELECT CASE WHEN octet_length(t.tools) > 0 THEN t.tools ELSE c.tools END FROM threads t LEFT JOIN tool_catalogs c ON c.hash = t.tools_hash WHERE t.thread = ?1",
            [thread.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    serde_json::from_str::<Vec<ToolSpec>>(&text).unwrap().into_iter().map(|tool| tool.name).collect()
}

/// The tool names the node has noted as listed to the thread's session, in
/// order.
fn noted(node: &NodeProcess, thread: &pill_proto::ThreadId) -> Vec<String> {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut statement = db.prepare("SELECT name FROM tools_listed WHERE thread = ?1 ORDER BY name").unwrap();
    statement.query_map([thread.to_string()], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
}

/// A newer hub's list, whose tools carry fields this node does not know, is
/// kept under the hub's hash and served, as such a list always was before
/// lists went by hash. And an order naming a list, taken but not done when
/// the node stopped, is done when it starts again: its list is kept for it
/// across the restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_newer_hubs_list_is_kept_and_an_order_left_undone_is_done_after_a_restart() {
    let scratch = Scratch::new("catalog-skew");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let a = hub.create("Takes a newer list", STAND_IN).await;
    let b = hub.create("Waits for its list", STAND_IN).await;

    // As a newer hub writes it: MCP's `title`, `annotations` and
    // `outputSchema` beside the fields this node knows, hashed with them.
    let newer = "c0ffee".repeat(10) + "c0ff";
    let catalog = json!({
        "frame": "tool_catalog",
        "hash": newer,
        "tools": [{
            "name": "say_back", "description": "Gives a word back.", "title": "Say back",
            "input": { "type": "object", "properties": { "word": { "type": "string" } } },
            "annotations": { "readOnlyHint": true }, "outputSchema": { "type": "object" },
        }],
        "sent_by": "a newer hub",
    });
    assert!(hub.send_text(catalog.to_string()));
    let applied = hub.order("ref-newer", &HubFrame::ToolsRef(ToolsRef { id: "ref-newer".into(), thread: a.clone(), hash: newer.clone() })).await;
    assert!(applied.ok, "{:?}", applied.error);
    hub.start_turn(&a, "Begin").await;
    hub.turns_ended(&a, 1, SOON).await;
    assert_eq!(ToolClient::start(&node, &a).await.list().await, ["say_back"]);

    // Stopped with an order taken and not done, as a crash leaves it.
    node.stop();
    let later = vec![tool("look_up", "Looks a word up.")];
    let hash = tool_catalog_hash(&later);
    {
        let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
        db.execute("INSERT INTO tool_catalogs (hash, tools) VALUES (?1, ?2)", rusqlite::params![hash, serde_json::to_string(&later).unwrap()]).unwrap();
        let order = serde_json::to_string(&HubFrame::ToolsRef(ToolsRef { id: "ref-left".into(), thread: b.clone(), hash: hash.clone() })).unwrap();
        db.execute("INSERT INTO inbox (id, frame, at) VALUES ('ref-left', ?1, 1)", [order]).unwrap();
    }
    node.start_again(&[]);
    hub.hellos(2, SOON).await;
    let done = hub.wait("the order left undone, done", SOON, |seen| seen.applied.get("ref-left").cloned()).await;
    assert!(done.ok, "{:?}", done.error);
    assert_eq!(row_tools(&node, &b), ["look_up"]);
    assert_eq!(row_tools(&node, &a), ["say_back"], "the newer list outlives the restart");

    // Done already, its list let go since: the order sent again is answered
    // with what it came to, not with a missing list.
    node.stop();
    {
        let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
        db.execute("DELETE FROM tool_catalogs WHERE hash = ?1", [&hash]).unwrap();
    }
    node.start_again(&[]);
    hub.hellos(3, SOON).await;
    hub.seen_mut(|seen| {
        seen.applied.remove("ref-left");
    });
    let again = hub.order("ref-left", &HubFrame::ToolsRef(ToolsRef { id: "ref-left".into(), thread: b.clone(), hash })).await;
    assert!(again.ok && again.error.is_none(), "{again:?}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A thread's tools changed and changed back (A, then B, then A) reach the
/// node as the hub names them, each change under an order of its own
/// (`tools:{thread}:{digest}.{run}.{n}`). The first A's order sent again is
/// answered from what the node noted and changes nothing, which is why the
/// hub never sends A again under it; A under a new order is taken, and the
/// thread is served A again rather than kept on B.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_of_tools_changed_back_is_taken_under_a_new_order() {
    let scratch = Scratch::new("tools-changed-back");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Changes its tools back", STAND_IN).await;
    let a = vec![tool("say_back", "Gives a word back.")];
    let b = vec![tool("look_up", "Looks a word up.")];
    let order = |id: &str, tools: &[ToolSpec]| HubFrame::Tools(ToolsOrder { id: id.into(), thread: thread.clone(), tools: tools.to_vec() });
    let first_a = format!("tools:{thread}:aaaa.0123456789abcdef.1");
    let then_b = format!("tools:{thread}:bbbb.0123456789abcdef.2");
    let second_a = format!("tools:{thread}:aaaa.0123456789abcdef.3");
    for (id, tools, served) in [(&first_a, &a, "say_back"), (&then_b, &b, "look_up")] {
        let applied = hub.order(id, &order(id, tools)).await;
        assert!(applied.ok, "{id}: {:?}", applied.error);
        assert_eq!(row_tools(&node, &thread), [served]);
    }

    // The first A's order again: answered as done, and B kept.
    hub.seen_mut(|seen| {
        seen.applied.remove(&first_a);
    });
    let stale = hub.order(&first_a, &order(&first_a, &a)).await;
    assert!(stale.ok, "{:?}", stale.error);
    assert_eq!(row_tools(&node, &thread), ["look_up"], "an order done before changes nothing");

    // A under an order of its own: taken, and served.
    let applied = hub.order(&second_a, &order(&second_a, &a)).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert_eq!(row_tools(&node, &thread), ["say_back"]);
    hub.start_turn(&thread, "Begin").await;
    hub.turns_ended(&thread, 1, SOON).await;
    assert_eq!(ToolClient::start(&node, &thread).await.list().await, ["say_back"]);
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// The words Antigravity's first turn is told its tools' schemas with.
const SCHEMAS_SAID: &str = "Complete input schemas of your most used";

/// A turn whose opening is only the wiki's index, as the hub sends one when
/// the index changes.
fn turn_with_opening(hub: &Hub, thread: &pill_proto::ThreadId, text: &str, wiki_only: bool) -> (String, HubFrame) {
    let (id, mut frame) = hub.turn_frame(thread, text, None);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.opening = Some(if wiki_only {
            Opening { role: String::new(), rules: Vec::new(), registry: None, wiki: Some("- `a-page`: what a page holds".into()) }
        } else {
            Opening { role: "You do the work.".into(), rules: vec!["Be brief.".into()], registry: None, wiki: Some("- `a-page`: what a page holds".into()) }
        });
    }
    (id, frame)
}

/// A harness that shows its model no tool schema until it reads one (the
/// stand-in, named so here, as Antigravity is): the first turn of each of
/// its sessions is told its most used tools' schemas, in what the harness
/// is given and never in the message kept; a later turn is not, even with
/// an opening the hub sent again; a turn that begins a new version starts
/// a new session, and is told once; a compaction takes the note away, and
/// the next turn is told once. A harness that loads its tools itself is
/// never told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lazy_harness_is_told_its_first_tools_once_a_session() {
    let scratch = Scratch::new("lazy-tools");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let logged = ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap());
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[logged, ("PILL_LAZY_TOOL_HARNESSES", STAND_IN)]);
    hub.hellos(1, SOON).await;
    let tools = vec![tool("thread_register", "Says what the thread does."), tool("record_rows", "Reads the registered rows."), tool("node_pair", "Pairs a machine.")];
    let thread = hub.create("Reads its schemas lazily", STAND_IN).await;
    hub.tools(&thread, tools.clone()).await;

    let (id, frame) = turn_with_opening(&hub, &thread, "First question", false);
    assert!(hub.order(&id, &frame).await.ok);
    hub.turns_ended(&thread, 1, SOON).await;
    let runs = runs_logged(&log);
    let first = runs[0]["prompt"].as_str().unwrap();
    assert_eq!(first.matches(SCHEMAS_SAID).count(), 1, "{first}");
    assert!(first.contains("- `thread_register`: {") && first.contains("- `record_rows`: {") && !first.contains("node_pair"), "{first}");
    assert!(first.ends_with("First question"), "{first}");
    {
        let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let (text, prompt): (String, String) = db
            .query_row("SELECT text, prompt FROM messages WHERE thread = ?1 AND id = ?2", [thread.to_string(), format!("message-{id}")], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        assert_eq!(text, "First question", "the message kept is the member's alone");
        assert!(prompt.is_empty(), "the prompt is let go once its turn is over: {prompt}");
    }

    // The hub sends the opening again with a new wiki index: not told again.
    let (id, frame) = turn_with_opening(&hub, &thread, "Second question", true);
    assert!(hub.order(&id, &frame).await.ok);
    hub.turns_ended(&thread, 2, SOON).await;
    let second = runs_logged(&log)[1]["prompt"].as_str().unwrap().to_owned();
    assert!(second.contains("a-page") && !second.contains(SCHEMAS_SAID), "{second}");

    // A new version starts a new session: told once.
    let (id, mut frame) = turn_with_opening(&hub, &thread, "Second question, edited", true);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fork = Some(Fork { earlier: "member: First question".into(), carryover: false });
    }
    assert!(hub.order(&id, &frame).await.ok);
    hub.turns_ended(&thread, 3, SOON).await;
    let forked = runs_logged(&log)[2]["prompt"].as_str().unwrap().to_owned();
    assert_eq!(forked.matches(SCHEMAS_SAID).count(), 1, "{forked}");
    // Pill's block first, never where the member's edited message is said to be.
    assert!(forked.starts_with("<pill_instructions>\n") && forked.ends_with("Second question, edited"), "{forked}");
    let (closed, edited) = (forked.find("</pill_instructions>").unwrap(), forked.find("The member's edited message:").unwrap());
    assert!(closed < edited && forked.matches("<pill_instructions>").count() == 1, "{forked}");
    hub.start_turn(&thread, "Third question").await;
    hub.turns_ended(&thread, 4, SOON).await;
    let after = runs_logged(&log)[3]["prompt"].as_str().unwrap().to_owned();
    assert!(!after.contains(SCHEMAS_SAID), "{after}");

    // Its session compacted twice (as its follower counts them, kept in the
    // merge state): the next turn is told once, and the one after is not.
    node.stop();
    {
        let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
        let changed = db.execute("UPDATE threads SET merge = json_set(merge, '$.compactions', 2) WHERE thread = ?1 AND json_valid(merge)", [thread.to_string()]).unwrap();
        assert_eq!(changed, 1);
    }
    node.start_again(&[logged, ("PILL_LAZY_TOOL_HARNESSES", STAND_IN)]);
    hub.hellos(2, SOON).await;
    hub.start_turn(&thread, "Fourth question").await;
    hub.turns_ended(&thread, 5, SOON).await;
    let compacted = runs_logged(&log)[4]["prompt"].as_str().unwrap().to_owned();
    assert_eq!(compacted.matches(SCHEMAS_SAID).count(), 1, "told again after a compaction: {compacted}");
    assert!(compacted.ends_with("Fourth question"), "{compacted}");
    hub.start_turn(&thread, "Fifth question").await;
    hub.turns_ended(&thread, 6, SOON).await;
    let once = runs_logged(&log)[5]["prompt"].as_str().unwrap().to_owned();
    assert!(!once.contains(SCHEMAS_SAID), "once a compaction: {once}");

    // The same harness, not named lazy: a first turn is never told.
    node.stop();
    node.start_again(&[logged]);
    hub.hellos(3, SOON).await;
    let other = hub.create("Loads its tools itself", STAND_IN).await;
    hub.tools(&other, tools).await;
    let (id, frame) = turn_with_opening(&hub, &other, "First question here", false);
    assert!(hub.order(&id, &frame).await.ok);
    hub.turns_ended(&other, 1, SOON).await;
    let runs = runs_logged(&log);
    let plain = runs.last().unwrap()["prompt"].as_str().unwrap();
    assert!(plain.ends_with("First question here") && !plain.contains(SCHEMAS_SAID), "{plain}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// Sets the thread's merge state fields as its follower would have kept
/// them, the node stopped.
fn set_merge(node: &NodeProcess, thread: &pill_proto::ThreadId, path: &str, value: &str) {
    let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
    let changed = db.execute(&format!("UPDATE threads SET merge = json_set(merge, '{path}', json(?2)) WHERE thread = ?1 AND json_valid(merge)"), [thread.to_string(), value.to_owned()]).unwrap();
    assert_eq!(changed, 1);
}

/// Sets whether the thread was being followed when the node stopped: one
/// not followed is not followed again at the node's start, only once a turn
/// of it is taken up, after that turn read its merge state.
fn set_live(node: &NodeProcess, thread: &pill_proto::ThreadId, live: bool) {
    let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
    assert_eq!(db.execute("UPDATE threads SET live = ?2 WHERE thread = ?1", rusqlite::params![thread.to_string(), i64::from(live)]).unwrap(), 1);
}

/// The thread's kept lazy note, as (resets, absorb_reset, owed), and its
/// merge state's count of resets.
fn lazy_row(node: &NodeProcess, thread: &pill_proto::ThreadId) -> ((i64, i64, i64), i64) {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let row = db.query_row("SELECT resets, absorb_reset, owed FROM lazy_notes WHERE thread = ?1", [thread.to_string()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
    let resets = db.query_row("SELECT COALESCE(json_extract(merge, '$.session_resets'), 0) FROM threads WHERE thread = ?1", [thread.to_string()], |row| row.get(0)).unwrap();
    (row, resets)
}

/// Keeps the thread's lazy note as told at `compactions`, the node running
/// (its follower never writes the kept note): fewer than its merge state
/// counts is a compaction the session made since it was last told.
fn set_lazy_told_at(node: &NodeProcess, thread: &pill_proto::ThreadId, compactions: i64) {
    let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(db.execute("UPDATE lazy_notes SET compactions = ?2 WHERE thread = ?1", rusqlite::params![thread.to_string(), compactions]).unwrap(), 1);
}

/// The thread's kept lazy note, as (compactions, message, owed).
fn lazy_kept(node: &NodeProcess, thread: &pill_proto::ThreadId) -> (i64, String, i64) {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.query_row("SELECT compactions, message, owed FROM lazy_notes WHERE thread = ?1", [thread.to_string()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap()
}

/// The hub's durable message sent only for a running turn
/// (`only_running`): given at once with no action in progress. Gives the
/// message's id once the node has answered its frame.
async fn hubs_steer_only_running(hub: &Hub, thread: &pill_proto::ThreadId, text: &str) -> String {
    let (id, frame) = hub.turn_frame(thread, text, None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let message_id = order.message.id.clone();
    let steer = HubFrame::Steer(pill_proto::wire::Steer { id: id.clone(), thread: thread.clone(), message: order.message, ephemeral: Some(false), only_running: true });
    let applied = hub.order(&id, &steer).await;
    assert!(applied.ok, "the message was not taken into the running turn: {:?}", applied.error);
    message_id
}

/// Hill-Climb Wave 14B: a lazy harness's session compacted while its turn
/// runs (the note kept as told before the compaction its merge state
/// counts): the hub's message only for that running turn is told the note
/// first, and it is noted with that message once the agent says it took
/// it. A second message into the same turn is not told it, nor is the
/// next turn the hub starts: the note a compaction owes is said once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lazy_harness_steer_after_a_compaction_is_told_its_tools_once() {
    let scratch = Scratch::new("lazy-tools-steer");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    // The turn goes on a while after its command returns, taking steers.
    let env = [
        ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()),
        ("PILL_LAZY_TOOL_HARNESSES", STAND_IN),
        ("ZERON_MOCK_LONG_TOOL", "1"),
        ("ZERON_MOCK_TOOL_SECS", "2"),
        ("ZERON_MOCK_STEER_WAITS", "1"),
        ("ZERON_MOCK_AFTER_TOOL_MS", "10000"),
    ];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered lazily", STAND_IN).await;
    hub.tools(&thread, vec![tool("thread_register", "Says what the thread does."), tool("record_rows", "Reads the registered rows.")]).await;
    hub.start_turn(&thread, "First question").await;
    hub.turns_ended(&thread, 1, SOON).await;
    assert_eq!(runs_logged(&log)[0]["prompt"].as_str().unwrap().matches(SCHEMAS_SAID).count(), 1, "the first turn is told");

    // Compacted: the turn the hub starts next is told, as before.
    node.stop();
    set_merge(&node, &thread, "$.compactions", "1");
    node.start_again(&env);
    hub.hellos(2, SOON).await;
    hub.start_turn(&thread, "Second question").await;
    hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    let second = runs_logged(&log)[1]["prompt"].as_str().unwrap().to_owned();
    assert_eq!(second.matches(SCHEMAS_SAID).count(), 1, "{second}");
    // The command returns; the turn goes on. Its session compacts again
    // meanwhile: the note kept is the one told before.
    hub.wait("the agent's command, returned", SOON, |seen| (!foreground_runs(seen, &thread)).then_some(())).await;
    set_lazy_told_at(&node, &thread, 0);
    hub.seen(|seen| assert!(seen.ended(&thread).len() == 1, "the second turn still runs: {:?}", outline(seen.list(&thread))));

    let renew = hubs_steer_only_running(&hub, &thread, "Renew your claim").await;
    hub.wait("the steer, taken by the agent", SOON, |seen| (said_back(seen.list(&thread), "Renew your claim") >= 1).then_some(())).await;
    hub.wait("the steer, noted told", SOON, |_| (lazy_kept(&node, &thread) == (1, renew.clone(), 0)).then_some(())).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    let heard: Vec<String> = joined(&list).into_iter().filter(|line| line.starts_with("text:") && line.contains("Renew your claim")).collect();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0].matches(SCHEMAS_SAID).count(), 1, "told the note first: {heard:?}");
    assert!(!heard[0].contains("Rules:"), "never the turn's rules into a running turn: {heard:?}");

    hubs_steer_only_running(&hub, &thread, "Use the March figures").await;
    hub.wait("the second steer, taken by the agent", SOON, |seen| (said_back(seen.list(&thread), "Use the March figures") >= 1).then_some(())).await;
    hub.turns_ended(&thread, 2, SOON).await;
    hub.start_turn(&thread, "Third question").await;
    hub.turns_ended(&thread, 3, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_eq!(said_back(&list, "Third question"), 1, "the next turn, given by the runtime's mailbox: {:?}", joined(&list));
    assert_eq!(said_back(&list, SCHEMAS_SAID), 1, "told once, with the first steer alone: {:?}", joined(&list));
    assert_eq!(runs_logged(&log).len(), 2, "no run of its own: {:?}", runs_logged(&log));
    assert_eq!(lazy_kept(&node, &thread), (1, renew, 0), "noted with the steer told it, nothing owed");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// The engine's journal lines (any run's) of a `Steered` boundary naming
/// `message` as the one the agent took.
fn steered_journaled(node: &std::path::Path, message: &str) -> Vec<String> {
    let named = format!("\"messageId\":\"{message}\"");
    journal_files(node)
        .into_iter()
        .filter_map(|path| std::fs::read(path).ok())
        .flat_map(|bytes| String::from_utf8_lossy(&bytes).lines().map(str::to_owned).collect::<Vec<_>>())
        .filter(|line| line.contains("\"type\":\"steered\"") && line.contains(&named))
        .collect()
}

/// Follow-up 14B N1: the agent's word on a steer names the message it took,
/// end to end: the harness says it (`SteerMessage::message_id`), the engine
/// journals its `Steered` with that `messageId` (retiring that steer, not
/// the oldest), and the node, reading it, retires the same one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_agents_steered_word_names_the_message_it_took() {
    let scratch = Scratch::new("steered-message-id");
    let hub = Hub::start().await;
    // The turn goes on a while after its command returns, taking steers.
    let env = [("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "2"), ("ZERON_MOCK_STEER_WAITS", "1"), ("ZERON_MOCK_AFTER_TOOL_MS", "10000")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Steered by its id", STAND_IN).await;
    hub.start_turn(&thread, "First question").await;
    hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    hub.wait("the agent's command, returned", SOON, |seen| (!foreground_runs(seen, &thread)).then_some(())).await;
    let renew = hubs_steer_only_running(&hub, &thread, "Renew your claim").await;
    hub.wait("the steer, taken by the agent", SOON, |seen| (said_back(seen.list(&thread), "Renew your claim") >= 1).then_some(())).await;
    hub.wait("its Steered, journaled under its id", SOON, |_| (!steered_journaled(&node.data, &renew).is_empty()).then_some(())).await;
    let figures = hubs_steer_only_running(&hub, &thread, "Use the March figures").await;
    hub.wait("the second steer, taken by the agent", SOON, |seen| (said_back(seen.list(&thread), "Use the March figures") >= 1).then_some(())).await;
    hub.wait("its Steered, journaled under its own id", SOON, |_| (!steered_journaled(&node.data, &figures).is_empty()).then_some(())).await;
    assert_eq!(steered_journaled(&node.data, &renew).len(), 1, "each boundary names its own message once");
    hub.turns_ended(&thread, 1, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_eq!(said_back(&list, "Renew your claim"), 1, "{:?}", joined(&list));
    assert_eq!(said_back(&list, "Use the March figures"), 1, "{:?}", joined(&list));
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty(), "nothing held again: {:?}", seen.held(&thread));
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
}

/// Hill-Climb Wave 14B, Review 1 P1-1: the member's message from a channel
/// is told the lazy harness's note after a compaction, and the engine
/// takes it into the running turn, but the agent ends its turn without it
/// and the run exits, dropping it unread. The note is not spent: held
/// again, the message begins a turn of its own told the note (never taken
/// for a message asked again), noted with it then, and the turn after is
/// told nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lazy_harness_steer_told_its_tools_then_dropped_unread_leaves_the_note_for_the_next_turn() {
    const STOP: &str = "STOP do not place the order";
    let (_scratch, log, hub, mut node, thread, texted) = completed_with_a_steer_untaken("lazy-tools-steer-dropped", "exit", false, true).await;

    hub.wait("the message, given to the agent in a run of its own", SOON, |_| (runs_saying_so_far(&log, STOP) >= 1).then_some(())).await;
    hub.turns_ended(&thread, 3, SOON).await;
    let runs = runs_logged(&log);
    let own: Vec<String> = runs.iter().filter_map(|run| run["prompt"].as_str()).filter(|prompt| prompt.contains(STOP)).map(str::to_owned).collect();
    assert_eq!(own.len(), 1, "given once: {runs:?}");
    assert_eq!(own[0].matches(SCHEMAS_SAID).count(), 1, "the note the dropped steer never delivered goes with it: {}", own[0]);
    assert!(own[0].ends_with(STOP), "{}", own[0]);
    assert_eq!(lazy_kept(&node, &thread), (1, texted.clone(), 0), "noted with the turn it began, nothing owed");

    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    hub.start_turn(&thread, "Then check the receipt").await;
    hub.turns_ended(&thread, 4, SOON).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    assert_eq!(said_back(&list, "Then check the receipt"), 1, "{:?}", joined(&list));
    assert_eq!(said_back(&list, SCHEMAS_SAID), 0, "the turn after is told nothing: {:?}", joined(&list));
    assert_eq!(runs_logged(&log).iter().filter(|run| run["prompt"].as_str().is_some_and(|prompt| prompt.contains(SCHEMAS_SAID))).count(), 3, "told with the first turn, the one after the compaction, and the held message's alone");
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
}

/// Follow-up 14B M5, Fix Round (Review 1 P1-1): the member's message held
/// behind an action, kept through a stop, begins a turn of its own when the
/// member sends again, told the lazy harness's note after a compaction, and
/// the engine refuses that turn (its words call Codex's own skill). It is
/// given once, never tried again on each pass of the thread's loop, and the
/// member's next message behind it goes on. The note the refused turn was
/// told is never spent by it: said after the compaction all the same, with
/// the next message or the turn after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_message_whose_own_turn_the_engine_refuses_is_given_once_and_leaves_the_note_owed() {
    const NEXT: &str = "Check the basket instead";
    const AFTER: &str = "Then check the receipt";
    const TRIED_AGAIN: &str = "a held message could not be given: trying again";
    let scratch = Scratch::new("lazy-tools-held-refused");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let env = [
        ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()),
        ("PILL_LAZY_TOOL_HARNESSES", STAND_IN),
        ("ZERON_MOCK_LONG_TOOL", "1"),
        ("ZERON_MOCK_TOOL_SECS", "8"),
        ("ZERON_MOCK_STEER_WAITS", "1"),
    ];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Refused lazily", STAND_IN).await;
    hub.tools(&thread, vec![tool("thread_register", "Says what the thread does."), tool("record_rows", "Reads the registered rows.")]).await;
    hub.start_turn(&thread, "Look at the basket first").await;
    hub.turns_ended(&thread, 1, SOON).await;
    node.stop();
    set_merge(&node, &thread, "$.compactions", "1");
    node.start_again(&env);
    hub.hellos(2, SOON).await;
    hub.start_turn(&thread, "Place the order").await;
    hub.wait("the agent's command, running", SOON, |seen| foreground_runs(seen, &thread).then_some(())).await;
    let placed = runs_logged(&log).last().unwrap()["prompt"].as_str().unwrap().to_owned();
    assert_eq!(placed.matches(SCHEMAS_SAID).count(), 1, "the turn after the compaction is told: {placed}");
    // Compacted again as the command runs: the note kept is the one before.
    set_lazy_told_at(&node, &thread, 0);

    // Held behind the action, then kept through the stop.
    let refused = hub.steer(&thread, &refused_words()).await;
    hub.wait("word that it is held behind the action", SOON, |seen| (seen.held(&thread) == [refused.clone()]).then_some(())).await;
    hub.interrupt(&thread).await;
    hub.turns_ended(&thread, 2, SOON).await;
    hub.wait("word that it is still held, for the next message", SOON, |seen| (seen.held(&thread) == [refused.clone()]).then_some(())).await;

    // The member sends again: the kept message goes first, begins a turn of
    // its own told the note, and the engine refuses that turn.
    hub.steer(&thread, NEXT).await;
    hub.wait("word that nothing is held any more", SOON, |seen| seen.held(&thread).is_empty().then_some(())).await;
    hub.wait("the next message, given to the agent", SOON, |seen| (runs_saying_so_far(&log, NEXT) + said_back(seen.list(&thread), NEXT) >= 1).then_some(())).await;
    hub.turns_ended(&thread, 3, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    let never_began = |node: &NodeProcess| node.log().lines().filter(|line| line.contains(&refused) && line.contains("never began its turn")).count();
    let began = Instant::now();
    while never_began(&node) == 0 {
        assert!(began.elapsed() < SOON, "the refused turn's note: never let go\n{}", node.log_tail());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Several passes of the thread's loop: never tried again.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(node.log().matches(TRIED_AGAIN).count(), 0, "given once, never tried again:\n{}", node.log_tail());
    assert_eq!(never_began(&node), 1, "its note let go once:\n{}", node.log_tail());
    let (_, kept, owed) = lazy_kept(&node, &thread);
    assert!(kept != refused || owed == 1, "never spent by the refused turn: {:?}", lazy_kept(&node, &thread));

    hub.start_turn(&thread, AFTER).await;
    hub.turns_ended(&thread, 4, SOON).await;
    hub.wait("the thread at rest", SOON, |seen| (seen.state(&thread) != Some(LiveState::Running)).then_some(())).await;
    let list = hub.seen(|seen| seen.list(&thread).to_vec());
    let given = |words: &str| runs_saying(&log, words) + said_back(&list, words);
    assert_eq!((given(NEXT), given(AFTER)), (1, 1), "once each: {:?}\n{:?}", runs_logged(&log), joined(&list));
    let told_in_runs = runs_logged(&log).iter().filter_map(|run| run["prompt"].as_str()).filter(|prompt| (prompt.contains(NEXT) || prompt.contains(AFTER)) && prompt.contains(SCHEMAS_SAID)).count();
    assert!(told_in_runs + said_back(&list, SCHEMAS_SAID) >= 1, "the note the refused turn was told is never lost: {:?}\n{:?}", runs_logged(&log), joined(&list));
    let (_, kept, owed) = lazy_kept(&node, &thread);
    assert!(kept != refused && owed == 0, "noted with the message told it: {:?}", lazy_kept(&node, &thread));
    assert_eq!(node.log().matches(TRIED_AGAIN).count(), 0, "{}", node.log_tail());
    hub.seen(|seen| {
        assert!(seen.held(&thread).is_empty());
        assert!(seen.faults.is_empty(), "{:?}", seen.faults);
    });
    hub.end_thread(&thread).await;
    node.stop();
}

/// Hill-Climb Wave 8A-2: an engine that retires a lazy harness's session
/// (silence, a poisoned or crash-looping process) starts a fresh one that
/// never saw the note, dropping the measured context: the next turn is
/// told once, the one after is not. A fork on a measured context is told
/// once and absorbs the reset its own run makes (as its turn ends, Wave
/// 12A); the next turn says nothing, and the next retirement, one reset
/// on, is told once more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lazy_harness_is_told_its_tools_again_after_its_session_is_retired() {
    let scratch = Scratch::new("lazy-tools-retired");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let logged = ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap());
    let env = [logged, ("PILL_LAZY_TOOL_HARNESSES", STAND_IN)];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    let mut hellos = 1;
    hub.hellos(hellos, SOON).await;
    let thread = hub.create("Retired lazily", STAND_IN).await;
    hub.tools(&thread, vec![tool("thread_register", "Says what the thread does."), tool("record_rows", "Reads the registered rows.")]).await;
    let mut turns = 0;
    let told = |n: usize| runs_logged(&log)[n - 1]["prompt"].as_str().unwrap().matches(SCHEMAS_SAID).count();

    for (text, times) in [("First question", 1), ("Second question", 0)] {
        hub.start_turn(&thread, text).await;
        turns += 1;
        hub.turns_ended(&thread, turns, SOON).await;
        assert_eq!(told(turns), times, "{text}");
    }

    // Retired: the engine's fresh session dropped the measured context.
    node.stop();
    set_merge(&node, &thread, "$.session_resets", "1");
    set_merge(&node, &thread, "$.context_used", "null");
    node.start_again(&env);
    hellos += 1;
    hub.hellos(hellos, SOON).await;
    for (text, times) in [("After the retirement", 1), ("And after that", 0)] {
        hub.start_turn(&thread, text).await;
        turns += 1;
        hub.turns_ended(&thread, turns, SOON).await;
        assert_eq!(told(turns), times, "{text}");
    }

    // A fork on a measured context: told once, its own reset absorbed. Not
    // followed at the start, so no frame drops the figure before the fork
    // reads it (the stand-in reports no usage: every frame says none).
    node.stop();
    set_merge(&node, &thread, "$.context_used", "50000");
    set_live(&node, &thread, false);
    node.start_again(&env);
    hellos += 1;
    hub.hellos(hellos, SOON).await;
    let (id, mut frame) = turn_with_opening(&hub, &thread, "Second question, edited", true);
    if let HubFrame::StartTurn(turn) = &mut frame {
        turn.fork = Some(Fork { earlier: "member: First question".into(), carryover: false });
    }
    assert!(hub.order(&id, &frame).await.ok);
    turns += 1;
    hub.turns_ended(&thread, turns, SOON).await;
    assert_eq!(told(turns), 1, "the fork");
    // Hill-Climb Wave 12A: the fork's fresh session started told (its
    // prompt carried the note), so the follower's turn end
    // (`threads.rs`, `Shared::end_lazy_note_credit`) absorbs the reset its
    // run counted before it was prepared: the note is kept at that count,
    // its absorb spent, before any later turn begins.
    let by = Instant::now() + SOON;
    let forked_at = loop {
        let ((kept, absorb, owed), counted) = lazy_row(&node, &thread);
        if (kept, absorb, owed) == (counted, 0, 0) && counted == 2 {
            break kept;
        }
        assert!(Instant::now() < by, "the fork's turn end absorbs its own reset: kept ({kept}, {absorb}, {owed}), counted {counted}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    hub.start_turn(&thread, "After the fork").await;
    turns += 1;
    hub.turns_ended(&thread, turns, SOON).await;
    assert_eq!(told(turns), 0, "the fork's own reset is not told again");
    let ((spent_at, absorb, owed), _) = lazy_row(&node, &thread);
    assert_eq!((absorb, owed), (0, 0), "spent by the turn after");
    assert!(spent_at >= forked_at, "kept at the count then: {spent_at}");

    // Retired after the fork, one reset past the count kept: told once.
    node.stop();
    let (_, resets_now) = lazy_row(&node, &thread);
    assert!(resets_now <= spent_at + 1, "no reset past the fork's own: {resets_now} > {spent_at} + 1");
    set_merge(&node, &thread, "$.session_resets", &(spent_at + 1).to_string());
    set_merge(&node, &thread, "$.context_used", "null");
    node.start_again(&env);
    hellos += 1;
    hub.hellos(hellos, SOON).await;
    for (text, times) in [("After the second retirement", 1), ("Last question", 0)] {
        hub.start_turn(&thread, text).await;
        turns += 1;
        hub.turns_ended(&thread, turns, SOON).await;
        assert_eq!(told(turns), times, "{text}");
    }
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// Hill-Climb Wave 12A, on the engine's own path: the provider no longer
/// has the session a turn resumes, and the engine replaces it with a fresh
/// one (`reject_resume`) in a turn the node told nothing. The run that is
/// refused goes without the note; the fresh one is told it once, by
/// `Hooked::prepare`; the follower's turn end absorbs the reset it made, so
/// the turn after, which resumes the new session, is not told. A second
/// replacement does the same, and a retirement counted outside any turn is
/// told by the node's turn once more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lazy_harness_is_told_its_tools_in_the_session_the_engine_replaces_a_rejected_one_with() {
    let scratch = Scratch::new("lazy-tools-rejected");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let env = [("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("PILL_LAZY_TOOL_HARNESSES", STAND_IN)];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    let (mut hellos, mut turns) = (1, 0);
    hub.hellos(hellos, SOON).await;
    let thread = hub.create("Rejected lazily", STAND_IN).await;
    hub.tools(&thread, vec![tool("thread_register", "Says what the thread does."), tool("record_rows", "Reads the registered rows.")]).await;
    // Each run given `text`, in order: the session it was told to resume,
    // and how many times its prompt says the note.
    let runs_of = |text: &str| -> Vec<(Option<String>, usize)> {
        runs_logged(&log)
            .iter()
            .filter(|run| run["prompt"].as_str().is_some_and(|prompt| prompt.ends_with(text)))
            .map(|run| (run["resume"].as_str().map(str::to_owned), run["prompt"].as_str().unwrap().matches(SCHEMAS_SAID).count()))
            .collect()
    };

    hub.start_turn(&thread, "First question").await;
    turns += 1;
    hub.turns_ended(&thread, turns, SOON).await;
    assert_eq!(runs_of("First question"), [(None, 1)]);
    hub.start_turn(&thread, "Second question").await;
    turns += 1;
    hub.turns_ended(&thread, turns, SOON).await;
    let second = runs_of("Second question");
    assert_eq!(second.len(), 1, "{second:?}");
    let mut session = second[0].0.clone().expect("the second turn resumes the first's session");
    assert_eq!(second[0].1, 0, "told already");

    for (nth, replaced, after) in [(1, "Third question", "Fourth question"), (2, "Fifth question", "Sixth question")] {
        // The session is gone at the provider, on a measured context. Not
        // followed at the start, so no frame drops the figure before the
        // turn is planned (the stand-in reports no usage).
        node.stop();
        set_merge(&node, &thread, "$.context_used", "50000");
        set_live(&node, &thread, false);
        node.start_again(&[env[0], env[1], ("ZERON_MOCK_REJECT_RESUME", &session)]);
        hellos += 1;
        hub.hellos(hellos, SOON).await;
        hub.start_turn(&thread, replaced).await;
        turns += 1;
        hub.turns_ended(&thread, turns, SOON).await;
        assert_eq!(runs_of(replaced), [(Some(session.clone()), 0), (None, 1)], "the node's turn told nothing, the engine's fresh session is told once");
        // Before any later turn begins: the follower's turn end kept the
        // note at the reset the replacement counted.
        let by = Instant::now() + SOON;
        loop {
            let (kept, counted) = lazy_row(&node, &thread);
            if kept == (nth, 0, 0) && counted == nth {
                break;
            }
            assert!(Instant::now() < by, "the turn's end absorbs its own reset: kept {kept:?}, counted {counted}, wanted {nth}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        hub.start_turn(&thread, after).await;
        turns += 1;
        hub.turns_ended(&thread, turns, SOON).await;
        let resumed = runs_of(after);
        assert_eq!(resumed.len(), 1, "{resumed:?}");
        assert_eq!(resumed[0].1, 0, "not told again for the replacement: {after}");
        let fresh = resumed[0].0.clone().expect("the turn after resumes the fresh session");
        assert_ne!(fresh, session);
        session = fresh;
    }

    // Retired outside any turn, one reset past the count kept: told.
    node.stop();
    set_merge(&node, &thread, "$.session_resets", "3");
    set_merge(&node, &thread, "$.context_used", "null");
    node.start_again(&env);
    hellos += 1;
    hub.hellos(hellos, SOON).await;
    for (text, times) in [("After the retirement", 1), ("Last question", 0)] {
        hub.start_turn(&thread, text).await;
        turns += 1;
        hub.turns_ended(&thread, turns, SOON).await;
        assert_eq!(runs_of(text), [(Some(session.clone()), times)], "{text}");
    }
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A system job whose harness reaches for a tool is cut off there: it fails
/// with why, nothing it said comes back, and nothing of it is journaled.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_job_that_reaches_for_a_tool_fails_and_keeps_nothing() {
    let scratch = Scratch::new("system-job-tool");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_BARE_TOOL", "1"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    assert!(hub.send(&HubFrame::AskHarness(system_job("ask:naming:tool", None))));
    let answer = hub.wait("the tool-using job's answer", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == "ask:naming:tool").cloned()).await;
    assert!(answer.text.is_none(), "nothing it said comes back: {answer:?}");
    assert_eq!(answer.error.as_deref(), Some(pill_node::ask::TOOL_USED), "{answer:?}");
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let by = Instant::now() + SOON;
    while left_in(&ephemeral) > 0 && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(left_in(&ephemeral), 0, "the job's folder is put away");
    let node = scratch.dir.join("node");
    for words in ["leaked words", "fix the login redirect", "Name the thread"] {
        assert!(journaled(&node, words).is_empty(), "{words:?} reached a journal on disk");
    }
}

/// A node killed mid-job leaves no journal of it on disk, and started
/// again it never runs the job again: its folder and chat are put away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_job_cut_off_by_a_crash_leaves_no_journal_and_is_never_run_again() {
    let scratch = Scratch::new("system-job-crash");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let slow = [("ZERON_MOCK_DELAY_MS", "2000"), ("ZERON_MOCK_REPEAT", "50"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &slow);
    hub.hellos(1, SOON).await;
    assert!(hub.send(&HubFrame::AskHarness(system_job("ask:naming:crash", None))));
    let by = Instant::now() + SOON;
    while prompt_log(&log).is_empty() && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(prompt_log(&log).len(), 1, "the job's run began");
    // Long enough for the engine to journal what it would.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let data = scratch.dir.join("node");
    assert!(journaled(&data, "fix the login redirect").is_empty() && journaled(&data, "Name the thread").is_empty(), "the running job is journaled in memory alone");
    node.kill();
    let ephemeral = data.join(pill_node::ask::EPHEMERAL_DIR);
    assert_eq!(left_in(&ephemeral), 1, "the crash left the job's folder");
    assert!(journal_files(&data).iter().all(|path| !std::fs::read_to_string(path).unwrap_or_default().contains("ask-")), "no journal of the job's run");

    node.start_again(&slow);
    hub.hellos(2, SOON).await;
    let by = Instant::now() + SOON;
    while left_in(&ephemeral) > 0 && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(left_in(&ephemeral), 0, "what the crash left is put away at start");
    // Given time to bring a cut turn back, the engine runs nothing again.
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(prompt_log(&log).len(), 1, "the job was never run again after the crash");
    assert!(journaled(&data, "fix the login redirect").is_empty());
}

/// A job the hub stops waiting for is stopped where it stands, answered as
/// cancelled, and put away; nothing hangs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_system_job_is_stopped_and_put_away() {
    let scratch = Scratch::new("system-job-cancel");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "2000"), ("ZERON_MOCK_REPEAT", "50"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    assert!(hub.send(&HubFrame::AskHarness(system_job("ask:naming:slow", None))));
    let by = Instant::now() + SOON;
    while prompt_log(&log).is_empty() && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(prompt_log(&log).len(), 1, "the slow job's run began");
    let asked = Instant::now();
    assert!(hub.send(&HubFrame::CancelAsk(pill_proto::wire::CancelAsk { id: "ask:naming:slow".into(), keep_session: false })));
    let answer = hub.wait("the cancelled job's answer", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == "ask:naming:slow").cloned()).await;
    assert!(answer.text.is_none() && answer.error.as_deref() == Some(pill_node::ask::CANCELLED), "{answer:?}");
    assert!(asked.elapsed() < Duration::from_secs(20), "stopped where it stood: {:?}", asked.elapsed());
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let by = Instant::now() + SOON;
    while left_in(&ephemeral) > 0 && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(left_in(&ephemeral), 0, "the cancelled job's folder is put away");
    // A cancel for a job not running here is passed over.
    assert!(hub.send(&HubFrame::CancelAsk(pill_proto::wire::CancelAsk { id: "ask:none".into(), keep_session: false })));
}

/// The standbys' folders in the node's ephemeral folder.
fn standbys_in(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map(|entries| entries.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("standby-")).count()).unwrap_or(0)
}

/// Dictation latency wave 2A: a cleanup warmed for while its words were
/// spoken runs on the standby started for it (nothing reached the model
/// before its input), once; one asked with anything else (here another
/// system prompt, as another compartment's vocabulary makes) runs cold, as
/// does the same one asked again. Either way bare, answered, and put away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warmed_cleanup_runs_on_its_standby_once_and_any_other_runs_cold() {
    let scratch = Scratch::new("system-job-standby");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let cleanup = |id: &str| pill_proto::wire::AskHarness { lane: Some(pill_proto::wire::AskLane::Interactive), ..system_job(id, None) };
    let warm = pill_proto::wire::WarmHarness { id: "warm:cleanup:1".into(), ..pill_proto::wire::WarmHarness::of_ask(&cleanup("x")) };
    assert!(hub.send(&HubFrame::WarmHarness(warm.clone())));
    let by = Instant::now() + SOON;
    while standbys_in(&ephemeral) == 0 && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(standbys_in(&ephemeral), 1, "the standby was started");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(prompt_log(&log).is_empty(), "a warm runs nothing");

    assert!(hub.send(&HubFrame::AskHarness(cleanup("ask:cleanup:1"))));
    let answer = hub.wait("the warmed job's answer", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == "ask:cleanup:1").cloned()).await;
    assert!(answer.error.is_none() && answer.text.as_deref().is_some_and(|t| !t.trim().is_empty()), "{answer:?}");
    let runs = prompt_log(&log);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["from_standby"], true, "run on its standby");
    assert_eq!(runs[0]["prompt"], "<message>\nfix the login redirect\n</message>", "the input alone is the user's message");
    assert_eq!(runs[0]["bare_system_prompt"], "Name the thread in a few words.");
    assert_eq!(runs[0]["mcp"], false);
    assert_eq!(runs[0]["extra_mcp"], 0);

    // Single use: the same job asked again runs cold.
    assert!(hub.send(&HubFrame::AskHarness(cleanup("ask:cleanup:2"))));
    let answer = hub.wait("the second job's answer", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == "ask:cleanup:2").cloned()).await;
    assert!(answer.error.is_none(), "{answer:?}");
    assert_eq!(prompt_log(&log)[1]["from_standby"], false, "a standby is asked once");

    // Warmed again, then asked with another system prompt: never the
    // standby warmed for another.
    assert!(hub.send(&HubFrame::WarmHarness(pill_proto::wire::WarmHarness { id: "warm:cleanup:2".into(), ..warm })));
    let by = Instant::now() + SOON;
    while standbys_in(&ephemeral) == 0 && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let other = pill_proto::wire::AskHarness { system: "Another compartment's words.".into(), ..cleanup("ask:cleanup:3") };
    assert!(hub.send(&HubFrame::AskHarness(other)));
    let answer = hub.wait("the other job's answer", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == "ask:cleanup:3").cloned()).await;
    assert!(answer.error.is_none(), "{answer:?}");
    let runs = prompt_log(&log);
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(runs[2]["from_standby"], false, "another key runs cold");
    assert_eq!(runs[2]["bare_system_prompt"], "Another compartment's words.");
    // Every job's folder is put away; only the unasked standby's stays, for
    // its time.
    let by = Instant::now() + SOON;
    while left_in(&ephemeral) > 1 && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!((left_in(&ephemeral), standbys_in(&ephemeral)), (1, 1), "the jobs' folders are put away");
}

/// A dictation's cleanup (`lane: Interactive`) takes a turn of its own
/// lane on a real node: with every background turn held by slow Naming
/// jobs, it begins at once while one more background job waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cleanup_runs_while_background_jobs_hold_every_turn() {
    use pill_node::ask::MOST_AT_ONCE;
    let scratch = Scratch::new("cleanup-lane");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "2000"), ("ZERON_MOCK_REPEAT", "50"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let job = |id: &str, prompt: &str, lane: Option<pill_proto::wire::AskLane>| pill_proto::wire::AskHarness { prompt: format!("<message>\n{prompt}\n</message>"), lane, ..system_job(id, None) };
    // Each run's words, found in the log as written: runs at once may write
    // their lines into each other, so a line is not always whole JSON.
    let logged = || std::fs::read_to_string(&log).unwrap_or_default();
    let began = |words: &str| logged().contains(words);
    let naming: Vec<(String, String)> = (0..MOST_AT_ONCE).map(|n| (format!("ask:naming:{n}"), format!("slow background job {n} of eight"))).collect();
    for (id, words) in &naming {
        assert!(hub.send(&HubFrame::AskHarness(job(id, words, None))));
    }
    let all_began = || naming.iter().all(|(_, words)| began(words));
    let by = Instant::now() + SOON;
    while !all_began() && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(all_began(), "every background turn is held: {}", logged());

    let (cleanup, overflow) = ("ship it wait no hold it", "one background job too many");
    assert!(hub.send(&HubFrame::AskHarness(job("ask:naming:overflow", overflow, None))));
    assert!(hub.send(&HubFrame::AskHarness(job("ask:dictation-cleanup:1", cleanup, Some(pill_proto::wire::AskLane::Interactive)))));
    let by = Instant::now() + SOON;
    while !began(cleanup) && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(began(cleanup), "the cleanup began in its own lane: {}", logged());
    // Sent before the cleanup, yet still waiting: no background turn came free.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!began(overflow), "a ninth background job never takes the cleanup's turn: {}", logged());

    // Put away: the waiting job first, so no freed turn starts it.
    for id in std::iter::once("ask:naming:overflow").chain(naming.iter().map(|(id, _)| id.as_str())).chain(["ask:dictation-cleanup:1"]) {
        assert!(hub.send(&HubFrame::CancelAsk(pill_proto::wire::CancelAsk { id: id.into(), keep_session: false })));
        let answer = hub.wait("a cancelled job's answer", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == id).cloned()).await;
        assert_eq!(answer.error.as_deref(), Some(pill_node::ask::CANCELLED), "{answer:?}");
    }
    assert!(!began(overflow), "the waiting job was stopped before it ran");
    let ephemeral = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR);
    let by = Instant::now() + SOON;
    while left_in(&ephemeral) > 0 && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(left_in(&ephemeral), 0, "every job's folder is put away");
}

/// A turn in a project, through the node's own run hook: that project's
/// MCP servers reach the run; a turn in another project ends the process
/// still up and switches them; a turn outside any project gets none, and
/// neither does a system job, whatever it is asked for. The node's own
/// skills named for a project are never linked into the thread's folder
/// since the hub keeps the skills (Slice 2: `tests/hub_skills.rs`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projects_own_tools_reach_its_threads_runs_alone() {
    let scratch = Scratch::new("project-tools");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let (a, b) = (pill_proto::ProjectId::parse("prj_00000000000000000000000001").unwrap(), pill_proto::ProjectId::parse("prj_00000000000000000000000002").unwrap());
    let skill = |name: &str, projects: Vec<pill_proto::ProjectId>| {
        let dir = scratch.dir.join("skills-src").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\n---\n")).unwrap();
        pill_proto::NodeSkill { name: name.into(), from: dir.to_string_lossy().into_owned(), on: true, projects }
    };
    let server = |name: &str, projects: Vec<pill_proto::ProjectId>| pill_proto::McpServer { name: name.into(), target: format!("{name}-mcp --stdio"), on: true, projects };
    let settings = Settings {
        id: "project-tools".into(),
        address: Some("http://127.0.0.1:1/v1".into()),
        harnesses: vec![HarnessSettings {
            harness: STAND_IN.into(),
            env: Default::default(),
            files: Vec::new(),
            models: [("default".to_owned(), "a-small-model".to_owned())].into(),
            model_in_run: false,
            model_in_run_as: None,
            sessions: None,
            setup: None,
            tools: Some(pill_proto::wire::HarnessTools { skills: None, project_skills: Some(".agents/skills".into()), mcp: None }),
            home: None,
            account: None,
            background_compaction: None,
            code_mode: None,
        }],
        idle_ms: Some(120_000),
        quiet_after_ms: None,
        helper_wait_ms: None,
        tool_wait_ms: None,
        skills: vec![skill("a-kit", vec![a.clone()]), skill("b-kit", vec![b.clone()]), skill("everyone-kit", Vec::new())],
        mcp_servers: vec![server("a-tracker", vec![a.clone()]), server("b-tracker", vec![b.clone()]), server("b-logger", vec![b.clone()]), server("pill", vec![a.clone()])],
        model_formats: Default::default(),
        retention: Default::default(),
        spotlight: Default::default(),
        spotlight_project_folders: Vec::new(),
        vm: None,
        computer_use: None,
        remote_commands: false,
    };
    let applied = hub.order("project-tools", &HubFrame::Settings(settings)).await;
    assert!(applied.ok, "{:?}", applied.error);

    let thread = hub.create("Works in projects", STAND_IN).await;
    let folder = node.data.join("threads").join(thread.as_str());
    let links = || -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder.join(".agents/skills")).map(|dir| dir.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        names
    };
    async fn turn_in(hub: &Hub, thread: &pill_proto::ThreadId, project: Option<pill_proto::ProjectId>, text: &str, ended: usize) {
        let (id, mut frame) = hub.turn_frame(thread, text, None);
        if let HubFrame::StartTurn(turn) = &mut frame {
            turn.project = project;
        }
        let applied = hub.order(&id, &frame).await;
        assert!(applied.ok, "the turn was not started: {:?}", applied.error);
        hub.turns_ended(thread, ended, SOON).await;
    }

    // Outside any project: the run's own servers alone, no link.
    turn_in(&hub, &thread, None, "Outside", 1).await;
    let own = prompt_log(&log).last().unwrap()["extra_mcp"].as_u64().unwrap();
    assert!(links().is_empty(), "{:?}", links());

    // In A: A's server (never one named `pill`), and none of the node's
    // own skills in its folder.
    turn_in(&hub, &thread, Some(a.clone()), "In A", 2).await;
    assert_eq!(prompt_log(&log).last().unwrap()["extra_mcp"].as_u64().unwrap(), own + 1, "{:?}", prompt_log(&log));
    assert!(links().is_empty(), "{:?}", links());
    // The stand-in keeps no process between turns: a move has none to end,
    // so no restart is said (a live one is: `a_live_process_is_started_again_when_its_role_switches_read_only`).
    let restarts = |node: &NodeProcess| node.log().matches("the harness's process is started again in the thread's new project").count();
    assert_eq!(restarts(&node), 0, "from no project into A: {}", node.log_tail());

    // Moved to B: B's take A's place.
    turn_in(&hub, &thread, Some(b.clone()), "In B", 3).await;
    assert_eq!(prompt_log(&log).last().unwrap()["extra_mcp"].as_u64().unwrap(), own + 2, "{:?}", prompt_log(&log));
    assert!(links().is_empty(), "{:?}", links());
    assert_eq!(restarts(&node), 0, "from A into B: {}", node.log_tail());

    // Out of any project again: neither.
    turn_in(&hub, &thread, None, "Outside again", 4).await;
    assert_eq!(prompt_log(&log).last().unwrap()["extra_mcp"].as_u64().unwrap(), own);
    assert_eq!(restarts(&node), 0, "from B out of any project: {}", node.log_tail());
    assert!(links().is_empty(), "{:?}", links());

    // A system job: no tool server at all, and nothing linked anywhere.
    assert!(hub.send(&HubFrame::AskHarness(system_job("ask:naming:projects", None))));
    let answer = hub.wait("the system job's answer", SOON, |seen| seen.harness_answers.iter().find(|a| a.id == "ask:naming:projects").cloned()).await;
    assert!(answer.error.is_none(), "{answer:?}");
    let job = prompt_log(&log).last().cloned().unwrap();
    assert_eq!((job["mcp"].as_bool(), job["extra_mcp"].as_u64()), (Some(false), Some(0)), "{job}");
    assert!(links().is_empty());
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// P0 (grant-feedback misattribution): the same turn asked for again while
/// it runs (a hub that looked again after a reconnect sends it under another
/// frame) never ends or starts its process again: the turn runs on, once,
/// to its own end, and the harness is given it once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_turn_asked_for_again_while_it_runs_is_left_running() {
    let scratch = Scratch::new("again-while-running");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "400"), ("ZERON_MOCK_REPEAT", "8"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Asked again while it runs", STAND_IN).await;
    let first = hub.start_turn(&thread, "Take a while").await;
    hub.wait("the turn, begun", SOON, |seen| seen.list(&thread).iter().any(|piece| matches!(piece.turn, Some(TurnMark::Started { .. }))).then_some(())).await;
    // The same message again, under a frame of its own, while it runs.
    let (_, mut again) = hub.turn_frame(&thread, "Take a while", None);
    if let HubFrame::StartTurn(order) = &mut again {
        order.message.id = format!("message-{first}");
    }
    assert!(hub.send(&again));
    let ended = hub.turns_ended(&thread, 1, SOON).await;
    assert_eq!(ended, vec![TurnOutcome::Completed], "it ran on to its own end");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(hub.seen(|seen| seen.ended(&thread)), vec![TurnOutcome::Completed], "ended once");
    assert_eq!(runs_logged(&log).len(), 1, "the harness was given it once: {:?}", runs_logged(&log));
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// A member's durable message the hub sends again after the node was away,
/// only for a running turn (`only_running`). One whose frame the node did
/// already is answered from its note, as it was, and never given again.
/// One that reaches no running turn is handed back to the hub, even with
/// the thread's token still kept from the turn just over: it never begins a
/// turn and is never kept for the next one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_message_sent_again_only_for_a_running_turn_never_begins_one() {
    let scratch = Scratch::new("steer-sent-again");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "2")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Sent again only for a running turn", STAND_IN).await;
    hub.start_turn(&thread, "Start the short work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())
    })
    .await;
    // Given into the running turn the first time.
    let (given, frame) = hub.turn_frame(&thread, "Use the March figures", None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let first = pill_proto::wire::Steer { id: given.clone(), thread: thread.clone(), message: order.message, ephemeral: Some(false), only_running: false };
    assert!(hub.order(&given, &HubFrame::Steer(first.clone())).await.ok, "given into the running turn");
    hub.turns_ended(&thread, 1, SOON).await;
    // A message held behind the action may reach the engine as the turn
    // ends, and the engine runs it on: everything is over before counting.
    let at_rest = |seen: &Seen| {
        let starts = turn_starts(seen.list(&thread));
        (seen.ended(&thread).len() >= starts && seen.state(&thread) != Some(LiveState::Running) && seen.held(&thread).is_empty()).then_some(starts)
    };
    hub.wait("the thread at rest", SOON, at_rest).await;
    // Short: the token is kept only `TOKEN_KEPT` (5 s) after the turn, and
    // it must still be there when the frame below arrives.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let starts = hub.wait("the thread still at rest", SOON, at_rest).await;
    assert!(kept_token(&node, &thread).is_some(), "the turn's token is still kept a moment after it");

    // The same frame sent again only for a running turn: done already.
    hub.seen_mut(|seen| seen.applied.remove(&given));
    let again = pill_proto::wire::Steer { only_running: true, ..first };
    let answered = hub.order(&given, &HubFrame::Steer(again)).await;
    assert!(answered.ok, "answered from its note, as it was: {answered:?}");

    // A frame it never saw, sent only for a running turn: none runs, and
    // the token left over is no leave to begin one.
    let (lost, frame) = hub.turn_frame(&thread, "I took the test last night", None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let lost_steer = HubFrame::Steer(pill_proto::wire::Steer { id: lost.clone(), thread: thread.clone(), message: order.message, ephemeral: Some(false), only_running: true });
    let back = hub.order(&lost, &lost_steer).await;
    assert!(!back.ok && back.error.as_deref().is_some_and(|why| why.contains("ended before it could be given")), "handed back to the hub: {back:?}");

    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        let list = seen.list(&thread);
        assert_eq!(turn_starts(list), starts, "no turn began: {:?}", outline(list));
        let texts = message_texts(list);
        assert_eq!(texts.iter().filter(|text| text.as_str() == "Use the March figures").count(), 1, "given once: {:?}", outline(list));
        assert!(!texts.contains(&"I took the test last night".to_owned()), "never in the list: {:?}", outline(list));
        assert!(seen.held(&thread).is_empty(), "nothing is kept for a next turn");
    });
    // Asked again, the frame handed back is answered as it was.
    hub.seen_mut(|seen| seen.applied.remove(&lost));
    assert!(!hub.order(&lost, &lost_steer).await.ok, "handed back again, never begun");

    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    hub.end_thread(&thread).await;
    node.stop();
}

/// A thread the hub asks for in a folder that is not on this node is not
/// made, and the turn sent right behind its making (pipelined, as the hub
/// sends them) fails with why it was not made, never only that the node has
/// no such thread. Asked again, both say the same; made at last elsewhere
/// (a folder of its own), its next turn runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_behind_a_thread_that_could_not_be_made_says_why() {
    let scratch = Scratch::new("unmade-thread");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    let missing = scratch.dir.join("not-on-this-node").to_string_lossy().into_owned();
    let create = |id: &str, folder: Option<String>| {
        HubFrame::CreateThread(CreateThread {
            id: id.to_owned(),
            thread: thread.clone(),
            title: "Made nowhere".into(),
            harness: STAND_IN.into(),
            model: None,
            folder,
            ask_before: AskBefore::Nothing,
            worktree: true,
            reads_only: false,
            moved: false,
            base: 0,
            folder_threads: Vec::new(),
        })
    };
    for attempt in 0..2 {
        let made_id = format!("create-{}-{attempt}", thread.as_str());
        assert!(hub.send(&create(&made_id, Some(missing.clone()))), "no node is connected");
        let (turn_id, turn) = hub.turn_frame(&thread, "Go on", None);
        let turned = hub.order(&turn_id, &turn).await;
        let made = hub.wait("the answer to the making", SOON, |seen| seen.applied.get(&made_id).cloned()).await;
        assert!(!made.ok, "attempt {attempt}: made in a folder not on the node");
        let why = made.error.unwrap_or_default();
        assert!(why.contains("is not on this node"), "attempt {attempt}: {why}");
        assert!(!turned.ok, "attempt {attempt}: the turn was taken");
        let said = turned.error.unwrap_or_default();
        assert!(said.contains(&why) && !said.contains("has no thread"), "attempt {attempt}: {said}");
    }
    // Made at last, in a folder of its own: its turn runs.
    let made_id = format!("create-{}-own", thread.as_str());
    let made = hub.order(&made_id, &create(&made_id, None)).await;
    assert!(made.ok, "{:?}", made.error);
    let (turn_id, turn) = hub.turn_frame(&thread, "Now go on", None);
    let turned = hub.order(&turn_id, &turn).await;
    assert!(turned.ok, "{:?}", turned.error);
    hub.turns_ended(&thread, 1, SOON).await;
    node.stop();
}

/// Why a thread was not made outlives the node's restart: the same making
/// sent again is answered from what the node noted of it, and the turn
/// behind it still says why. Archived, the thread's reason is forgotten:
/// a turn sent after says only that the node has no such thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn why_a_thread_was_not_made_outlives_a_restart_and_goes_with_its_archive() {
    let scratch = Scratch::new("unmade-restart");
    let hub = Hub::start().await;
    let knobs = [("ZERON_MOCK_DELAY_MS", "5")];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &knobs);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    let missing = scratch.dir.join("not-on-this-node").to_string_lossy().into_owned();
    let made_id = format!("create-{}", thread.as_str());
    let create = HubFrame::CreateThread(CreateThread {
        id: made_id.clone(),
        thread: thread.clone(),
        title: "Made nowhere".into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(missing),
        ask_before: AskBefore::Nothing,
        worktree: false,
        reads_only: false,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let made = hub.order(&made_id, &create).await;
    assert!(!made.ok);
    let why = made.error.unwrap_or_default();
    assert!(why.contains("is not on this node"), "{why}");

    node.stop();
    node.start_again(&knobs);
    hub.hellos(2, SOON).await;
    // The same making again, answered from the node's note, and a turn
    // right behind it.
    assert!(hub.send(&create), "no node is connected");
    let (turn_id, turn) = hub.turn_frame(&thread, "Go on", None);
    let turned = hub.order(&turn_id, &turn).await;
    assert!(!turned.ok, "the turn was taken");
    let said = turned.error.unwrap_or_default();
    assert!(said.contains(&why) && !said.contains("has no thread"), "{said}");

    // Archived: forgotten.
    let archive_id = format!("archive-{}", thread.as_str());
    let archived = hub.order(&archive_id, &HubFrame::ArchiveThread(pill_proto::wire::ArchiveThread { id: archive_id.clone(), thread: thread.clone(), remove: false })).await;
    assert!(archived.ok, "{:?}", archived.error);
    let (turn_id, turn) = hub.turn_frame(&thread, "And now", None);
    let turned = hub.order(&turn_id, &turn).await;
    assert!(!turned.ok, "the turn was taken");
    let said = turned.error.unwrap_or_default();
    assert!(said.contains("has no thread") && !said.contains(&why), "{said}");
    node.stop();
}

/// As it starts, the node reads of its threads their ids, chats and parents
/// alone (never a row's list of tools), and the whole row only of a thread
/// the engine lost: put back as the row has it, its list and effort kept.
/// A helper is never put back by the node, and a lost thread whose row is
/// not there to read is passed over without the rest being left undone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_thread_is_put_back_from_its_whole_row_read_only_then() {
    let scratch = Scratch::new("lost-whole");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Put back whole", STAND_IN).await;
    node.stop();

    // As a crash may leave it: the engine no longer has the thread's chat;
    // its row holds a large list and an effort.
    let folder = scratch.dir.join("lost-folder");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_string_lossy().into_owned();
    let lost_chat = uuid_like("lost", "whole");
    let helper_chat = uuid_like("lost", "helper");
    let mut ids = IdGen::new();
    let helper: pill_proto::ThreadId = ids.id(2);
    // A row the node lists but has none by its id (stored with a lowercase
    // id, which reads back as another): read before the thread above, it is
    // passed over and the thread is still put back.
    let gone: pill_proto::ThreadId = ids.id(3);
    let gone_stored = format!("thr_{}", gone.as_str().strip_prefix("thr_").unwrap().to_lowercase());
    assert_ne!(gone_stored, gone.as_str());
    let tools = format!(r#"[{{"name":"big","description":"{}","input_schema":{{}}}}]"#, "d".repeat(256 * 1024));
    {
        let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
        let changed = db
            .execute(
                "UPDATE threads SET chat = ?2, title = 'Put back from its whole row', tools = ?3, effort = 'high' WHERE thread = ?1",
                rusqlite::params![thread.as_str(), lost_chat, tools],
            )
            .unwrap();
        assert_eq!(changed, 1, "the node's row of the thread");
        let add = "INSERT INTO threads (thread, chat, title, harness, folder, parent, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
        db.execute(add, rusqlite::params![helper.as_str(), helper_chat, "A helper the engine makes", STAND_IN, folder, thread.as_str(), 1]).unwrap();
        db.execute(add, rusqlite::params![gone_stored, uuid_like("lost", "gone"), "Gone before it was read", STAND_IN, folder, None::<String>, 0]).unwrap();
    }
    node.start_again(&[]);
    hub.hellos(2, SOON).await;
    // The link comes up first, the lost threads put back beside it; the
    // hub's orders wait for that. One answered: all of it is done.
    hub.create("Made once all is put back", STAND_IN).await;

    // The engine makes a thread, then names it, and its list may show each a
    // moment later.
    let mut engine = EngineSocket::connect(&node).await;
    let deadline = Instant::now() + SOON;
    loop {
        let back = engine.thread_by_id(&lost_chat).await;
        if back.as_ref().is_some_and(|back| back["title"].as_str() == Some("Put back from its whole row")) {
            break;
        }
        assert!(Instant::now() < deadline, "the lost thread was not put back with its title: {back:?}\n{}", node.log_tail());
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(engine.thread_titled("A helper the engine makes").await.is_none(), "a helper is the engine's to make");
    assert!(engine.thread_titled("Gone before it was read").await.is_none(), "a thread with no row is not put back");
    let log = node.log();
    assert!(log.contains("the engine lost a thread whose row is gone"), "{}", node.log_tail());
    assert!(log.contains("the engine lost a thread: putting it back"), "{}", node.log_tail());
    {
        let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let effort: Option<String> = db.query_row("SELECT effort FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap();
        assert_eq!(effort.as_deref(), Some("high"), "the row's effort is kept");
    }
    node.stop();
}

/// HC-2A Review 1 P2-2: the real Claude Code CLI against the node's tool
/// server over Streamable HTTP, spelled as Claude Code's driver spells it
/// (`{"type":"http","url":…,"headers":{"Authorization":"Bearer …"}}`).
///
/// Its model is a stand-in ([`live_claude::model`]): a scripted Messages API
/// on loopback, so no sign-in is needed, and the CLI itself does all of the
/// tool protocol, as it would for a thread: connect, `initialize`,
/// `tools/list`, its stream of notices, and every `tools/call` its "model"
/// asks for. Between the CLI and the node a relay keeps every byte
/// ([`live_claude::relay`]), the evidence for what only a live run shows:
///
/// 1. it connects with no `Origin` header (one would be refused, 403);
/// 2. it takes the protocol version the server answers, and calls a tool;
/// 3. it opens its stream of notices after `initialized`, and takes a
///    `notifications/tools/list_changed` there: it calls a tool the thread
///    was given only after its session began;
/// 4. a call more than 5 s after the last (past the node's header wait on
///    an idle keep-alive connection) still goes through;
/// 5. a second run opens a fresh session (here with every proxy variable
///    set to a dead proxy and loopback in `NO_PROXY`, as the node gives a
///    run), and a run whose thread ends mid-run is answered errors, not
///    left hanging.
///
/// `cargo test --test node -- --ignored --nocapture live_claude_code`
/// (`claude` on the PATH, or `CLAUDE_CODE_EXECUTABLE`).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "runs the real claude CLI (on the PATH or CLAUDE_CODE_EXECUTABLE); no sign-in: its model is a stand-in"]
async fn live_claude_code_reaches_the_threads_tools_over_http() {
    use live_claude::{Step, model, relay, results, run, tool_names};
    let scratch = Scratch::new("tools-http-live-claude");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    hub.tool_gives("say_back", Outcome::Content("the hub heard {word}".into()));
    hub.tool_gives("added_later", Outcome::Content("added {word}".into()));
    let thread = hub.create_with("Claude Code reaches its tools over HTTP", STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back.")]).await;
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the turn, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let deadline = Instant::now() + SOON;
    let (at, key) = loop {
        match tool_server_of(&node, &thread) {
            Some(found) => break found,
            None if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
            None => panic!("the node made no tool server for {thread}"),
        }
    };
    let wire = relay(at.clone()).await;
    let url = format!("http://{}/mcp", wire.at);
    let called = |word: &'static str| move |seen: &Seen| seen.calls.iter().find(|call| call.arguments["word"] == word).cloned();

    // Run 1: a call; the list changes; more than 5 s later, a call of the
    // tool it was given since; then its answer.
    let first = model(vec![
        Step::call("mcp__pill__say_back", json!({ "word": "one" })),
        Step::call("mcp__pill__added_later", json!({ "word": "two" })).after(Duration::from_secs(7)),
        Step::say("done"),
    ])
    .await;
    let running = tokio::spawn(run(first.at.clone(), url.clone(), key.clone(), scratch.dir.join("claude-1"), Vec::new()));
    hub.wait("call one, at the hub", SOON, called("one")).await;
    hub.tools(&thread, vec![tool("say_back", "Gives a word back."), tool("added_later", "Was not there before.")]).await;
    let out = running.await.unwrap();
    let turns = first.turns();
    eprintln!("run 1: exit {:?}; stdout {:?}; stderr {:?}", out.status, String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    eprintln!("run 1: the model was asked {} turn(s); their tools: {:?}", turns.len(), turns.iter().map(tool_names).collect::<Vec<_>>());
    assert!(!turns.is_empty() && tool_names(&turns[0]).iter().any(|name| name == "mcp__pill__say_back"), "the CLI listed the node's tools over HTTP");
    let two = hub.wait("the call of the tool given since, at the hub", SOON, called("two")).await;
    assert_eq!(two.tool, "added_later");
    assert!(out.status.success(), "the run ended well");
    let answered = results(turns.last().unwrap());
    eprintln!("run 1: tool results: {answered:?}");
    assert!(answered.iter().any(|(text, error)| text.contains("the hub heard one") && !error));
    assert!(answered.iter().any(|(text, error)| text.contains("added two") && !error), "a call past 5 s idle, of a tool listed since: {answered:?}");
    assert!(tool_names(turns.last().unwrap()).iter().any(|name| name == "mcp__pill__added_later"), "the CLI took the list's change");

    let sent = wire.sent();
    let said = wire.said();
    let lower = sent.to_ascii_lowercase();
    eprintln!("evidence: connections {}; requests {:?}", wire.connections(), live_claude::request_lines(&sent));
    eprintln!("evidence: protocol asked {:?}, answered {:?}", live_claude::versions(&sent), live_claude::versions(&said));
    assert!(!lower.contains("\norigin:"), "the CLI sends no Origin header");
    assert!(sent.contains("GET /mcp ") && lower.contains("text/event-stream"), "the CLI opens its stream of notices");
    assert!(wire.connections() >= 2, "the CLI came back on a new connection after the idle one closed");
    assert!(said.contains("notifications/tools/list_changed"), "the list's change was said on it");
    assert!(!said.contains(" 403 ") && !said.contains(" 401 "), "nothing was refused");

    // Run 2: a fresh process opens a fresh session, every proxy variable
    // naming a dead proxy, loopback kept off it as the node keeps it.
    let initialized = sent.matches("\"method\":\"initialize\"").count();
    let second = model(vec![Step::call("mcp__pill__say_back", json!({ "word": "three" })), Step::say("done")]).await;
    let dead = "http://127.0.0.1:9";
    let proxied = vec![("HTTP_PROXY", dead), ("HTTPS_PROXY", dead), ("ALL_PROXY", dead), ("http_proxy", dead), ("https_proxy", dead), ("all_proxy", dead), ("NO_PROXY", "127.0.0.1,localhost"), ("no_proxy", "127.0.0.1,localhost")];
    let out = run(second.at.clone(), url.clone(), key.clone(), scratch.dir.join("claude-2"), proxied.into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect()).await;
    eprintln!("run 2: exit {:?}; stderr {:?}", out.status, String::from_utf8_lossy(&out.stderr));
    hub.wait("call three, at the hub", SOON, called("three")).await;
    assert!(out.status.success());
    assert!(wire.sent().matches("\"method\":\"initialize\"").count() > initialized, "a fresh session for a fresh process");

    // Run 3: the thread ends mid-run, its sessions with it: the next call
    // is answered an error, and the run ends rather than hang.
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let third = model(vec![
        Step::call("mcp__pill__say_back", json!({ "word": "four" })),
        Step::call("mcp__pill__say_back", json!({ "word": "five" })).gated(gate.clone()),
        Step::say("done"),
    ])
    .await;
    let running = tokio::spawn(run(third.at.clone(), url.clone(), key.clone(), scratch.dir.join("claude-3"), Vec::new()));
    hub.wait("call four, at the hub", SOON, called("four")).await;
    hub.end_thread(&thread).await;
    gate.notify_one();
    let out = tokio::time::timeout(Duration::from_secs(180), running).await.expect("the run ends once its thread has").unwrap();
    let turns = third.turns();
    let answered = turns.last().map(results).unwrap_or_default();
    eprintln!("run 3: exit {:?}; tool results: {answered:?}", out.status);
    assert!(answered.iter().any(|(text, _)| text.contains("the hub heard four")));
    assert!(answered.iter().any(|(_, error)| *error), "the call after the end is an error: {answered:?}");
    assert!(hub.seen(|seen| seen.calls.iter().all(|call| call.arguments["word"] != "five")), "nothing reaches the hub for an ended thread");
    node.stop();
}

/// The stand-ins [`live_claude_code_reaches_the_threads_tools_over_http`]
/// runs the real CLI between.
#[cfg(unix)]
mod live_claude {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    /// What the stand-in model answers a turn, by how many tool results
    /// the CLI has sent it so far.
    pub struct Step {
        call: Option<(String, Value)>,
        text: String,
        after: Duration,
        gate: Option<Arc<tokio::sync::Notify>>,
    }

    impl Step {
        pub fn call(tool: &str, input: Value) -> Step {
            Step { call: Some((tool.to_owned(), input)), text: String::new(), after: Duration::ZERO, gate: None }
        }
        pub fn say(text: &str) -> Step {
            Step { call: None, text: text.to_owned(), after: Duration::ZERO, gate: None }
        }
        pub fn after(mut self, after: Duration) -> Step {
            self.after = after;
            self
        }
        pub fn gated(mut self, gate: Arc<tokio::sync::Notify>) -> Step {
            self.gate = Some(gate);
            self
        }
    }

    pub struct Model {
        pub at: String,
        turns: Arc<Mutex<Vec<Value>>>,
    }

    impl Model {
        /// Every agent turn the CLI asked of it, as sent.
        pub fn turns(&self) -> Vec<Value> {
            self.turns.lock().unwrap().clone()
        }
    }

    /// A scripted Messages API on loopback: an agent turn (one offering
    /// tools) is answered the step for how many tool results it carries;
    /// anything else (a title, a check) a word.
    pub async fn model(steps: Vec<Step>) -> Model {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap().to_string();
        let turns = Arc::new(Mutex::new(Vec::new()));
        let steps = Arc::new(steps);
        let kept = turns.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                let (steps, turns) = (steps.clone(), kept.clone());
                tokio::spawn(async move {
                    let _ = answer(stream, &steps, &turns).await;
                });
            }
        });
        Model { at, turns }
    }

    async fn answer(mut stream: TcpStream, steps: &[Step], turns: &Mutex<Vec<Value>>) -> std::io::Result<()> {
        let Some((head, body)) = read_request(&mut stream).await? else { return Ok(()) };
        let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
        let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if path.contains("count_tokens") {
            return write(&mut stream, "application/json", json!({ "input_tokens": 1 }).to_string()).await;
        }
        if !path.contains("/v1/messages") {
            return write(&mut stream, "application/json", json!({ "data": [] }).to_string()).await;
        }
        let agent = request["tools"].as_array().is_some_and(|tools| tools.iter().any(|tool| tool["name"].as_str().is_some_and(|name| name == "Bash" || name.starts_with("mcp__"))));
        let step = if agent {
            turns.lock().unwrap().push(request.clone());
            steps.get(results(&request).len())
        } else {
            None
        };
        let (call, text) = match step {
            Some(step) => {
                tokio::time::sleep(step.after).await;
                if let Some(gate) = &step.gate {
                    gate.notified().await;
                }
                (step.call.clone(), step.text.clone())
            }
            None => (None, "done".to_owned()),
        };
        if request["stream"] != true {
            let content = match &call {
                Some((name, input)) => json!([{ "type": "tool_use", "id": "toolu_stand_in", "name": name, "input": input }]),
                None => json!([{ "type": "text", "text": text }]),
            };
            let stop_reason = if call.is_some() { "tool_use" } else { "end_turn" };
            let message = json!({ "id": "msg_stand_in", "type": "message", "role": "assistant", "model": "stand-in", "content": content, "stop_reason": stop_reason, "stop_sequence": null, "usage": { "input_tokens": 1, "output_tokens": 1 } });
            return write(&mut stream, "application/json", message.to_string()).await;
        }
        let id = format!("toolu_{}", uuid::Uuid::new_v4().simple());
        let mut events = vec![json!({ "type": "message_start", "message": { "id": format!("msg_{}", uuid::Uuid::new_v4().simple()), "type": "message", "role": "assistant", "model": "stand-in", "content": [], "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 1, "output_tokens": 1 } } })];
        let stop = match &call {
            Some((name, input)) => {
                events.push(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "tool_use", "id": id, "name": name, "input": {} } }));
                events.push(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": input.to_string() } }));
                "tool_use"
            }
            None => {
                events.push(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }));
                events.push(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } }));
                "end_turn"
            }
        };
        events.push(json!({ "type": "content_block_stop", "index": 0 }));
        events.push(json!({ "type": "message_delta", "delta": { "stop_reason": stop, "stop_sequence": null }, "usage": { "output_tokens": 1 } }));
        events.push(json!({ "type": "message_stop" }));
        let body: String = events.iter().map(|event| format!("event: {}\ndata: {event}\n\n", event["type"].as_str().unwrap_or_default())).collect();
        write(&mut stream, "text/event-stream", body).await
    }

    /// One HTTP request's head and body (by `content-length`, or chunked).
    async fn read_request(stream: &mut TcpStream) -> std::io::Result<Option<(String, Vec<u8>)>> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        let end = loop {
            if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break at;
            }
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                return Ok(None);
            }
            buf.extend_from_slice(&chunk[..n]);
        };
        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
        let mut rest = buf[end + 4..].to_vec();
        let header = |name: &str| head.lines().find_map(|line| line.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_owned()));
        if header("transfer-encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked")) {
            while !rest.windows(5).any(|w| w == b"0\r\n\r\n") {
                let n = stream.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                rest.extend_from_slice(&chunk[..n]);
            }
            let mut body = Vec::new();
            let mut at = 0;
            while let Some(line_end) = rest[at..].windows(2).position(|w| w == b"\r\n") {
                let size = usize::from_str_radix(String::from_utf8_lossy(&rest[at..at + line_end]).trim(), 16).unwrap_or(0);
                at += line_end + 2;
                if size == 0 || at + size > rest.len() {
                    break;
                }
                body.extend_from_slice(&rest[at..at + size]);
                at += size + 2;
            }
            return Ok(Some((head, body)));
        }
        let length: usize = header("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
        while rest.len() < length {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            rest.extend_from_slice(&chunk[..n]);
        }
        Ok(Some((head, rest)))
    }

    async fn write(stream: &mut TcpStream, kind: &str, body: String) -> std::io::Result<()> {
        let head = format!("HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(body.as_bytes()).await?;
        stream.shutdown().await
    }

    /// Every tool result a turn carries: its text, and whether it is an
    /// error.
    pub fn results(turn: &Value) -> Vec<(String, bool)> {
        let mut found = Vec::new();
        for message in turn["messages"].as_array().into_iter().flatten() {
            for block in message["content"].as_array().into_iter().flatten().filter(|block| block["type"] == "tool_result") {
                let text = match &block["content"] {
                    Value::String(text) => text.clone(),
                    Value::Array(parts) => parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
                    _ => String::new(),
                };
                found.push((text, block["is_error"] == true));
            }
        }
        found
    }

    /// The names of the tools a turn offers.
    pub fn tool_names(turn: &Value) -> Vec<String> {
        turn["tools"].as_array().into_iter().flatten().filter_map(|tool| tool["name"].as_str().map(str::to_owned)).collect()
    }

    /// A relay to `to` that keeps every byte each way.
    pub struct Relay {
        pub at: String,
        sent: Arc<Mutex<Vec<u8>>>,
        said: Arc<Mutex<Vec<u8>>>,
        connections: Arc<AtomicUsize>,
    }

    impl Relay {
        /// What the CLI sent, all of it.
        pub fn sent(&self) -> String {
            String::from_utf8_lossy(&self.sent.lock().unwrap()).into_owned()
        }
        /// What the node answered, all of it.
        pub fn said(&self) -> String {
            String::from_utf8_lossy(&self.said.lock().unwrap()).into_owned()
        }
        /// How many connections the CLI opened.
        pub fn connections(&self) -> usize {
            self.connections.load(Ordering::SeqCst)
        }
    }

    pub async fn relay(to: String) -> Relay {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap().to_string();
        let (sent, said, connections) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)));
        let kept = (sent.clone(), said.clone(), connections.clone());
        tokio::spawn(async move {
            loop {
                let Ok((client, _)) = listener.accept().await else { return };
                kept.2.fetch_add(1, Ordering::SeqCst);
                let Ok(upstream) = TcpStream::connect(&to).await else { continue };
                let (client_read, client_write) = client.into_split();
                let (upstream_read, upstream_write) = upstream.into_split();
                tokio::spawn(pipe(client_read, upstream_write, kept.0.clone()));
                tokio::spawn(pipe(upstream_read, client_write, kept.1.clone()));
            }
        });
        Relay { at, sent, said, connections }
    }

    async fn pipe(mut from: tokio::net::tcp::OwnedReadHalf, mut to: tokio::net::tcp::OwnedWriteHalf, log: Arc<Mutex<Vec<u8>>>) {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match from.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    log.lock().unwrap().extend_from_slice(&buf[..n]);
                    if to.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = to.shutdown().await;
    }

    /// The requests the CLI sent to the tool server, in order: each
    /// method and path (one may follow another's body with no line
    /// between, on a connection kept alive).
    pub fn request_lines(sent: &str) -> Vec<String> {
        let mut found: Vec<(usize, String)> = ["POST /mcp", "GET /mcp", "DELETE /mcp"]
            .iter()
            .flat_map(|method| sent.match_indices(method).map(|(at, _)| (at, sent[at..].split(" HTTP/").next().unwrap_or_default().to_owned())))
            .collect();
        found.sort();
        found.into_iter().map(|(_, line)| line).collect()
    }

    /// Every `protocolVersion` named.
    pub fn versions(text: &str) -> Vec<String> {
        text.match_indices("\"protocolVersion\":\"").map(|(at, found)| text[at + found.len()..].split('"').next().unwrap_or_default().to_owned()).collect()
    }

    /// The real CLI, one prompt, its tool servers this one alone: the
    /// node's, over HTTP, as Claude Code's driver gives it.
    pub async fn run(model: String, url: String, key: String, home: PathBuf, env: Vec<(String, String)>) -> std::process::Output {
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let config = home.join("mcp-config.json");
        std::fs::write(&config, json!({ "mcpServers": { "pill": { "type": "http", "url": url, "headers": { "Authorization": format!("Bearer {key}") } } } }).to_string()).unwrap();
        let claude = std::env::var("CLAUDE_CODE_EXECUTABLE").unwrap_or_else(|_| "claude".to_owned());
        let mut command = tokio::process::Command::new(claude);
        command
            .args(["-p", "Use the tools as asked.", "--strict-mcp-config", "--mcp-config"])
            .arg(&config)
            .args(["--allowedTools", "mcp__pill", "--model", "claude-sonnet-4-5"])
            .current_dir(&home)
            .env_remove("CLAUDECODE")
            .env_remove("ANTHROPIC_AUTH_TOKEN")
            .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
            .env("ANTHROPIC_BASE_URL", format!("http://{model}"))
            .env("ANTHROPIC_API_KEY", "sk-ant-stand-in")
            .env("ENABLE_TOOL_SEARCH", "false")
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("DISABLE_TELEMETRY", "1")
            .env("DISABLE_AUTOUPDATER", "1")
            .env("DISABLE_ERROR_REPORTING", "1")
            // A group of its own: whatever the CLI ends as it exits, it
            // never reaches the test's own.
            .process_group(0)
            .kill_on_drop(true);
        for (name, value) in env {
            command.env(name, value);
        }
        tokio::time::timeout(Duration::from_secs(240), command.output()).await.expect("the CLI ends in time").expect("the CLI starts")
    }
}

/// The rows of the node's inbox whose id begins with `prefix`: each id, and
/// how it stands (done, done well, why not).
fn inbox_rows(node: &NodeProcess, prefix: &str) -> Vec<(String, bool, bool, Option<String>)> {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut statement = db.prepare("SELECT id, done, ok, error FROM inbox WHERE substr(id, 1, length(?1)) = ?1 ORDER BY id").unwrap();
    statement.query_map([prefix], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))).unwrap().collect::<Result<_, _>>().unwrap()
}

/// itm_01MAG1TKSCJ538VP4VX1DKNATX: a call the hub was too busy for is sent
/// again as the same call, and its real answer reaches the harness though it
/// comes under the very id of the busy one (a hub that names its answers by
/// the call alone). No answer to a call is noted in the node's inbox, and
/// one with no id is given to its call and answered to nobody.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_calls_real_answer_under_the_id_of_the_busy_one_reaches_the_harness() {
    let scratch = Scratch::new("busy-same-id");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    // Far longer than the test waits: an answer passed over shows.
    hub.tools_wait(120_000).await;
    hub.tool_gives("say_back", Outcome::BusyFirst("the hub heard {word}".into()));
    hub.tool_gives("held_back", Outcome::Silent);
    let thread = hub.create_with("Calls a busy hub", STAND_IN, AskBefore::Nothing, vec![tool("say_back", "Gives a word back."), tool("held_back", "Is answered by hand.")]).await;
    // A turn that runs on: a thread at rest may call nothing.
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the turn, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let mut harness = ToolClient::start(&node, &thread).await;

    let began = harness.begin("say_back", "hello").await;
    assert_eq!(plain(&harness.outcome(began, Duration::from_secs(20)).await), Ok("the hub heard hello"));
    let call = hub.seen(|seen| {
        assert_eq!(seen.calls.len(), 2, "turned away once, then done: {:?}", seen.calls);
        assert_eq!(seen.calls[0].call, seen.calls[1].call, "the same call both times");
        seen.calls[0].call.clone()
    });
    assert_eq!(hub.calls_done(), 1);
    let id = format!("tool-result:{thread}:{call}");
    // The busy answer and the real one are both said under this id: the
    // answer to an order sent behind them, so neither is still to come.
    hub.tools_wait(120_000).await;
    let applied = hub.wait("what the answer came to", SOON, |seen| seen.applied.get(&id).cloned()).await;
    assert!(applied.ok, "{applied:?}");

    // The same answer once more: nothing waits for it, and it is said so
    // rather than answered from what was noted.
    hub.forget_applied(&id);
    let again = HubFrame::ToolResult(pill_proto::wire::ToolResult { id: id.clone(), call, thread: thread.clone(), content: "again".into(), error: None, images: Vec::new() });
    let applied = hub.order(&id, &again).await;
    assert!(!applied.ok && applied.error.as_deref().unwrap_or_default().contains("nothing waits"), "{applied:?}");

    // An answer with no id: given to its call, and nothing said under "".
    let began = harness.begin("held_back", "x").await;
    let call = hub.wait("the call, at the hub", SOON, |seen| seen.calls.iter().find(|call| call.tool == "held_back").map(|call| call.call.clone())).await;
    assert!(hub.send(&HubFrame::ToolResult(pill_proto::wire::ToolResult { id: String::new(), call, thread: thread.clone(), content: "by hand".into(), error: None, images: Vec::new() })));
    assert_eq!(plain(&harness.outcome(began, Duration::from_secs(20)).await), Ok("by hand"));
    // The answer to an order sent behind it: all said before it has come.
    hub.tools_wait(120_000).await;
    hub.seen(|seen| assert!(!seen.applied.contains_key(""), "{:?}", seen.applied));

    let noted = inbox_rows(&node, "");
    assert!(!noted.is_empty(), "the orders are noted still");
    assert!(noted.iter().all(|(id, ..)| !id.is_empty() && !id.starts_with("tool-result:")), "{noted:?}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// The hub's answer to a call never waits behind the orders: with one of
/// them stuck on the node's file, the answer sent after it reaches the
/// harness while that order still waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_calls_answer_never_waits_behind_a_slow_order() {
    let scratch = Scratch::new("answer-past-orders");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    hub.tools_wait(120_000).await;
    hub.tool_gives("held_back", Outcome::Silent);
    let thread = hub.create_with("Waits on the hub", STAND_IN, AskBefore::Nothing, vec![tool("held_back", "Is answered by hand.")]).await;
    // A turn that runs on: a thread at rest may call nothing.
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the turn, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let mut harness = ToolClient::start(&node, &thread).await;
    let began = harness.begin("held_back", "x").await;
    let call = hub.wait("the call, at the hub", SOON, |seen| seen.calls.first().map(|call| call.call.clone())).await;

    // The node's file held by another writer: an order, noted in the inbox
    // before it is done, waits for it (up to the store's five seconds).
    let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let slow = HubFrame::Source(pill_proto::wire::SourceOrder {
        id: "slow-order".into(),
        folder: scratch.dir.join("no-such-source").to_string_lossy().into_owned(),
        format: pill_proto::wire::SourceFormat::Harness { harness: STAND_IN.into() },
        remove: true,
        again: None,
    });
    assert!(hub.send(&slow));
    assert!(hub.send(&HubFrame::ToolResult(pill_proto::wire::ToolResult { id: "by-hand".into(), call, thread: thread.clone(), content: "by hand".into(), error: None, images: Vec::new() })));
    let answered = harness.outcome(began, Duration::from_secs(4)).await;
    let waits = hub.seen(|seen| !seen.applied.contains_key("slow-order"));
    db.execute_batch("ROLLBACK").unwrap();
    assert_eq!(plain(&answered), Ok("by hand"));
    assert!(waits, "the order was still waiting as the answer came");
    let applied = hub.wait("the slow order, done", SOON, |seen| seen.applied.get("slow-order").cloned()).await;
    assert!(applied.ok, "{applied:?}");
    node.stop();
}

/// The hub's answer to a call reaches the harness on a node that is stopping
/// too, and is said to be taken; the node then exits clean. A job that holds
/// on past its SIGTERM keeps the stop at its jobs, before the engine's, and
/// an update refused as stopping shows the node takes no more orders before
/// the answer is sent.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_calls_answer_reaches_the_harness_while_the_node_is_stopping() {
    let scratch = Scratch::new("answer-into-stop");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    hub.hellos(1, SOON).await;
    hub.tools_wait(120_000).await;
    hub.tool_gives("held_back", Outcome::Silent);
    let thread = hub.create_with("Waits into a stop", STAND_IN, AskBefore::Nothing, vec![tool("held_back", "Is answered by hand.")]).await;
    // A turn that runs on: a thread at rest may call nothing.
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the turn, running", SOON, |seen| (kinds(seen.list(&thread)).last().map(String::as_str) == Some("action:Running")).then_some(())).await;
    let mut harness = ToolClient::start(&node, &thread).await;

    // The job says so once it ignores SIGTERM, and what it starts does too.
    let job: pill_proto::JobId = IdGen::new().id(now_ms());
    assert!(hub.send(&HubFrame::RunJob(pill_proto::wire::RunJob {
        job: job.clone(),
        thread: thread.clone(),
        command: "trap '' TERM; echo holding; while :; do sleep 1; done".into(),
        isolated: false,
        env: Default::default(),
        folder: None,
        remote: false,
    })));
    hub.wait("the job, holding on", SOON, |seen| {
        seen.job_out.iter().any(|out| out.job == job && matches!(&out.out, pill_proto::wire::JobOutKind::Printed { text, .. } if text.contains("holding"))).then_some(())
    })
    .await;

    let began = harness.begin("held_back", "x").await;
    let call = hub.wait("the call, at the hub", SOON, |seen| seen.calls.first().map(|call| call.call.clone())).await;

    let stop = HubFrame::StopNode(pill_proto::wire::StopNode { id: "stop-1".into(), reason: "the hub is asked to run with no node".into() });
    assert!(hub.order("stop-1", &stop).await.ok);
    let update = HubFrame::Update(pill_proto::fleet::UpdateOrder {
        id: "into-the-stop".into(),
        version: "9.9.9".into(),
        manifest: String::new(),
        signatures: Vec::new(),
        artifact: "a".into(),
        artifact_url: "/fleet/artifact/a".into(),
        allow_downgrade: false,
    });
    assert!(hub.send(&update));
    let refused = hub.wait("the update refused", SOON, |seen| seen.updates.iter().find(|report| report.id == "into-the-stop").cloned()).await;
    assert_eq!(refused.code, Some(pill_proto::fleet::FailureCode::Busy), "{refused:?}");
    assert!(refused.error.as_deref().is_some_and(|error| error.contains("the node is stopping")), "{refused:?}");

    // The node is stopping, and the call still waits: its answer comes now.
    let id = format!("tool-result:{thread}:{call}");
    let answer = HubFrame::ToolResult(pill_proto::wire::ToolResult { id: id.clone(), call, thread: thread.clone(), content: "by hand".into(), error: None, images: Vec::new() });
    let applied = hub.order(&id, &answer).await;
    assert!(applied.ok, "{applied:?}");
    assert_eq!(plain(&harness.outcome(began, Duration::from_secs(20)).await), Ok("by hand"));

    assert_eq!(node.exited(Duration::from_secs(30)), Some(0), "a clean stop: {}", node.log_tail());
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
}

/// An answer to a call that a node from before noted in its inbox and never
/// finished is closed at start: not given again, and nothing said of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unfinished_answer_from_before_is_closed_at_start_and_not_given_again() {
    let scratch = Scratch::new("answer-left");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Called a tool", STAND_IN).await;
    node.stop();
    let id = format!("tool-result:{thread}:left");
    {
        let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
        let left = HubFrame::ToolResult(pill_proto::wire::ToolResult { id: id.clone(), call: "left".into(), thread: thread.clone(), content: "left".into(), error: None, images: Vec::new() });
        db.execute("INSERT INTO inbox (id, frame, at) VALUES (?1, ?2, 1)", rusqlite::params![id, serde_json::to_string(&left).unwrap()]).unwrap();
    }
    node.start_again(&[]);
    hub.hellos(2, SOON).await;
    // Given again it would be noted as failed: nothing waits for it.
    until("the row closed", SOON, || inbox_rows(&node, &id) == [(id.clone(), true, true, None)]).await;
    hub.tools_wait(30_000).await;
    hub.seen(|seen| assert!(!seen.applied.contains_key(&id), "{:?}", seen.applied));
    node.stop();
}
