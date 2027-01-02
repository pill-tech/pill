//! The hub with a real node.
//!
//! Each test starts the hub's program on a workspace of its own, pairs a
//! node, starts the node's program against it with the engine's stand-in
//! agent, and drives everything through the command socket. No model is
//! asked anything.
//!
//! The node is a workspace of its own and is not built here: these tests
//! are skipped unless they are asked for, with the node's program in
//! `PILL_NODE_BIN`. `scripts/ci/real-node-tests.sh` builds it and runs them
//! all, as CI does.

use crate::common;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::transcript::EntryBody;
use pill_proto::wire::TurnOutcome;
use serde_json::{json, Value};

/// A hub, a node paired with it and welcomed, and a client that speaks as
/// the workspace's owner. What is started last is stopped first.
struct World {
    client: Client,
    node: NodeProcess,
    hub: HubProcess,
    _scratch: Scratch,
}

fn connected(client: &mut Client, node: &str, welcomes: u64) {
    wait("the node, welcomed", SOON, || {
        let nodes = client.get("nodes", json!({}));
        nodes["nodes"]
            .as_array()?
            .iter()
            .find(|row| row["id"] == node && row["connected"] == true && row["welcomes"].as_u64() >= Some(welcomes))
            .map(|_| ())
    });
}

fn world(name: &str, hub_env: &[(&str, &str)], node_env: &[(&str, &str)]) -> World {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, hub_env);
    let (id, key) = hub.pair("the machine");
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), &id, &key, node_env);
    let mut client = hub.client();
    client.harness(STAND_IN);
    // The node's own word first, however long a loaded machine takes;
    // then the hub has it at once.
    node.ready(0);
    connected(&mut client, &id, 1);
    World { client, node, hub, _scratch: scratch }
}

/// A project whose Hive asks nothing before it acts: a member's choice,
/// made once for a test's workspace. A role says `escalated` unless set,
/// and a thread with no role is held to the same.
fn asks_nothing(client: &mut Client) -> String {
    const NAME: &str = "Asks nothing first";
    let projects = client.get("rows", json!({ "kind": "project" }));
    let known = projects.as_array().and_then(|rows| rows.iter().find(|row| row["row"]["name"] == NAME)).map(|row| row["row"]["id"].clone());
    match known.as_ref().and_then(Value::as_str) {
        Some(id) => id.to_owned(),
        None => client.project_with(NAME, json!({ "harness": STAND_IN, "asks_first": "nothing", "at_once": 100 })).0,
    }
}

/// A thread in the project given, or else in one whose Hive asks nothing
/// first.
fn new_thread(client: &mut Client, title: &str, more: Value) -> String {
    let mut args = json!({ "title": title, "harness": STAND_IN });
    for (name, value) in more.as_object().cloned().unwrap_or_default() {
        args[name] = value;
    }
    if args.get("project").is_none() {
        args["project"] = json!(asks_nothing(client));
    }
    client.created("thread.create", args)
}

fn send(client: &mut Client, thread: &str, text: &str) {
    client.done("thread.send", json!({ "thread": thread, "text": text }));
}

/// Waits until the last piece of a thread's list is an action that runs.
fn working(client: &mut Client, thread: &str, at_least: usize) {
    wait("the agent's command, running", SOON, || {
        let lines = joined(&client.list(thread));
        (lines.len() >= at_least && lines.last().is_some_and(|line| line.starts_with("action:") && line.ends_with(":Running"))).then_some(())
    });
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_message_becomes_a_turn_and_every_piece_is_kept_in_order() {
    let mut w = world("turn", &[], &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_REPEAT", "3")]);
    let (project, _) = w.client.project_with("Does the work", json!({ "harness": STAND_IN, "asks_first": "nothing", "text": "Say what you did and what you did not check." }));

    // Through the hub's own subcommand, as a person at a terminal would.
    let made = w.hub.cli(&["cmd", "thread.create", &json!({ "title": "", "project": project }).to_string()]);
    assert_eq!(made["ok"], true, "{made}");
    let thread = made["result"]["output"]["row"]["id"].as_str().unwrap().to_owned();
    let sent = w.hub.cli(&["cmd", "thread.send", &json!({ "thread": thread, "text": "Count the files in this folder" }).to_string()]);
    assert_eq!(sent["ok"], true, "{sent}");

    let hub = w.client.at_rest(&thread, 0, SOON);
    let list = w.client.list(&thread);
    assert_whole(&list);
    let lines = joined(&list);
    eprintln!("the turn: {} pieces, {} blocks", list.len(), lines.len());
    assert_eq!(messages(&list), ["Count the files in this folder"], "the member's message is in the list once");
    assert_eq!(lines.iter().filter(|line| *line == "started").count(), 1, "{lines:?}");
    assert_eq!(lines.last().map(String::as_str), Some("ended:Completed"), "{lines:?}");
    assert!(lines.iter().any(|line| line.starts_with("text:")), "the agent answered: {lines:?}");
    match &list.iter().find(|piece| matches!(piece.entry, Some(EntryBody::Message { .. }))).unwrap().entry {
        Some(EntryBody::Message { from, .. }) => {
            assert_eq!(serde_json::to_value(from).unwrap(), json!({ "kind": "member", "member": w.hub.owner }));
        }
        _ => unreachable!(),
    }

    // The thread's row shows the turn's start, its last line and its end.
    let (row, _) = w.client.thread(&thread);
    let start = list.iter().find(|piece| matches!(piece.turn, Some(pill_proto::wire::TurnMark::Started { .. }))).unwrap().seq;
    assert_eq!(hub["started_seq"], start);
    assert_eq!(hub["ended_seq"], list.len() as u64, "the end mark is the last piece");
    assert_eq!(hub["outcome"], "completed");
    assert_eq!(row["state"], "warm");
    assert_eq!(row["last_seq"], list.len() as u64);
    assert_eq!(row["last_at"], list.last().unwrap().at);
    let last_line = row["last_line"].as_str().unwrap();
    assert!(!last_line.is_empty());
    let said: String = lines.iter().filter_map(|line| line.strip_prefix("text:")).collect::<Vec<_>>().join("\n");
    assert!(said.contains(last_line), "the last line, {last_line:?}, is a line of what the agent said");
    none_queued(&mut w.client, &thread);
    assert_eq!(row["title"], "Count the files in this folder", "a thread given no title is named from its first message");
    assert!(row["node"].is_string(), "the row says which node holds it");

    // The record's history has the turn's start and its end, once each.
    let events = w.client.events();
    assert_eq!(events_of(&events, "thread.turn_started", &thread).len(), 1);
    assert_eq!(events_of(&events, "thread.turn_ended", &thread).len(), 1);
    assert_eq!(events_of(&events, "thread.queued_sent", &thread).len(), 1);
    // The record names the turn: where it ran, and how it ended.
    let running = events_of(&events, "thread.turn_running", &thread);
    assert_eq!(running.len(), 1, "where the turn runs is written once");
    let turn_id = running[0]["detail"]["turn"].as_str().expect("the turn's id").to_owned();
    assert_eq!(running[0]["detail"]["node"], row["node"]);
    assert_eq!(running[0]["detail"]["harness"], STAND_IN);
    let ended = events_of(&events, "thread.turn_ended", &thread)[0];
    assert_eq!((&ended["detail"]["turn"], &ended["detail"]["how"]), (&json!(turn_id), &json!("completed")), "{ended}");
    assert_eq!((&row["last_turn"]["turn"], &row["last_turn"]["how"]), (&json!(turn_id), &json!("completed")), "{row}");
    assert!(row["turn"].is_null(), "between turns the row names no turn: {row}");
    for progress in events_of(&events, "thread.progress", &thread) {
        assert_eq!(progress["detail"]["turn"], turn_id.as_str(), "progress is the turn's own");
    }

    // The token the node was given for the turn is its harness's key for
    // model requests, a lease of the thread's own: on the hub's socket it
    // speaks for nobody. A harness acts through its node's tools
    // (`a_harness_calls_the_hubs_tools_through_its_node_...`).
    let token = kept_token(&w.node, &thread).expect("the node holds the thread's token");
    let mut holder = Client::connect(&w.hub.socket(), json!({ "kind": "thread", "token": token }));
    let refused = holder.cmd("notice.post", json!({ "text": "Said with a model key." })).expect_err("a model key is no caller of the hub's");
    assert!(refused["error"].as_str().is_some_and(|why| why.contains("that token is no running thread's")), "{refused}");
    assert!(notices_from(&mut w.client, &thread).is_empty(), "and nothing was done");

    // A second message is a second turn in the same thread.
    send(&mut w.client, &thread, "And say it once more");
    w.client.at_rest(&thread, list.len() as u64, SOON);
    let list = w.client.list(&thread);
    assert_whole(&list);
    assert_eq!(messages(&list), ["Count the files in this folder", "And say it once more"]);
    assert_eq!(outcomes(&list), [TurnOutcome::Completed, TurnOutcome::Completed]);
    let status = w.hub.cli(&["get", "status"]);
    assert_eq!(status["result"]["transcripts"]["written"], list.len() as u64, "{status}");
    assert_eq!(status["result"]["transcripts"]["gaps"], 0);
    w.node.stop();
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_hub_killed_mid_turn_loses_nothing_and_records_the_end() {
    // About six seconds of one turn.
    let mut w = world("hub-killed", &[], &[("ZERON_MOCK_DELAY_MS", "40"), ("ZERON_MOCK_REPEAT", "20")]);

    // The same turn with nothing killed, to compare with.
    let uncut_thread = new_thread(&mut w.client, "Never cut", json!({}));
    send(&mut w.client, &uncut_thread, "Tell me the same thing");
    w.client.at_rest(&uncut_thread, 0, SOON);
    let uncut = w.client.list(&uncut_thread);
    assert_whole(&uncut);

    let thread = new_thread(&mut w.client, "Its hub is killed", json!({}));
    send(&mut w.client, &thread, "Tell me the same thing");
    wait("the first pieces", SOON, || (w.client.list(&thread).len() >= 20).then_some(()));
    let (row, hub) = w.client.thread(&thread);
    assert_eq!((&row["state"], &hub["turn_open"]), (&json!("running"), &json!(true)), "the turn must be running when the hub dies");
    let held = w.client.list(&thread);

    w.hub.kill();
    // The turn goes on with no hub.
    std::thread::sleep(Duration::from_millis(1500));
    let killed = Instant::now();
    w.hub.start_again();
    let hub = w.client.at_rest(&thread, 0, SOON);
    eprintln!("the turn's end was recorded {:?} after the hub was started again", killed.elapsed());

    let cut = w.client.list(&thread);
    assert_whole(&cut);
    assert_eq!(cut[..held.len()], held[..], "what the hub held before it was killed did not change");
    assert!(cut.len() > held.len() + 10, "pieces made while the hub was away arrived: {} then {}", held.len(), cut.len());
    // Nothing lost and nothing twice: block for block, the turn reads the
    // same as the one whose hub was never killed.
    assert_eq!(joined(&cut), joined(&uncut));
    assert_eq!(hub["outcome"], "completed");
    assert_eq!(hub["ended_seq"], cut.len() as u64);
    let events = w.client.events();
    assert_eq!(events_of(&events, "thread.turn_started", &thread).len(), 1);
    assert_eq!(events_of(&events, "thread.turn_ended", &thread).len(), 1, "the turn's end is recorded, once");
    none_queued(&mut w.client, &thread);

    // The thread takes another turn after all that.
    send(&mut w.client, &thread, "Tell me once more");
    w.client.at_rest(&thread, cut.len() as u64, SOON);
    let list = w.client.list(&thread);
    assert_whole(&list);
    assert_eq!(messages(&list), ["Tell me the same thing", "Tell me once more"]);
    w.node.stop();
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_node_killed_mid_turn_comes_back_and_the_turn_is_cut_short() {
    let scratch_pids = Scratch::new("node-killed-pids");
    let mut w = world(
        "node-killed",
        &[],
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600"), ("ZERON_MOCK_PID_DIR", scratch_pids.dir.to_str().unwrap())],
    );
    let thread = new_thread(&mut w.client, "Its node is killed", json!({}));
    send(&mut w.client, &thread, "Start the long work");
    working(&mut w.client, &thread, 4);
    let before = w.client.list(&thread);
    // Long enough for the engine to have written the thread down.
    std::thread::sleep(Duration::from_millis(2500));

    w.node.kill();
    let (row, _) = w.client.thread(&thread);
    assert_eq!(row["state"], "running", "a node that has only just gone away has failed nothing");
    // The node starts again in the same folder. The stand-in agent now
    // replies and ends, so a turn can finish.
    let killed = Instant::now();
    w.node.start_again(&[("ZERON_MOCK_DELAY_MS", "5")]);

    // The turn the crash cut is closed in the list as cut short, and the
    // record is told it ended.
    let hub = w.client.at_rest(&thread, 0, SOON);
    eprintln!("the cut turn was closed {:?} after the node was started again", killed.elapsed());
    let list = w.client.list(&thread);
    assert_whole(&list);
    assert_eq!(list[..before.len()], before[..], "what the hub held before the crash did not change");
    assert_eq!(outcomes(&list).first(), Some(&TurnOutcome::Interrupted), "the turn is said to have been cut short");
    assert!(hub["outcome"] == "interrupted" || outcomes(&list).len() > 1, "{hub}");

    // The thread is back: it takes a new turn, and its list goes on with
    // no gap.
    std::thread::sleep(Duration::from_secs(3));
    let rested = w.client.at_rest(&thread, 0, SOON);
    send(&mut w.client, &thread, "Are you there");
    let hub = w.client.at_rest(&thread, rested["ended_seq"].as_u64().unwrap(), SOON);
    assert_eq!(hub["outcome"], "completed");
    let list = w.client.list(&thread);
    assert_whole(&list);
    let texts = messages(&list);
    // The cut turn was taken up again with one message to carry on; what
    // it was told was not sent again.
    assert_eq!(texts.iter().filter(|text| *text == "Start the long work").count(), 1, "{texts:?}");
    assert_eq!(texts.iter().filter(|text| text.contains("Continue where you left off")).count(), 1, "{texts:?}");
    assert_eq!(texts.iter().filter(|text| *text == "Are you there").count(), 1, "{texts:?}");
    let events = w.client.events();
    let (started, ended) = (events_of(&events, "thread.turn_started", &thread).len(), events_of(&events, "thread.turn_ended", &thread).len());
    assert_eq!(started, ended, "every turn the record started, it was told the end of");
    assert_eq!(ended, outcomes(&list).len(), "one end in the record for each end in the list");
    eprintln!("after the crash: {:?}", &joined(&list)[joined(&before).len().saturating_sub(1)..]);
    w.node.stop();
}

/// The node's own place runs `at_once` threads at once from now on.
fn room_on_its_place(w: &mut World, at_once: u32) {
    let node = w.node.id.clone();
    let places = w.client.get("rows", json!({ "kind": "place" }));
    let place = places
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["node"] == node.as_str()))
        .and_then(|row| row["row"]["id"].as_str())
        .unwrap_or_else(|| panic!("no place for the node {node}: {places}"))
        .to_owned();
    w.client.done("place.update", json!({ "place": place, "at_once": at_once }));
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn fifty_threads_on_a_place_of_ten_run_ten_at_a_time_in_queue_order() {
    const THREADS: usize = 50;
    const AT_ONCE: usize = 10;
    let mut w = world("fifty", &[], &[("ZERON_MOCK_DELAY_MS", "60"), ("ZERON_MOCK_REPEAT", "2")]);
    // The member's threads in a project are discussions with its Hive, and
    // a turn a member starts there takes none of Hive's room: what holds
    // them back is the machine's place, made ten here.
    room_on_its_place(&mut w, AT_ONCE as u32);
    let (project, _) = w.client.project_with("Ten at once", json!({ "harness": STAND_IN, "asks_first": "nothing" }));
    let threads: Vec<String> = (0..THREADS).map(|n| new_thread(&mut w.client, &format!("Number {n}"), json!({ "project": project }))).collect();
    let began = Instant::now();
    for thread in &threads {
        send(&mut w.client, thread, "Say a few words");
    }
    eprintln!("{THREADS} messages sent in {:?}", began.elapsed());

    // While they run: never more than ten at once, by the record's rows and
    // by what the nodes show.
    let mut most_rows = 0;
    let mut most_open = 0;
    wait("all fifty at rest", Duration::from_secs(180), || {
        let rows = w.client.get("rows", json!({ "kind": "thread" }));
        let rows = rows.as_array().unwrap();
        let running = rows.iter().filter(|row| row["row"]["state"] == "running").count();
        most_rows = most_rows.max(running);
        let mut open = 0;
        let mut rested = 0;
        for thread in &threads {
            let (row, hub) = w.client.thread(thread);
            open += (hub["turn_open"] == true) as usize;
            rested += (row["state"] == "warm" && hub["ended_seq"].as_u64() > Some(0)) as usize;
        }
        most_open = most_open.max(open);
        assert!(running <= AT_ONCE && open <= AT_ONCE, "{running} rows running and {open} turns open at once");
        (rested == THREADS).then_some(())
    });
    eprintln!("all {THREADS} done in {:?}; at most {most_rows} rows running and {most_open} turns open at once", began.elapsed());

    // From the record's own history: never more than ten, ten at some
    // point, every turn ended, and the ones that waited started in the
    // order they entered the queue.
    let events = w.client.events();
    // Every thread's turns count against the place, a project's setup
    // discussion's among them: its first turn may start before the helper
    // that made the project removes it, and a thread removed as it runs is
    // said to be removed, never that its turn ended.
    let (mut running, mut most, mut starts, mut ends) = (HashSet::new(), 0, Vec::new(), 0);
    let mut entered: Vec<String> = Vec::new();
    for event in &events {
        let id = event["row"]["id"].as_str().unwrap_or_default();
        let ours = threads.iter().any(|thread| thread == id);
        match event["kind"].as_str().unwrap_or_default() {
            "thread.turn_started" => {
                running.insert(id);
                most = most.max(running.len());
                if ours {
                    starts.push(id.to_owned());
                }
            }
            "thread.turn_ended" => {
                running.remove(id);
                ends += ours as usize;
            }
            "thread.removed" => {
                running.remove(id);
            }
            "queue.entered" => entered.push(event["detail"]["who"]["thread"].as_str().unwrap().to_owned()),
            _ => {}
        }
    }
    assert_eq!(most, AT_ONCE, "the place ran as many as it may, and never more");
    assert_eq!((starts.len(), ends), (THREADS, THREADS), "all fifty ran and ended");
    assert_eq!(entered.len(), THREADS - AT_ONCE, "the forty that found no room waited in the queue");
    assert_eq!(entered, threads[AT_ONCE..], "they entered the queue in the order they were sent");
    let waited: Vec<String> = starts.iter().filter(|thread| entered.contains(thread)).cloned().collect();
    assert_eq!(waited, entered, "and started in queue order");
    for thread in &threads {
        let list = w.client.list(thread);
        assert_whole(&list);
        assert_eq!(outcomes(&list), [TurnOutcome::Completed]);
    }
    w.node.stop();
}

/// Waits until no message is queued for a thread at rest. The hub takes a
/// turn's message off the queue on its node's word that it has it, which a
/// short turn's end may be recorded ahead of: until then the row is at rest
/// with the message still listed. (It is not run again: the hub takes off
/// what a node was handed before it starts another turn.)
fn none_queued(client: &mut Client, thread: &str) {
    wait("the thread's queue, empty", SOON, || client.thread(thread).0["queued"].as_array().unwrap().is_empty().then_some(()));
}

/// Ends every `sleep <secs>` a node's stand-in agents run now: a command of
/// theirs returns. (`ZERON_MOCK_PID_DIR` cannot say which is whose here: its
/// files are named for a runtime's first words, and the hub's own come first
/// in every thread's.)
#[cfg(unix)]
fn end_sleeps(mark: &str, secs: &str) {
    let wanted = format!("sleep\0{secs}\0");
    for pid in marked(mark) {
        if std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| line == wanted.as_bytes()) {
            // SAFETY: a plain signal to a process this test's node started.
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
    }
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_queued_message_a_steer_and_an_interrupt_reach_their_turn() {
    // The stand-in agent's command runs until this test ends it, so what is
    // said of a turn as it runs holds however slow the machine is. (Its
    // background process is a `sleep 600`: 599 is the command alone.)
    const COMMAND_SECS: &str = "599";
    let mut w = world("steer", &[], &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", COMMAND_SECS)]);
    let thread = new_thread(&mut w.client, "Steered", json!({}));
    send(&mut w.client, &thread, "Start the long work");
    working(&mut w.client, &thread, 4);

    // A message sent while the turn runs waits in the thread's queue.
    send(&mut w.client, &thread, "And then this");
    std::thread::sleep(Duration::from_millis(500));
    let (row, hub) = w.client.thread(&thread);
    assert_eq!(row["state"], "running");
    assert_eq!(row["queued"].as_array().unwrap().len(), 1, "it waits: {row}");
    assert_eq!(hub["turn_open"], true);
    assert_eq!(messages(&w.client.list(&thread)), ["Start the long work"]);

    // A steer goes into the turn that is running, and does not stop what
    // the turn is doing: the node holds it until the command has returned,
    // and the hub shows that it is held. The list has it from the start, in
    // its place below the command. The node says the one and the other
    // apart, so either may reach the hub first.
    w.client.done("thread.steer", json!({ "thread": thread, "text": "Now say this instead" }));
    wait("word that the steer is held", SOON, || (w.client.thread(&thread).1["held"].as_array().map(Vec::len) == Some(1)).then_some(()));
    wait("the held steer, in the list", SOON, || (messages(&w.client.list(&thread)) == ["Start the long work", "Now say this instead"]).then_some(()));
    let lines = joined(&w.client.list(&thread));
    let [.., command, steer] = &lines[..] else { panic!("{lines:?}") };
    assert!(command.starts_with("action:") && command.ends_with(":Running"), "the command runs on: {lines:?}");
    assert_eq!(steer, "message:Now say this instead", "and the agent has not answered it: {lines:?}");
    let (_, hub) = w.client.thread(&thread);
    assert_eq!((hub["held"].as_array().map(Vec::len), &hub["turn_open"]), (Some(1), &json!(true)), "still held, in the same turn: {hub}");
    // The command returns, the steer is given, and the stand-in agent
    // answers with the words it heard.
    wait("the answer to the steer", SOON, || {
        #[cfg(unix)]
        end_sleeps(&w.node.mark(), COMMAND_SECS);
        joined(&w.client.list(&thread)).iter().any(|line| line.starts_with("text:") && line.contains("Now say this instead")).then_some(())
    });

    // When that turn ends, the message that waited is sent, in its own turn.
    wait("the queued message, answered", SOON, || {
        let lines = joined(&w.client.list(&thread));
        let asked = lines.iter().position(|line| line == "message:And then this")?;
        lines[asked..].iter().any(|line| line.starts_with("ended:")).then_some(())
    });
    // The list has a turn's end before the record does: at rest is after the
    // queued message's own turn, never after the steered one before it.
    let list = w.client.list(&thread);
    let asked = list.iter().find(|piece| matches!(&piece.entry, Some(EntryBody::Message { text, .. }) if text == "And then this")).expect("the queued message").seq;
    let rested = w.client.at_rest(&thread, asked, SOON);
    assert_eq!(w.client.thread(&thread).1["held"], json!([]), "nothing is held any more");
    let list = w.client.list(&thread);
    assert_whole(&list);
    let lines = joined(&list);
    assert_eq!(messages(&list), ["Start the long work", "Now say this instead", "And then this"], "{lines:?}");
    let steer = lines.iter().position(|line| line == "message:Now say this instead").unwrap();
    let queued = lines.iter().position(|line| line == "message:And then this").unwrap();
    assert!(lines[steer..queued].iter().any(|line| line.starts_with("ended:")), "the queued message came after the steered turn's end: {lines:?}");
    none_queued(&mut w.client, &thread);

    // A steer for a thread with no running turn is refused.
    let late = w.client.cmd("thread.steer", json!({ "thread": thread, "text": "Too late" }));
    assert!(late.is_err_and(|refused| refused["error"].as_str().unwrap().contains("no turn is running")));

    // An interrupt ends a running turn, and the thread can take another.
    send(&mut w.client, &thread, "Start the long work again");
    wait("the long work, again", SOON, || {
        let lines = joined(&w.client.list(&thread));
        let asked = lines.iter().position(|line| line == "message:Start the long work again")?;
        lines[asked..].last().is_some_and(|line| line.starts_with("action:") && line.ends_with(":Running")).then_some(())
    });
    w.client.done("thread.interrupt", json!({ "thread": thread }));
    let hub = w.client.at_rest(&thread, rested["ended_seq"].as_u64().unwrap(), SOON);
    assert_eq!(hub["outcome"], "interrupted", "a turn that was stopped did not complete");
    send(&mut w.client, &thread, "Are you there");
    let hub = w.client.at_rest(&thread, hub["ended_seq"].as_u64().unwrap(), SOON);
    assert_eq!(hub["outcome"], "completed");
    let list = w.client.list(&thread);
    assert_whole(&list);
    assert_eq!(messages(&list), ["Start the long work", "Now say this instead", "And then this", "Start the long work again", "Are you there"], "each message was given once");
    let events = w.client.events();
    assert_eq!(events_of(&events, "thread.turn_started", &thread).len(), events_of(&events, "thread.turn_ended", &thread).len());

    // Ending a thread ends its processes on the node.
    // (Found by their environments in `/proc`.)
    #[cfg(unix)]
    assert!(!marked(&w.node.mark()).is_empty(), "the agent's background process is still running");
    w.client.done("thread.archive", json!({ "thread": thread }));
    #[cfg(unix)]
    wait("the thread's processes, ended", SOON, || marked(&w.node.mark()).is_empty().then_some(()));
    w.node.stop();
}

/// A small chat model, for `PILL_HUB_DECIDE_CHAT`, that judges every quiet
/// turn it is asked about stuck: an OpenAI-style `/chat/completions` over
/// plain HTTP on this machine. What the hub is to give it to name it.
fn a_model_that_judges_stuck() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port for the stand-in model");
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || judge_stuck(stream));
        }
    });
    json!({ "base_url": format!("http://{addr}/v1"), "model": "judges-stuck", "key_ref": "the-chat-key" }).to_string()
}

/// One request to the stand-in model, read whole and answered: stuck.
fn judge_stuck(mut stream: std::net::TcpStream) {
    use std::io::{BufRead, Read, Write};
    let Ok(read) = stream.try_clone() else { return };
    let mut reader = std::io::BufReader::new(read);
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    let answer = json!({ "choices": [{ "message": { "role": "assistant", "content": "{\"stuck\": 1.0}" } }] }).to_string();
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_quiet_turn_is_nudged_once_and_then_its_item_is_stuck() {
    // The stand-in agent waits on a command that prints nothing, and a
    // message that reaches it waits for that command. Silence alone never
    // hands a turn's work on: a model judges it stuck, here one that always
    // does.
    let judge = a_model_that_judges_stuck();
    let mut w = world(
        "quiet",
        &[("PILL_HUB_QUIET_AFTER_MS", "1500"), ("PILL_HUB_DECIDE_CHAT", &judge)],
        &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600"), ("ZERON_MOCK_STEER_WAITS", "1")],
    );
    w.client.get("secret", json!({ "name": "the-chat-key", "value": "a key for the stand-in model" }));
    let thread = new_thread(&mut w.client, "Goes quiet", json!({}));
    let filed = w.client.done("item.file", json!({ "thread": thread, "title": "The long work", "claim": { "thread": thread, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    let claimed = |client: &mut Client| client.get("row", json!({ "kind": "item", "id": item }))["row"]["claim"].clone();
    assert_eq!(claimed(&mut w.client)["thread"], thread.as_str());

    send(&mut w.client, &thread, "Start the long work");
    // The node says the turn is quiet. The hub nudges it, and that is all.
    let turn = wait("the nudge", SOON, || {
        let (_, hub) = w.client.thread(&thread);
        let turn = hub["started_seq"].as_u64().filter(|seq| *seq > 0)?;
        (hub["nudged_seq"] == turn).then_some(turn)
    });
    let (_, hub) = w.client.thread(&thread);
    if hub["stuck_seq"] == 0 {
        assert_eq!(claimed(&mut w.client)["thread"], thread.as_str(), "a turn that was only nudged keeps its item");
    }

    // Still quiet when the node says so again: the item it held is stuck.
    wait("the item, released", SOON, || {
        let (_, hub) = w.client.thread(&thread);
        (hub["stuck_seq"] == turn && claimed(&mut w.client).is_null()).then_some(())
    });
    // The node goes on saying the turn is quiet. Nothing more is done.
    std::thread::sleep(Duration::from_millis(4000));
    let events = w.client.events();
    assert_eq!(events_of(&events, "item.released", &item).len(), 1, "released once");
    // The record holds both steps, and why the item is stuck.
    assert_eq!(events_of(&events, "thread.turn_nudged", &thread).len(), 1, "nudged once in the record");
    assert_eq!(events_of(&events, "thread.turn_stuck", &thread).len(), 1, "stuck once in the record");
    let stuck = w.client.get("row", json!({ "kind": "item", "id": item }))["row"]["stuck"].clone();
    assert_eq!(stuck["by"], json!({ "kind": "hub" }), "{stuck}");
    assert!(stuck["reason"].as_str().is_some_and(|why| !why.is_empty()), "{stuck}");
    // The stuck turn is ended, as failed, and its node told to stop it.
    let (row, _) = w.client.thread(&thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    let notices: Vec<&Value> = events.iter().filter(|event| event["kind"] == "notice.posted").collect();
    assert_eq!(notices.len(), 1, "a person is told once: {notices:?}");
    let (row, hub) = w.client.thread(&thread);
    assert_eq!(row["state"], json!("warm"), "the stuck turn is ended");
    assert_eq!(hub["nudged_seq"], turn);

    // The nudge was one message. It waited for the agent's command, and is
    // in the list once the turn is stopped... or not at all: either way once at most.
    w.client.done("thread.interrupt", json!({ "thread": thread }));
    w.client.at_rest(&thread, 0, SOON);
    let list = w.client.list(&thread);
    assert_whole(&list);
    let texts = messages(&list);
    assert!(texts.len() <= 2 && texts[0] == "Start the long work", "{texts:?}");
    w.client.done("thread.archive", json!({ "thread": thread }));
    w.node.stop();
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_paused_project_admits_nothing_and_carries_on_when_resumed() {
    let mut w = world("paused", &[], &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_REPEAT", "2")]);
    let (project, _) = w.client.project_with("A project", json!({ "harness": STAND_IN, "asks_first": "nothing", "at_once": 100 }));
    let thread = new_thread(&mut w.client, "In a project", json!({ "project": project }));
    let other = new_thread(&mut w.client, "In the same project", json!({ "project": project }));

    // It runs while the project does.
    send(&mut w.client, &thread, "Say a few words");
    let first = w.client.at_rest(&thread, 0, SOON);

    w.client.done("project.pause", json!({ "project": project, "reason": "Waiting for a decision" }));
    send(&mut w.client, &thread, "Say a few more");
    send(&mut w.client, &other, "Say a few words");
    std::thread::sleep(Duration::from_millis(2500));
    for id in [&thread, &other] {
        let (row, hub) = w.client.thread(id);
        assert_eq!(row["state"], "queued", "a paused project starts nothing: {row}");
        assert_eq!(row["queued"].as_array().unwrap().len(), 1);
        assert_eq!(hub["turn_open"], false);
    }
    assert_eq!(w.client.list(&thread).len() as u64, first["ended_seq"].as_u64().unwrap(), "nothing reached the node");
    assert!(w.client.list(&other).is_empty());
    let queue = w.client.get("queue", json!({}));
    assert_eq!(queue.as_array().unwrap().len(), 2, "{queue}");

    // Resumed, it carries on with what waited.
    w.client.done("project.resume", json!({ "project": project }));
    w.client.at_rest(&thread, first["ended_seq"].as_u64().unwrap(), SOON);
    w.client.at_rest(&other, 0, SOON);
    assert_eq!(messages(&w.client.list(&thread)), ["Say a few words", "Say a few more"]);
    assert_eq!(messages(&w.client.list(&other)), ["Say a few words"]);
    assert!(w.client.get("queue", json!({})).as_array().unwrap().is_empty());
    w.node.stop();
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_node_with_the_wrong_key_and_a_node_that_is_not_paired_are_refused() {
    let scratch = Scratch::new("refused");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    let (id, key) = hub.pair("the machine");
    let refusals = |client: &mut Client| client.get("nodes", json!({}));

    // The real node, with a key that is not its own.
    let wrong = Scratch::new("refused-wrong");
    let mut node = NodeProcess::start(&wrong.dir, &hub.address(), &id, "not-the-key-it-was-given", &[]);
    let seen = wait("the refusal of a wrong key", SOON, || {
        let nodes = refusals(&mut client);
        nodes["last_refused"].as_array()?.iter().find(|refusal| refusal["node"] == id.as_str()).cloned()
    });
    assert!(seen["reason"].as_str().unwrap().contains("key"), "{seen}");
    node.stop();

    // The real node, under an id nobody paired.
    let stranger = pill_proto::IdGen::new().id::<pill_proto::NodeId>(now_ms()).to_string();
    let unpaired = Scratch::new("refused-unpaired");
    let mut node = NodeProcess::start(&unpaired.dir, &hub.address(), &stranger, &key, &[]);
    let seen = wait("the refusal of a node that is not paired", SOON, || {
        let nodes = refusals(&mut client);
        nodes["last_refused"].as_array()?.iter().find(|refusal| refusal["node"] == stranger.as_str()).cloned()
    });
    assert!(seen["reason"].as_str().unwrap().contains("paired"), "{seen}");
    node.stop();

    let nodes = refusals(&mut client);
    let listed = nodes["nodes"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "only the paired node is known: {nodes}");
    assert_eq!(listed[0]["connected"], false, "and it was never welcomed");
    assert_eq!(listed[0]["welcomes"], 0);

    // With its own id and its own key it is welcomed.
    let right = Scratch::new("refused-right");
    let mut node = NodeProcess::start(&right.dir, &hub.address(), &id, &key, &[]);
    connected(&mut client, &id, 1);
    node.stop();
}

/// A project whose Hive's harness asks before every command.
fn asks_before_commands(client: &mut Client) -> String {
    client.project_with("Asks before a command", json!({ "harness": STAND_IN, "asks_first": "commands" })).0
}

fn texts(list: &[pill_proto::wire::EntryFrame]) -> String {
    joined(list).into_iter().filter(|line| line.starts_with("text:")).collect::<Vec<_>>().join("\n")
}

fn commands_run(list: &[pill_proto::wire::EntryFrame]) -> usize {
    joined(list).iter().filter(|line| line.starts_with("action:") && line.ends_with(":Done")).count()
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn leave_a_harness_asks_is_a_persons_to_give() {
    let mut w = world("leave", &[], &[("ZERON_MOCK_DELAY_MS", "5")]);
    let project = asks_before_commands(&mut w.client);
    let thread = new_thread(&mut w.client, "Runs the tests", json!({ "project": project }));
    let mut seen: Vec<String> = Vec::new();

    // Asked: the harness wants to run a command, and the record holds an
    // ask for a person, with what the harness said of it.
    send(&mut w.client, &thread, "Run the tests");
    let ask = w.client.open_ask(&thread, &seen);
    let first = ask["id"].as_str().unwrap().to_owned();
    assert_eq!((&ask["title"], &ask["blocking"], &ask["to"]), (&json!("Approve command"), &json!(false), &Value::Null), "{ask}");
    assert_eq!(ask["raised"]["by"]["kind"], "hub", "{ask}");
    assert_eq!(ask["parts"].as_array().map(Vec::len), Some(1), "{ask}");
    assert_eq!((&ask["parts"][0]["id"], &ask["parts"][0]["spec"]["kind"]), (&json!("q1"), &json!("approve")), "{ask}");
    assert!(ask["parts"][0]["spec"]["does"].as_str().unwrap().contains("cargo test --workspace"), "{ask}");
    // With nobody to answer it waits, and never goes ahead.
    std::thread::sleep(Duration::from_millis(1500));
    let list = w.client.list(&thread);
    assert_eq!(commands_run(&list), 0, "{:?}", joined(&list));
    assert_eq!(joined(&list).last().map(String::as_str), Some("ask:"), "{:?}", joined(&list));
    let (row, _) = w.client.thread(&thread);
    assert_eq!(row["state"], "running");
    assert_eq!(w.client.ask_row(&first)["state"], "open");

    // Answered yes: the harness goes ahead, and the answer cannot be taken
    // back once it has been acted on.
    w.client.done("ask.answer", json!({ "ask": first, "part": "q1", "value": { "kind": "yes" } }));
    let rested = w.client.at_rest(&thread, 0, SOON);
    let list = w.client.list(&thread);
    assert_whole(&list);
    assert_eq!(commands_run(&list), 1, "{:?}", joined(&list));
    assert!(texts(&list).contains("All 128 tests pass."), "{:?}", joined(&list));
    let answered = w.client.ask_row(&first);
    assert_eq!(answered["state"], "answered");
    assert!(answered["parts"][0]["answer"]["used"].is_i64(), "the yes is recorded as acted on: {answered}");
    assert!(w.client.cmd("ask.take_back", json!({ "ask": first, "part": "q1" })).is_err(), "a yes that was acted on stays");
    seen.push(first);

    // Answered no: the harness is told so and does not run it.
    send(&mut w.client, &thread, "Run them again");
    let second = w.client.open_ask(&thread, &seen)["id"].as_str().unwrap().to_owned();
    w.client.done("ask.answer", json!({ "ask": second, "part": "q1", "value": { "kind": "no" } }));
    let rested = w.client.at_rest(&thread, rested["ended_seq"].as_u64().unwrap(), SOON);
    let list = w.client.list(&thread);
    assert_eq!(commands_run(&list), 1, "a no runs nothing: {:?}", joined(&list));
    assert_eq!(texts(&list).matches("Understood, I won't run it.").count(), 1, "{:?}", joined(&list));
    assert_eq!(w.client.ask_row(&second)["state"], "answered");
    seen.push(second);

    // Withdrawn by a member with no note: the harness's question closes
    // unanswered, which is a refusal, and nothing more reaches the thread.
    send(&mut w.client, &thread, "And once more");
    let third = w.client.open_ask(&thread, &seen)["id"].as_str().unwrap().to_owned();
    w.client.done("ask.withdraw", json!({ "ask": third, "note": "" }));
    let rested = w.client.at_rest(&thread, rested["ended_seq"].as_u64().unwrap(), SOON);
    let list = w.client.list(&thread);
    assert_eq!(commands_run(&list), 1, "{:?}", joined(&list));
    assert_eq!(texts(&list).matches("Understood, I won't run it.").count(), 2, "{:?}", joined(&list));
    assert!(
        !joined(&list).iter().any(|l| l.contains("dismissed your ask")),
        "with no note, nothing is told to the thread: {:?}",
        joined(&list)
    );
    let (row, _) = w.client.thread(&thread);
    assert!(
        !row["queued"].as_array().unwrap().iter().any(|m| m["text"].as_str().is_some_and(|t| t.contains("dismissed your ask"))),
        "and nothing waits for it: {row}"
    );
    seen.push(third);

    // Its turn ends first: the ask is withdrawn, and an answer that comes
    // after is refused.
    send(&mut w.client, &thread, "One last time");
    let fourth = w.client.open_ask(&thread, &seen)["id"].as_str().unwrap().to_owned();
    w.client.done("thread.interrupt", json!({ "thread": thread }));
    w.client.at_rest(&thread, rested["ended_seq"].as_u64().unwrap(), SOON);
    let left = wait("the ask, withdrawn", SOON, || Some(w.client.ask_row(&fourth)).filter(|ask| ask["state"] == "withdrawn"));
    assert_eq!(left["withdrawn"]["by"]["kind"], "hub", "{left}");
    let late = w.client.cmd("ask.answer", json!({ "ask": fourth, "part": "q1", "value": { "kind": "yes" } })).unwrap_err();
    assert!(late["error"].as_str().unwrap().contains("withdrawn"), "{late}");
    let list = w.client.list(&thread);
    assert_eq!(commands_run(&list), 1, "nothing ran on an answer that came late: {:?}", joined(&list));
    // How a turn that was stopped while it asked ends is its harness's to
    // say: the stand-in agent takes the stop as a no and finishes.
    eprintln!(
        "leave: asked, yes, no, withdrawn, turn ended first (that turn ended {:?}); {} pieces",
        outcomes(&list).last(),
        list.len()
    );

    // Dismissed by a member with a note: the question still closes as a
    // refusal, nothing runs, and the note reaches the thread (steered into
    // its turn, or a turn it wakes for), said to be no answer.
    let refused = texts(&list).matches("Understood, I won't run it.").count();
    send(&mut w.client, &thread, "With a note this time");
    let fifth = w.client.open_ask(&thread, &[seen.clone(), vec![fourth]].concat())["id"].as_str().unwrap().to_owned();
    let note = "Run only the unit tests next time.";
    w.client.done("ask.withdraw", json!({ "ask": fifth, "note": note }));
    let told = wait("the note, told to the thread", SOON, || {
        let list = w.client.list(&thread);
        let heard = joined(&list).iter().any(|l| l.starts_with("message:") && l.contains(note) && l.contains("dismissed your ask") && l.contains(fifth.as_str()));
        let said = texts(&list).matches("Understood, I won't run it.").count() > refused;
        (heard && said).then_some(list)
    });
    assert_eq!(commands_run(&told), 1, "a dismissal runs nothing: {:?}", joined(&told));
    let row = w.client.ask_row(&fifth);
    assert_eq!((&row["state"], &row["withdrawn"]["note"]), (&json!("withdrawn"), &json!(note)), "{row}");
    assert!(row["parts"][0]["answer"].is_null(), "no part answered: {row}");
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_question_a_harness_asks_becomes_parts_a_person_answers() {
    // The stand-in agent asks two questions in every run: one choice, and
    // one where several may be chosen.
    let mut w = world("question", &[], &[("ZERON_MOCK_QUESTION", "1")]);
    let thread = new_thread(&mut w.client, "Asks two things", json!({}));
    send(&mut w.client, &thread, "Plan the rewrite");
    let ask = w.client.open_ask(&thread, &[]);
    let id = ask["id"].as_str().unwrap().to_owned();
    assert_eq!(ask["title"], "Which sync strategy should the rewrite use?", "{ask}");
    let parts = ask["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2, "{ask}");
    assert_eq!((&parts[0]["spec"]["kind"], &parts[0]["spec"]["at_most"]), (&json!("pick"), &json!(1)), "{ask}");
    assert_eq!((&parts[1]["spec"]["kind"], &parts[1]["spec"]["at_most"]), (&json!("pick"), &Value::Null), "{ask}");
    assert_eq!(parts[0]["spec"]["from"].as_array().map(Vec::len), Some(3), "{ask}");

    // One part answered: the harness still waits for the other.
    let fold = "Event-driven fold with coalesced commits";
    w.client.done("ask.answer", json!({ "ask": id, "part": "q1", "value": { "kind": "chosen", "options": [fold] } }));
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(w.client.ask_row(&id)["state"], "open");
    assert_eq!(w.client.thread(&thread).0["state"], "running");
    // An answer the part cannot take is refused by the record.
    assert!(w.client.cmd("ask.answer", json!({ "ask": id, "part": "q2", "value": { "kind": "chosen", "options": ["Nothing it offered"] } })).is_err());
    w.client.done(
        "ask.answer",
        json!({ "ask": id, "part": "q2", "value": { "kind": "chosen", "options": ["Unit tests", "Golden screenshots"] } }),
    );
    w.client.at_rest(&thread, 0, SOON);
    let list = w.client.list(&thread);
    assert_whole(&list);
    let said = texts(&list);
    assert!(said.contains(&format!("Locked in: **{fold}**, **Unit tests**, **Golden screenshots**.")), "{said}");
    assert_eq!(w.client.ask_row(&id)["state"], "answered");
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn an_ask_a_harness_waits_on_outlives_the_hub() {
    let mut w = world("ask-restart", &[], &[("ZERON_MOCK_DELAY_MS", "5")]);
    let project = asks_before_commands(&mut w.client);
    let thread = new_thread(&mut w.client, "Asks, and the hub dies", json!({ "project": project }));
    send(&mut w.client, &thread, "Run the tests");
    let ask = w.client.open_ask(&thread, &[])["id"].as_str().unwrap().to_owned();

    // The hub is killed while the harness waits, and started again: the
    // node says when the new hub has welcomed it.
    let welcomed = w.node.welcomed();
    w.hub.kill();
    std::thread::sleep(Duration::from_millis(300));
    w.hub.start_again();
    w.node.ready(welcomed);
    let node = w.node.id.clone();
    connected(&mut w.client, &node, 1);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(w.client.ask_row(&ask)["state"], "open", "the ask is still a person's to answer");
    assert_eq!(w.client.thread(&thread).0["state"], "running");
    assert_eq!(w.client.asks_of(&thread).len(), 1, "and it was raised once");
    assert_eq!(commands_run(&w.client.list(&thread)), 0);

    // Answered after the restart: the harness hears it and goes ahead.
    w.client.done("ask.answer", json!({ "ask": ask, "part": "q1", "value": { "kind": "yes" } }));
    w.client.at_rest(&thread, 0, SOON);
    let list = w.client.list(&thread);
    assert_whole(&list);
    assert_eq!(commands_run(&list), 1, "{:?}", joined(&list));
    assert!(texts(&list).contains("All 128 tests pass."), "{:?}", joined(&list));
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime for the test's sockets")
}

/// The notices a thread posted, as the record holds them.
fn notices_from(client: &mut Client, thread: &str) -> Vec<Value> {
    let rows = client.get("rows", json!({ "kind": "notice" })).as_array().cloned().unwrap_or_default();
    rows.into_iter().map(|row| row["row"].clone()).filter(|notice| notice["from"] == json!({ "kind": "thread", "thread": thread })).collect()
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_harness_calls_the_hubs_tools_through_its_node_and_the_record_holds_what_it_did() {
    // The stand-in agent's command runs until it is stopped, so the turn
    // stays open: a harness calls tools only inside its turn.
    let mut w = world("tools", &[FULL_SURFACE], &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    let rt = runtime();
    let thread = new_thread(&mut w.client, "Acts on the record", json!({}));
    send(&mut w.client, &thread, "Start the long work");
    working(&mut w.client, &thread, 4);
    let said = w.client.get("tools", json!({ "thread": thread }));
    wait("word that the node has the list", SOON, || (w.client.thread(&thread).1["tools"] == said["list"]).then_some(()));

    // The thread's harness starts the node's tool server, as a real one is
    // set up to, and is shown the hub's commands: every one a thread may
    // send, each with what it is for and the shape of its input.
    let mut harness = rt.block_on(ToolClient::start(&w.node, &thread));
    let listed = rt.block_on(harness.list());
    assert_eq!(json!(listed.len()), said["tools"], "every tool the hub offers is shown");
    let post = listed.iter().find(|tool| tool["name"] == "notice_post").expect("notice_post is shown");
    assert!(post["description"].as_str().is_some_and(|what| what.contains("Tell a person")), "{post}");
    assert!(post["inputSchema"]["properties"]["text"].is_object(), "{post}");
    let members_alone: Vec<String> = pill_proto::HUMAN_ONLY_COMMANDS.iter().map(|(name, _)| name.replace('.', "_")).collect();
    let shown: Vec<&str> = listed.iter().filter_map(|tool| tool["name"].as_str()).filter(|name| members_alone.iter().any(|own| own == name)).collect();
    assert!(shown.is_empty(), "nothing that is a member's alone: {shown:?}");
    eprintln!("a harness is shown {} tools through its node, {} bytes as the hub sent them", listed.len(), said["bytes"]);

    // A call is the command, sent by the thread: the record holds what it
    // did under the thread's name, and the harness reads the result.
    let text = rt.block_on(harness.call("notice_post", json!({ "text": "The build is green.", "key": "green" }))).expect("the hub did it");
    let result: Value = serde_json::from_str(&text).expect("a result in JSON");
    assert_eq!(result["output"]["kind"], "created", "{result}");
    let posted = notices_from(&mut w.client, &thread);
    assert_eq!(posted.len(), 1, "{posted:?}");
    assert_eq!(posted[0]["text"], "The build is green.");
    let events = w.client.events();
    let by_thread: Vec<&Value> = events.iter().filter(|event| event["actor"] == json!({ "kind": "thread", "thread": thread })).collect();
    assert!(by_thread.iter().any(|event| event["row"]["kind"] == "notice"), "the history says who did it: {by_thread:?}");

    // The same harness's key for model requests is good now, its turn open,
    // and still speaks for nobody on the hub's socket: not to act, not to
    // read. (`a_message_becomes_a_turn_...` asks once the turn is over.)
    let token = kept_token(&w.node, &thread).expect("the node holds the thread's token");
    let mut holder = Client::connect(&w.hub.socket(), json!({ "kind": "thread", "token": token }));
    let acted = holder.cmd("notice.post", json!({ "text": "Said with a model key." })).expect_err("a model key is no caller of the hub's, its turn open or not");
    let read = holder.ask(json!({ "do": "tools", "thread": thread }));
    for refused in [&acted, &read] {
        assert!(refused["ok"] != true && refused["error"].as_str().is_some_and(|why| why.contains("that token is no running thread's")), "{refused}");
    }
    let (row, hub) = w.client.thread(&thread);
    assert_eq!((&row["state"], &hub["turn_open"]), (&json!("running"), &json!(true)), "the premise: its turn is open still");
    assert_eq!(kept_token(&w.node, &thread), Some(token), "the premise: that is the turn's key still");
    assert_eq!(notices_from(&mut w.client, &thread).len(), 1, "and nothing was done");

    // What the record refuses is the tool's error, with the reason.
    let why = rt.block_on(harness.call("notice_post", json!({ "text": "   " }))).expect_err("an empty notice is refused");
    assert!(why.contains("a notice's text"), "{why}");

    // When it adds a rule in the member's words, the record checks them
    // against what the member said, in the hub's own store of pieces.
    let list = w.client.list(&thread);
    let message = list.iter().find(|piece| matches!(piece.entry, Some(EntryBody::Message { .. }))).expect("the member's message").seq;
    let said_in = json!({ "kind": "message", "thread": thread, "seq": message });
    let owner = w.hub.owner.clone();
    let rule = |words: &str| json!({ "scope": { "kind": "workspace" }, "text": "Start long work early", "origin": { "member": owner, "words": words, "at": now_ms(), "said_in": said_in } });
    let why = rt.block_on(harness.call("rule_add", rule("Never start anything"))).expect_err("words the member did not say are not a rule's origin");
    assert!(why.contains("the words are not in message"), "{why}");
    let made = rt.block_on(harness.call("rule_add", rule("Start the long work"))).expect("the member said so");
    let made: Value = serde_json::from_str(&made).expect("a result in JSON");
    // The record's history says who added it.
    let rule = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no rule: {made}")).to_owned();
    let events = w.client.events();
    let of_rule: Vec<&Value> = events.iter().filter(|event| event["row"]["id"] == rule.as_str()).collect();
    assert!(!of_rule.is_empty(), "the rule's events: {made}");
    for event in of_rule {
        assert_eq!(event["actor"], json!({ "kind": "thread", "thread": thread }), "the command was the thread's: {event}");
    }
    // What is a member's alone stays a member's, asked for by name too: a
    // thread that signed a page off would forge their say. The node, which
    // has every tool this thread was given, refuses it before the hub hears.
    let why = rt.block_on(harness.call("page_sign_off", json!({}))).expect_err("the member's own to say");
    assert!(why.contains("this thread has no tool named page_sign_off"), "{why}");

    // A command that makes a row a later command names, in the thread's
    // own project: a thread changes its own project's items only.
    let project = asks_nothing(&mut w.client);
    let filed = rt.block_on(harness.call("item_file", json!({ "project": project, "title": "One thing still owed" }))).expect("the item is filed");
    let filed: Value = serde_json::from_str(&filed).unwrap();
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {filed}")).to_owned();
    rt.block_on(harness.call("item_drop", json!({ "item": item, "note": "It was not owed after all." }))).expect("the item it filed is its to drop");
    let row = w.client.get("row", json!({ "kind": "item", "id": item }))["row"].clone();
    assert_eq!((&row["title"], &row["state"]), (&json!("One thing still owed"), &json!("dropped")), "{row}");

    // The hub is stopped and started again in the middle of the turn. The
    // node keeps the list, and the next call is done like the first.
    w.hub.kill();
    std::thread::sleep(Duration::from_millis(300));
    w.hub.start_again();
    let node = w.node.id.clone();
    connected(&mut w.client, &node, 1);
    let text = rt.block_on(harness.call("notice_post", json!({ "text": "Still here after the restart." }))).expect("the hub did it");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["output"]["kind"], "created");
    assert_eq!(notices_from(&mut w.client, &thread).len(), 2);
    assert_eq!(rt.block_on(harness.list()).len(), listed.len(), "the list is the one it had");

    // The turn is stopped. A harness whose turn has ended calls nothing.
    w.client.done("thread.interrupt", json!({ "thread": thread }));
    w.client.at_rest(&thread, 0, SOON);
    let why = rt.block_on(harness.call("notice_post", json!({ "text": "After the turn." }))).expect_err("its turn has ended");
    assert!(why.contains("turn has ended"), "{why}");
    assert_eq!(notices_from(&mut w.client, &thread).len(), 2);
    assert_whole(&w.client.list(&thread));
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_harness_reaches_another_project_through_the_hubs_tools_and_that_project_judges_its_ask() {
    let mut w = world("across", &[FULL_SURFACE], &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    let rt = runtime();
    // The thread works in one project; Marketing is another.
    let thread = new_thread(&mut w.client, "Build the launch page", json!({}));
    let (marketing, _) = w.client.project_with("Marketing", json!({ "harness": STAND_IN, "asks_first": "nothing", "at_once": 100 }));
    let roles = w.client.get("rows", json!({ "kind": "role" })).as_array().cloned().unwrap_or_default();
    let workhorse = roles
        .iter()
        .find(|row| row["row"]["scope"]["project"] == marketing.as_str() && row["row"]["project_role"] == "workhorse")
        .and_then(|row| row["row"]["id"].as_str())
        .expect("Marketing's workhorse role")
        .to_owned();
    w.client.done("role.update", json!({ "role": workhorse, "harness": STAND_IN }));
    // A thread the member starts in Marketing is its Hive.
    let marketing_hive = new_thread(&mut w.client, "Marketing's Hive", json!({ "project": marketing }));
    for running in [&marketing_hive, &thread] {
        send(&mut w.client, running, "Start the long work");
        working(&mut w.client, running, 4);
    }
    for running in [&marketing_hive, &thread] {
        let said = w.client.get("tools", json!({ "thread": running }));
        wait("word that the node has the list", SOON, || (w.client.thread(running).1["tools"] == said["list"]).then_some(()));
    }
    let mut harness = rt.block_on(ToolClient::start(&w.node, &thread));
    let listed = rt.block_on(harness.list());
    let input = |name: &str| listed.iter().find(|tool| tool["name"] == name).unwrap_or_else(|| panic!("no {name}"))["inputSchema"]["properties"].clone();
    // Where each goes: a project, a thread of any project, an item of any project.
    assert!(input("discussion_create")["project"].is_object());
    assert!(input("thread_send")["thread"].is_object());
    assert!(input("thread_ask_peer")["thread"].is_object());
    assert!(input("ask_raise")["item"].is_object());
    let call = |harness: &mut ToolClient, name: &str, args: Value| -> Value {
        let text = rt.block_on(harness.call(name, args)).unwrap_or_else(|why| panic!("{name}: {why}"));
        serde_json::from_str(&text).expect("a result in JSON")
    };

    // Marketing's own work: a workhorse thread its Hive starts, as only
    // Hive may. A question for Hive itself is an ask, not a peer question.
    let mut hive_tools = rt.block_on(ToolClient::start(&w.node, &marketing_hive));
    let made = call(&mut hive_tools, "thread_create", json!({ "project": marketing, "role": workhorse, "title": "Write the launch post" }));
    let post = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no thread: {made}")).to_owned();

    // A Hive discussion in Marketing, started from this thread.
    let started = call(&mut harness, "discussion_create", json!({ "project": marketing, "title": "Launch date", "first_message": "Can the post go out on Monday?" }));
    let discussion = started["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no thread: {started}")).to_owned();
    let row = w.client.thread(&discussion).0;
    assert_eq!((&row["project"], &row["origin"]["thread"]), (&json!(marketing), &json!(thread)), "{row}");

    // A message and a question for Marketing's thread.
    call(&mut harness, "thread_send", json!({ "thread": post, "text": "The page is ready for the post." }));
    let queued = w.client.events();
    let sent = queued.iter().rev().find(|event| event["kind"] == "thread.message_queued" && event["row"]["id"] == json!(post)).expect("the message was queued");
    assert_eq!(sent["detail"]["from_project"], w.client.thread(&thread).0["project"], "{sent}");
    let asked = call(&mut harness, "thread_ask_peer", json!({ "thread": post, "text": "Which headline did you pick?" }));
    assert_eq!(asked["output"]["kind"], "peer_asked", "{asked}");

    // An ask about Marketing's item is Marketing's: its gates judge it. What
    // goes outside is the member's to allow there, so the ask waits on them,
    // and names no Hive thread: none is looked up across projects.
    let filed = w.client.done("item.file", json!({ "project": marketing, "title": "Launch post approved" }));
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {filed}")).to_owned();
    let raised = call(
        &mut harness,
        "ask_raise",
        json!({
            "item": item,
            "title": "May the post name the partner?",
            "gate": "outside",
            "context": "The launch post for the new page is written and waits on one choice: whether it names the partner we built the page with. Naming them helps the launch reach their readers; leaving them out keeps the post short. I recommend naming them.",
            "parts": [{ "id": "p1", "kind": "text", "question": "Which partner?" }],
        }),
    );
    let ask = raised["output"]["ask"].clone();
    assert_eq!(ask["project"], json!(marketing), "{raised}");
    let row = w.client.ask_row(ask["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")));
    assert_eq!((&row["project"], &row["thread"], &row["item"]), (&json!(marketing), &json!(thread), &json!(item)), "{row}");
    assert_eq!((&row["state"], &row["gate"]), (&json!("open"), &json!("outside")), "{row}");
    assert!(row["for_hive"].is_null() && row["via"].is_null(), "the member's, through no Hive: {row}");

    for running in [&thread, &marketing_hive] {
        w.client.done("thread.interrupt", json!({ "thread": running }));
        w.client.at_rest(running, 0, SOON);
    }
}

/// A project's workhorse role.
fn workhorse_of(client: &mut Client, project: &str) -> String {
    let roles = client.get("rows", json!({ "kind": "role" })).as_array().cloned().unwrap_or_default();
    roles
        .iter()
        .find(|row| row["row"]["scope"]["project"] == project && row["row"]["project_role"] == "workhorse")
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's workhorse role")
        .to_owned()
}

/// The threads in the record with this title.
fn threads_titled(client: &mut Client, title: &str) -> Vec<Value> {
    let rows = client.get("rows", json!({ "kind": "thread" })).as_array().cloned().unwrap_or_default();
    rows.into_iter().map(|row| row["row"].clone()).filter(|thread| thread["title"] == title).collect()
}

/// Waits until a node keeps a thread's token no longer. It keeps it for a
/// few seconds after a turn, and while it does, no leave is asked for a later
/// task for the thread: only whether the one that asks still runs there.
fn token_let_go(node: &NodeProcess, thread: &str) {
    wait("the thread's token, kept no longer", SOON, || kept_token(node, thread).is_none().then_some(()));
}

/// A thread moves to another machine while a helper of its works on. What it
/// left behind on the first gives that helper no task more, though the machine
/// holds its token, while it works and after: the call is refused, nothing
/// begins, and the helper's own turn is not cut. Before the move it might.
#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_machine_its_thread_left_gives_no_task_to_a_helper_whose_token_it_holds() {
    let mut w = world("warm-retask", &[], &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    let rt = runtime();
    let dir = w._scratch.dir.clone();
    let (studio, key) = w.hub.pair("the studio");
    let mut on_studio = rt.block_on(StandIn::welcomed(&w.hub.address(), &studio, &key)).0;
    connected(&mut w.client, &studio, 1);

    let on_first = format!("node:{}", w.node.id);
    let parent = new_thread(&mut w.client, "The one that asks", json!({ "target": on_first }));
    send(&mut w.client, &parent, "Start the long work");
    working(&mut w.client, &parent, 4);
    let mut asker = rt.block_on(Asker::of(&w.node, &dir, "The one that asks"));
    let chat = "0b0d6c1e-7a54-4a53-9d0a-5f1f3c2a9e77";
    rt.block_on(asker.start(chat, "Looks one thing up", "Find the answer", SOON)).expect("the hub allowed it");
    let helper = threads_titled(&mut w.client, "Looks one thing up")[0]["id"].as_str().unwrap().to_owned();
    working(&mut w.client, &helper, 4);
    w.client.done("thread.interrupt", json!({ "thread": parent }));
    w.client.at_rest(&parent, 0, SOON);

    let holds = |w: &World| assert!(kept_token(&w.node, &helper).is_some(), "the premise: its token is held");
    holds(&w);
    rt.block_on(asker.again(chat, "Asked for before the move", SOON)).expect("the thread that asks runs here");

    w.client.done("thread.set_target", json!({ "thread": parent, "target": format!("node:{studio}") }));
    send(&mut w.client, &parent, "Go on over there");
    let moved = thread_id(&parent);
    rt.block_on(async {
        let turn = on_studio.until("its turn", |frame| if let pill_proto::wire::HubFrame::StartTurn(turn) = frame { (turn.thread == moved).then(|| turn.id.clone()) } else { None }).await;
        on_studio.applied(&turn).await;
    });
    wait("the thread, on the studio", SOON, || (w.client.thread(&parent).1["node"] == studio.as_str()).then_some(()));

    const LEFT: [&str; 2] = ["Left over, as it works", "Left over, as it rests"];
    let refused = |answer: Result<Value, String>| {
        let why = answer.expect_err("the thread that asks has moved");
        assert!(why.contains("the thread that asked does not run on this machine now"), "{why}");
    };
    assert_eq!(w.client.thread(&helper).0["state"], "running", "the premise: it works on");
    holds(&w);
    refused(rt.block_on(asker.again(chat, LEFT[0], SOON)));
    holds(&w);
    assert_eq!(w.client.thread(&helper).0["state"], "running", "its own turn is not cut");

    w.client.done("thread.interrupt", json!({ "thread": helper }));
    w.client.at_rest(&helper, 0, SOON);
    holds(&w);
    refused(rt.block_on(asker.again(chat, LEFT[1], SOON)));
    holds(&w);

    // Nothing of either began, then or once the token is gone.
    token_let_go(&w.node, &helper);
    refused(rt.block_on(asker.again(chat, "Left over, its token gone", SOON)));
    w.client.get("settle", json!({}));
    let given = messages(&w.client.list(&helper));
    assert!(!given.iter().any(|text| text.starts_with("Left over")), "{given:?}");
    w.node.stop();
}

/// A thread moves to another machine while a helper of its waits on a
/// question. What it left behind on the first neither answers the question nor
/// stops the helper: both calls are refused, the turn waits on, and the ask is
/// still the person's, whose answer it takes. A thread that still runs on the
/// first answers and stops a helper of its own there all the while.
#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_machine_its_thread_left_neither_answers_nor_stops_a_helper() {
    let mut w = world("warm-answer", &[], &[("ZERON_MOCK_QUESTION", "1")]);
    let rt = runtime();
    let dir = w._scratch.dir.clone();
    let (studio, key) = w.hub.pair("the studio");
    let mut on_studio = rt.block_on(StandIn::welcomed(&w.hub.address(), &studio, &key)).0;
    connected(&mut w.client, &studio, 1);

    // Two threads on the first machine, each with a helper that waits on a
    // question. One moves, one stays. The helper of the one that moves ends
    // no turn before the move: its end would wake its parent where it was.
    const ASKS: &str = "The one that asks";
    const STAYS: &str = "The one that stays";
    let chat = "0b0d6c1e-7a54-4a53-9d0a-5f1f3c2a9e77";
    let near = "c1627384-9fa0-4b12-93c4-5f6071829304";
    let mut begun = Vec::new();
    for (title, chat, of) in [(ASKS, chat, "Looks one thing up"), (STAYS, near, "Looks another up")] {
        let parent = new_thread(&mut w.client, title, json!({ "target": format!("node:{}", w.node.id) }));
        send(&mut w.client, &parent, "Plan the rewrite");
        w.client.open_ask(&parent, &[]);
        let mut asker = rt.block_on(Asker::of(&w.node, &dir, title));
        rt.block_on(asker.start(chat, of, "Find the answer", SOON)).expect("the hub allowed it");
        let helper = threads_titled(&mut w.client, of)[0]["id"].as_str().unwrap().to_owned();
        let ask = w.client.open_ask(&helper, &[])["id"].as_str().unwrap().to_owned();
        // The engine's list may show the question after the hub has the ask.
        let request = wait("the helper's question, in the engine", SOON, || rt.block_on(asker.pending(chat)));
        w.client.done("thread.interrupt", json!({ "thread": parent }));
        w.client.at_rest(&parent, 0, SOON);
        begun.push((parent, asker, helper, ask, request));
    }
    let (_, mut stays, near_helper, near_ask, near_request) = begun.pop().unwrap();
    let (parent, mut asker, helper, ask, request) = begun.pop().unwrap();

    w.client.done("thread.set_target", json!({ "thread": parent, "target": format!("node:{studio}") }));
    send(&mut w.client, &parent, "Go on over there");
    let moved = thread_id(&parent);
    rt.block_on(async {
        let turn = on_studio.until("its turn", |frame| if let pill_proto::wire::HubFrame::StartTurn(turn) = frame { (turn.thread == moved).then(|| turn.id.clone()) } else { None }).await;
        on_studio.applied(&turn).await;
    });
    wait("the thread, on the studio", SOON, || (w.client.thread(&parent).1["node"] == studio.as_str()).then_some(()));

    // The one that stays: its answer is taken, and so is its stop.
    const POLL: &str = "Poll the doc host every 120ms";
    rt.block_on(stays.answer(near, &near_request, &[("q-sync", &[POLL]), ("q-gates", &["Unit tests"])], SOON)).expect("the thread that asks runs here");
    let rested = w.client.at_rest(&near_helper, 0, SOON)["ended_seq"].as_u64().expect("its turn's end");
    let said = texts(&w.client.list(&near_helper));
    assert!(said.contains(&format!("Locked in: **{POLL}**, **Unit tests**.")), "{said}");
    rt.block_on(stays.again(near, "And one more thing", SOON)).expect("the thread that asks runs here");
    w.client.open_ask(&near_helper, std::slice::from_ref(&near_ask));
    rt.block_on(stays.stop(near, SOON)).expect("the thread that asks runs here");
    w.client.at_rest(&near_helper, rested, SOON);

    let waits_on = |w: &mut World, asker: &mut Asker| {
        w.client.get("settle", json!({}));
        assert_eq!(rt.block_on(asker.pending(chat)).as_ref(), Some(&request), "its question was answered or dropped");
        assert_eq!(w.client.thread(&helper).0["state"], "running", "its turn was cut");
        assert_eq!(w.client.ask_row(&ask)["state"], "open", "the ask is a person's to answer");
        assert!(kept_token(&w.node, &helper).is_some(), "its token is held");
    };
    waits_on(&mut w, &mut asker);
    let refused = |answer: Result<Value, String>, not_done: &str| {
        let why = answer.expect_err("the thread that asks has moved");
        assert!(why.contains(not_done) && why.contains("the thread that asked does not run on this machine now"), "{why}");
    };
    refused(rt.block_on(asker.answer(chat, &request, &[("q-sync", &[POLL]), ("q-gates", &["Unit tests"])], SOON)), "question was not answered");
    waits_on(&mut w, &mut asker);
    // One that chooses nothing would close the question.
    refused(rt.block_on(asker.answer(chat, &request, &[], SOON)), "question was not answered");
    waits_on(&mut w, &mut asker);
    refused(rt.block_on(asker.stop(chat, SOON)), "was not stopped");
    waits_on(&mut w, &mut asker);
    // Nor by another name: neither its own key nor the one all agents share
    // passes for the helper, or for the thread that still runs here.
    for named in [chat, stays.serves()] {
        for holds in [Some(asker.serves()), None] {
            assert_eq!(rt.block_on(EngineSocket::dial_as(&w.node, holds, named)), Some(403), "{holds:?} passed for {named}");
        }
    }
    assert_eq!(rt.block_on(EngineSocket::dial_as(&w.node, Some(asker.serves()), asker.serves())), None, "its own name is its own");
    waits_on(&mut w, &mut asker);

    // The person's answer is taken, and is the one the helper goes on with.
    let fold = "Event-driven fold with coalesced commits";
    for (part, options) in [("q1", vec![fold]), ("q2", vec!["Golden screenshots"])] {
        w.client.done("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "chosen", "options": options } }));
    }
    w.client.at_rest(&helper, 0, SOON);
    let said = texts(&w.client.list(&helper));
    assert!(said.contains(&format!("Locked in: **{fold}**, **Golden screenshots**.")), "{said}");
    assert_eq!(said.matches("Locked in").count(), 1, "{said}");
    assert_eq!(w.client.ask_row(&ask)["state"], "answered");
    w.node.stop();
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_helper_a_harness_starts_runs_by_the_hubs_leave_or_is_refused_for_want_of_room() {
    // Every thread's first turn runs a command until it is stopped, so the
    // test says when each turn ends.
    let mut w = world("helper", &[], &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "600")]);
    let rt = runtime();
    let dir = w._scratch.dir.clone();
    // A Workhorse role of two: every thread it runs counts (Hive takes no
    // room for a turn that is a member's). Only a thread starts a thread in
    // it: the project's Hive, through its tools.
    let (project, _) = w.client.project_with("Does the work", json!({ "harness": STAND_IN, "asks_first": "nothing" }));
    let role = workhorse_of(&mut w.client, &project);
    w.client.done("role.update", json!({ "role": role, "harness": STAND_IN, "asks_first": "nothing", "at_once": 2 }));
    let hive = new_thread(&mut w.client, "The project's Hive", json!({ "project": project }));
    send(&mut w.client, &hive, "Start the long work");
    working(&mut w.client, &hive, 4);
    let mut hive_tools = rt.block_on(ToolClient::start(&w.node, &hive));
    let parent = started_by(&rt, &mut hive_tools, &project, &role, "The one that asks");
    send(&mut w.client, &parent, "Start the long work");
    working(&mut w.client, &parent, 4);

    // The parent's harness starts a helper, the way its tool bridge does
    // on the engine's socket. The node asks the hub, the record allows it,
    // and the call returns when the helper may run.
    let mut asker = rt.block_on(Asker::of(&w.node, &dir, "The one that asks"));
    let first = "0b0d6c1e-7a54-4a53-9d0a-5f1f3c2a9e77";
    rt.block_on(asker.start(first, "Looks one thing up", "Find the answer", SOON)).expect("the hub allowed it");
    let rows = threads_titled(&mut w.client, "Looks one thing up");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let helper = rows[0]["id"].as_str().unwrap().to_owned();
    assert_eq!((&rows[0]["parent"]["thread"], &rows[0]["parent"]["as"]), (&json!(parent), &json!("helper")));
    assert_eq!((&rows[0]["role"], &rows[0]["state"], &rows[0]["harness"]), (&json!(role), &json!("running"), &json!(STAND_IN)));
    // It runs on a token of its own, and is offered the hub's tools.
    let own = wait("the helper's token, on the node", SOON, || kept_token(&w.node, &helper));
    assert_ne!(Some(own), kept_token(&w.node, &parent), "a helper's requests are counted as its own");
    working(&mut w.client, &helper, 4);
    let said = w.client.get("tools", json!({ "thread": helper }));
    wait("word that the node has the helper's tools", SOON, || (w.client.thread(&helper).1["tools"] == said["list"]).then_some(()));
    let list = w.client.list(&helper);
    assert_eq!(
        serde_json::to_value(&list[0].entry).unwrap(),
        json!({ "kind": "message", "from": { "kind": "thread", "thread": parent }, "text": "Find the answer", "attached": false }),
        "its task is a message from its parent"
    );
    assert_eq!(w.client.thread(&helper).1["node"], w.node.id.as_str());
    wait("the helper, in its parent's list", SOON, || joined(&w.client.list(&parent)).iter().any(|line| line.starts_with("helper:")).then_some(()));

    // The role runs two at once, and two are running: a second helper is
    // refused at once, with the reason, and leaves no row. It never waits
    // for room: the thread that asked holds room of its own while its node
    // holds the call.
    let second = "c1627384-9fa0-4b12-93c4-5f6071829304";
    let why = rt.block_on(asker.start(second, "One too many", "Do the thing", SOON)).expect_err("no room for a second helper");
    assert!(why.contains("runs 2 at once"), "{why}");
    assert!(threads_titled(&mut w.client, "One too many").is_empty(), "a refused helper leaves no row");
    assert!(w.client.get("queue", json!({})).as_array().unwrap().is_empty(), "nor waits in the queue");

    // The helper's run is stopped: there is room. The refused helper's chat
    // was deleted, and no new one is made under its id, room or not.
    w.client.done("thread.interrupt", json!({ "thread": helper }));
    let rested = w.client.at_rest(&helper, 0, SOON);
    assert_eq!(rested["outcome"], "interrupted");
    let why = rt.block_on(asker.start(second, "One too many", "Do the thing", SOON)).expect_err("a deleted chat's id is not used again");
    assert!(why.contains("was deleted: a new chat needs an id of its own"), "{why}");
    assert!(threads_titled(&mut w.client, "One too many").is_empty(), "a deleted chat's id leaves no row");
    assert!(w.client.get("queue", json!({})).as_array().unwrap().is_empty(), "nor waits in the queue");

    // Asked for again under an id of its own, as the tool bridge does for
    // every helper, the second helper starts.
    let second_retry = "7e3a9c52-4d18-4f6b-8a27-91c0b5d2e6f4";
    rt.block_on(asker.start(second_retry, "One too many", "Do the thing", SOON)).expect("room for it now");
    let rows = threads_titled(&mut w.client, "One too many");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let other = rows[0]["id"].as_str().unwrap().to_owned();
    wait("the second helper, running", SOON, || (w.client.thread(&other).0["state"] == "running").then_some(()));
    w.client.done("thread.interrupt", json!({ "thread": other }));
    w.client.at_rest(&other, 0, SOON);

    // Another thread takes the room.
    let filler = started_by(&rt, &mut hive_tools, &project, &role, "Fills the role");
    send(&mut w.client, &filler, "Start the long work");
    working(&mut w.client, &filler, 4);

    // A later task for the helper finds no room: the node does not hold it
    // waiting, the call that gave it says why, and nothing runs or waits.
    token_let_go(&w.node, &helper);
    let why = rt.block_on(asker.again(first, "And one more thing", SOON)).expect_err("no room for the later task");
    assert!(!why.trim().is_empty(), "the call says why");
    eprintln!("a later task with no room: {why}");
    w.client.get("settle", json!({}));
    wait("the queue, empty", SOON, || w.client.get("queue", json!({})).as_array().unwrap().is_empty().then_some(()));
    assert_ne!(w.client.thread(&helper).0["state"], "running");
    assert!(!messages(&w.client.list(&helper)).iter().any(|text| text == "And one more thing"), "the task with no room was not given");

    // Room appears: the same task, given again, runs.
    w.client.done("thread.interrupt", json!({ "thread": filler }));
    w.client.at_rest(&filler, 0, SOON);
    rt.block_on(asker.again(first, "And one more thing", SOON)).expect("room for it now");
    wait("the later task, given", SOON, || messages(&w.client.list(&helper)).iter().any(|text| text == "And one more thing").then_some(()));
    assert_eq!(w.client.thread(&helper).0["state"], "running");
    // (The node ended what the stopped run had left behind, so this run
    // begins the stand-in agent anew, with its long command: it is stopped.)
    w.client.done("thread.interrupt", json!({ "thread": helper }));
    w.client.at_rest(&helper, rested["ended_seq"].as_u64().unwrap(), SOON);

    let events = w.client.events();
    let started = events_of(&events, "thread.turn_started", &helper).len();
    let ended = events_of(&events, "thread.turn_ended", &helper).len();
    assert_eq!(started, ended, "every run the record started for the helper, it ended");
    assert_eq!(started, 2, "its first task and the later one: nothing ran while there was no room");

    w.client.done("thread.interrupt", json!({ "thread": parent }));
    w.client.at_rest(&parent, 0, SOON);
    for thread in [&parent, &helper, &filler] {
        assert_whole(&w.client.list(thread));
    }
    w.client.done("thread.interrupt", json!({ "thread": hive }));
    w.client.at_rest(&hive, 0, SOON);
}

/// A thread in `role` of `project`, started by the project's Hive through
/// its tools (`tools`, its harness's session): a member names no role.
fn started_by(rt: &tokio::runtime::Runtime, tools: &mut ToolClient, project: &str, role: &str, title: &str) -> String {
    let text = rt
        .block_on(tools.call("thread_create", json!({ "project": project, "role": role, "title": title })))
        .unwrap_or_else(|why| panic!("thread_create {title}: {why}"));
    let made: Value = serde_json::from_str(&text).expect("a result in JSON");
    made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no thread: {made}")).to_owned()
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    pid != 0 && unsafe { libc::kill(pid as i32, 0) } == 0
}

#[cfg(unix)]
#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn the_hub_alone_runs_a_thread_on_this_machine_and_stops_its_node_cleanly() {
    let scratch = Scratch::new("alone");
    let program = node_program();
    let port = free_port().to_string();
    let env = [
        ("PILL_HUB_LOCAL_NODE", program.to_str().unwrap()),
        ("PILL_HUB_LOCAL_NODE_NAME", "the box"),
        ("PILL_ENGINE_PORT", port.as_str()),
        ("PILL_HEARTBEAT_MS", "300"),
        ("ZERON_MOCK_DELAY_MS", "5"),
        ("ZERON_MOCK_REPEAT", "2"),
    ];
    // Only the hub is started. It pairs this machine's node itself, starts
    // it, and the node dials the hub's local socket.
    let began = Instant::now();
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness(STAND_IN);
    let local = wait("this machine's node, welcomed", SOON, || {
        let nodes = client.get("nodes", json!({}));
        let id = nodes["local"]["id"].as_str()?.to_owned();
        let row = nodes["nodes"].as_array()?.iter().find(|row| row["id"] == id.as_str() && row["connected"] == true)?.clone();
        Some((nodes["local"].clone(), row))
    });
    eprintln!("this machine's node was welcomed {:?} after the hub was started", began.elapsed());
    let (local, row) = local;
    assert_eq!((&local["name"], &row["name"]), (&json!("the box"), &json!("the box")), "{local} {row}");
    assert_eq!(local["starts"], 1);
    let pid = local["pid"].as_u64().expect("the node's process") as u32;
    // Its key is in a file only its user can read, and not in what it was started with.
    let environ = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
    let environ = String::from_utf8_lossy(&environ);
    assert!(environ.contains("PILL_NODE_KEY_FILE=") && !environ.contains("PILL_NODE_KEY="), "the key comes from a file");
    assert!(environ.contains("PILL_HUB=unix:"), "it dials the local socket");
    let key_file = hub.data.join("local-node").join("key");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&key_file).unwrap().permissions().mode() & 0o777, 0o600);

    // A thread runs on this machine with nothing else started.
    let thread = new_thread(&mut client, "Runs here", json!({}));
    send(&mut client, &thread, "Count to two");
    let view = client.at_rest(&thread, 0, SOON);
    assert_eq!(view["outcome"], "completed", "{view}");
    assert_eq!(view["node"], local["id"]);
    let list = client.list(&thread);
    assert_whole(&list);
    assert!(joined(&list).iter().any(|line| line.starts_with("text:")), "the agent answered");

    // The hub stops: it tells its node to stop, and the node ends cleanly.
    let stopping = Instant::now();
    drop(client);
    hub.stop();
    wait("the node, ended", Duration::from_secs(15), || (!alive(pid)).then_some(()));
    eprintln!("the node had ended {:?} after the hub was told to stop", stopping.elapsed());
    let log = hub.log_tail();
    assert!(log.contains("this machine's node stopped (exit status: 0)"), "{log}");

    // Started again, the hub starts the same node: same id, no second pairing.
    hub.start_again();
    let mut client = hub.client();
    let again = wait("this machine's node, back", SOON, || {
        let nodes = client.get("nodes", json!({}));
        (nodes["local"]["id"] == local["id"] && nodes["nodes"].as_array()?.iter().any(|row| row["id"] == local["id"] && row["connected"] == true))
            .then_some(nodes)
    });
    assert_eq!(again["nodes"].as_array().unwrap().len(), 1, "one node, paired once: {again}");
    let pid = again["local"]["pid"].as_u64().unwrap() as u32;
    drop(client);
    hub.stop();
    wait("the node, ended again", Duration::from_secs(15), || (!alive(pid)).then_some(()));
}

/// A relay between a node and the hub that a test can cut: cut, it closes
/// every connection it carries and each new one at once, as a line that
/// went down; mended, it carries them again.
struct Relay {
    port: u16,
    up: std::sync::Arc<std::sync::atomic::AtomicBool>,
    open: std::sync::Arc<std::sync::Mutex<Vec<std::net::TcpStream>>>,
}

impl Relay {
    fn start(to: &str) -> Relay {
        use std::net::{Shutdown, TcpListener, TcpStream};
        use std::sync::atomic::Ordering;
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the relay");
        let port = listener.local_addr().unwrap().port();
        let relay = Relay { port, up: Default::default(), open: Default::default() };
        relay.up.store(true, Ordering::Release);
        let (up, open, to) = (relay.up.clone(), relay.open.clone(), to.to_owned());
        std::thread::spawn(move || {
            for node in listener.incoming() {
                let Ok(node) = node else { continue };
                if !up.load(Ordering::Acquire) {
                    let _ = node.shutdown(Shutdown::Both);
                    continue;
                }
                let Ok(hub) = TcpStream::connect(&to) else {
                    let _ = node.shutdown(Shutdown::Both);
                    continue;
                };
                let _ = (node.set_nodelay(true), hub.set_nodelay(true));
                {
                    let mut open = open.lock().unwrap();
                    open.extend([node.try_clone().unwrap(), hub.try_clone().unwrap()]);
                }
                for (mut from, mut into) in [(node.try_clone().unwrap(), hub.try_clone().unwrap()), (hub, node)] {
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut into);
                        let _ = into.shutdown(Shutdown::Both);
                        let _ = from.shutdown(Shutdown::Both);
                    });
                }
            }
        });
        relay
    }

    fn address(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    fn cut(&self) {
        self.up.store(false, std::sync::atomic::Ordering::Release);
        for stream in self.open.lock().unwrap().drain(..) {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    fn mend(&self) {
        self.up.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// A job's row as the record holds it.
fn job_row(client: &mut Client, job: &str) -> Option<Value> {
    let rows = client.get("rows", json!({ "kind": "job" }));
    rows.as_array()?.iter().find(|row| row["row"]["id"] == job).map(|row| row["row"].clone())
}

/// A job that ends while its node's line to the hub is down is recorded as
/// it ended once the node is back: done, with its exit code, never failed
/// as lost by a machine that was away.
#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_job_that_ends_while_its_node_is_away_is_recorded_as_it_ended() {
    let scratch = Scratch::new("job-away");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let (id, key) = hub.pair("the machine");
    let relay = Relay::start(hub.address().trim_start_matches("ws://"));
    let mut node = NodeProcess::start(&scratch.dir, &relay.address(), &id, &key, &[("ZERON_MOCK_DELAY_MS", "5")]);
    let mut client = hub.client();
    client.harness(STAND_IN);
    node.ready(0);
    connected(&mut client, &id, 1);

    // A thread that ran once on the node: a job has a machine and a folder.
    let thread = new_thread(&mut client, "Runs a command", json!({}));
    send(&mut client, &thread, "Say hi");
    let view = client.at_rest(&thread, 0, SOON);
    assert_eq!(view["outcome"], "completed", "{view}");

    // A job that ends when the test says so.
    let go = scratch.dir.join("go");
    let ended = scratch.dir.join("ended");
    let command = format!("echo begun; while [ ! -e '{}' ]; do sleep 0.05; done; echo finished; touch '{}'; exit 0", go.display(), ended.display());
    let job = client.created("job.start", json!({ "thread": thread, "command": command }));
    wait("the job, running", SOON, || job_row(&mut client, &job).filter(|row| row["state"] == "running").map(|_| ()));

    // The line goes down, and the node knows it.
    let (welcomed, dropped) = (node.welcomed(), node.dropped());
    relay.cut();
    wait("the node, away", SOON, || (node.dropped() > dropped).then_some(()));
    // The job ends while it is away.
    std::fs::write(&go, b"").unwrap();
    wait("the job, ended on its machine", SOON, || ended.exists().then_some(()));
    std::thread::sleep(Duration::from_millis(300));
    let row = job_row(&mut client, &job).unwrap();
    assert_eq!(row["state"], "running", "the hub cannot know yet: {row}");

    // Back: what the node says of it is what the record keeps.
    relay.mend();
    node.ready(welcomed);
    let row = wait("the job, recorded as it ended", SOON, || job_row(&mut client, &job).filter(|row| row["state"] != "running"));
    assert_eq!(row["state"], "done", "{row}");
    assert_eq!(row["exit_code"], 0, "{row}");
    assert!(row["log"].is_null(), "no reason for a job that ended well: {row}");
    // And it stays so: nothing the hello said fails it afterwards.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(job_row(&mut client, &job).unwrap()["state"], "done");
}
