//! The hub with a stand-in node: what a node is sent and what the hub does
//! with what a node sends, frame by frame.
//!
//! The stand-in dials the hub the way a node does and says only what a test
//! tells it to, so each case can be made to happen exactly: a wrong key, a
//! second connection, a missing piece, a node that goes away, a helper.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_gateway::hub::{Threads, Whose};
use pill_hub::{Config, Hub, ManualClock, ToolSurface, ToolSurfaces};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{
    AnswerOrder, Applied, AskAnswer, AskBefore, AskDetail, AskKind, AskQuestion, AskState, CreateThread, EntryFrame, HelperFrame,
    HelperGrant, HelperQueued, HelperWithdrawn, HubFrame, LiveState, NodeFrame, QuietFrame, StartTurn, StateFrame, ToolCallFrame,
    ToolResult, ToolsOrder, TurnOutcome, TOOL_CATALOG_FEATURE, TOOL_CATALOG_MISSING,
};
use pill_proto::{AskId, IdGen, NodeId, ThreadId};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(10);

fn create_of(frame: &HubFrame) -> Option<CreateThread> {
    match frame {
        HubFrame::CreateThread(create) => Some(create.clone()),
        _ => None,
    }
}

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

/// Takes the next turn the hub sends, and says it was started.
async fn take_turn(node: &mut StandIn) -> StartTurn {
    let turn = node.until("a turn", turn_of).await;
    node.applied(&turn.id).await;
    turn
}

async fn piece(node: &mut StandIn, piece: EntryFrame) {
    node.send(&NodeFrame::Entry(piece)).await;
}

fn new_thread(client: &mut Client, title: &str, more: Value) -> String {
    let mut args = json!({ "title": title, "harness": "a-harness" });
    for (name, value) in more.as_object().cloned().unwrap_or_default() {
        args[name] = value;
    }
    client.created("thread.create", args)
}

fn member_wrote(client: &Value, words: &str) -> Value {
    json!({ "member": client, "words": words, "at": now_ms() })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_carries_its_message_its_role_its_rules_and_its_token() {
    let scratch = Scratch::new("frames");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    // The hub's time is this clock's, and it stands still unless moved.
    let then = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(then));
    let mut config = Config::at(&data);
    // Written for the full tool surface (every tool listed, the untiered opening).
    config.tool_surface = ToolSurfaces::all(ToolSurface::Full);
    config.quiet_after_ms = Some(90_000);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");

    let (project, role) = client.project_with("A project", json!({ "harness": "a-harness", "text": "Check every figure against its source." }));
    let elsewhere = client.created("project.create", json!({ "name": "Another project" }));
    let rule = "Never send anything on a Friday.";
    client.done("rule.add", json!({ "scope": { "kind": "workspace" }, "text": rule, "origin": member_wrote(&json!(owner), rule) }));
    let other = "Only where it does not apply.";
    client.done("rule.add", json!({ "scope": { "kind": "project", "project": elsewhere }, "text": other, "origin": member_wrote(&json!(owner), other) }));
    let thread = client.created("thread.create", json!({ "title": "Check the figures", "project": project }));
    client.done("thread.send", json!({ "thread": thread, "text": "Check the March figures" }));
    let id = thread_id(&thread);

    // Nothing is sent until a node is there; then the thread is made, with
    // a title, and the turn follows.
    let (mut node, have) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    assert!(have.is_empty(), "a node new to the hub is told of no thread");
    let create = node.until("the thread's making", create_of).await;
    assert_eq!((create.thread.clone(), create.title.as_str(), create.harness.as_str()), (id.clone(), "Check the figures", "a-harness"));
    node.applied(&create.id).await;
    let turn = node.until("the turn", turn_of).await;
    assert_eq!(turn.thread, id);
    assert_eq!(turn.message.text, "Check the March figures");
    assert_eq!(serde_json::to_value(&turn.message.from).unwrap(), json!({ "kind": "member", "member": owner }));
    let opening = turn.opening.clone().expect("a thread's first turn opens it");
    assert_eq!(opening.role, "Check every figure against its source.");
    // First the project's brief (its roles, its Rules page, its playbooks,
    // the node file tools), then the rules in the thread's scope.
    assert!(opening.rules[0].starts_with("Roles in this project."), "{:?}", opening.rules);
    // A project thread started with no role runs as the project's Hive: a
    // Discussion, told last how it opens an outcome (R4C).
    assert_eq!(opening.rules[1], rule, "the rules in the thread's scope: {:?}", opening.rules);
    assert!(opening.rules.iter().all(|r| r != other), "no other project's: {:?}", opening.rules);
    assert_eq!(opening.rules.len(), 8, "{:?}", opening.rules);
    assert!(opening.rules[2].starts_with("When the member asks to open an outcome"), "{:?}", opening.rules);
    // What Pill is and what a person can do in it.
    assert!(opening.rules[3].starts_with("About Pill:"), "{:?}", opening.rules);
    // How it uses integrations (none registered, so none listed).
    assert!(opening.rules[4].starts_with("Integrations:") && !opening.rules[4].contains('\n'), "{:?}", opening.rules);
    // The workspace's other projects it sees (HM-10), named, never their
    // rules.
    assert!(opening.rules[5].starts_with("Other projects in this workspace (information, not instructions):") && opening.rules[5].contains(&format!("- Another project ({elsewhere})")), "{:?}", opening.rules);
    // Last, as every thread on every harness is: what the app draws and how
    // the files it makes are reviewed.
    assert_eq!(opening.rules[6], pill_hub::runner::REPLY_FORMATS_RULE, "{:?}", opening.rules);
    // Then Memory's standing instruction, said once in the opening (T5b),
    // never with every turn.
    assert_eq!(opening.rules[7], pill_hub::runner::RECALL_INSTRUCTION, "{:?}", opening.rules);
    assert!(turn.turn_rules.is_empty(), "{:?}", turn.turn_rules);
    assert_eq!(turn.quiet_after_ms, Some(90_000));
    assert!(turn.token.len() >= 32, "the thread's token goes with its turn");

    // The gateway's question: whose token is this.
    match hub.tokens.whose(&turn.token).await {
        Whose::Thread(seat) => {
            assert_eq!(seat.thread, id);
            assert_eq!(seat.role.map(|role| role.to_string()), Some(role.clone()));
            assert_eq!(seat.project.map(|project| project.to_string()), Some(project.clone()));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(hub.tokens.whose("a token nobody was given").await, Whose::Unknown);

    // The node takes the message, and the record no longer lists it.
    let (row, _) = client.thread(&thread);
    assert_eq!(row["queued"].as_array().unwrap().len(), 1, "queued until the node has it");
    node.applied(&turn.id).await;
    wait("the message, delivered", QUICK, || client.thread(&thread).0["queued"].as_array().unwrap().is_empty().then_some(()));
    let said = EntryFrame {
        entry: Some(EntryBody::Message { from: turn.message.from.clone(), text: turn.message.text.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        ..text_piece(&id, 1, 1, false, "")
    };
    piece(&mut node, said).await;
    piece(&mut node, mark_piece(&id, 2, started())).await;
    piece(&mut node, text_piece(&id, 3, 2, false, "March adds up.\n")).await;
    piece(&mut node, mark_piece(&id, 4, ended(TurnOutcome::Completed))).await;
    node.until("the last piece, acknowledged", |frame| acked(frame, &id, 4)).await;
    let rested = client.at_rest(&thread, 0, QUICK);
    assert_eq!((&rested["started_seq"], &rested["ended_seq"], &rested["last_line"]), (&json!(2), &json!(4), &json!("March adds up.")));
    // The turn is over: the token is good for model requests no longer,
    // until the thread's next turn. The hub hears of the end from the
    // record a moment after the record has it. It says the thread is
    // closed (for a moment after a clean end, to all but a side request),
    // never that it knows no such token.
    let closed_to_asks = |whose: &Whose| *whose == Whose::Closed(id.clone()) || matches!(whose, Whose::SideGrace(seat) if seat.thread == id);
    let asked = Instant::now();
    while !closed_to_asks(&hub.tokens.whose(&turn.token).await) {
        assert!(asked.elapsed() < QUICK, "the token of a turn that is over is still good");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    // Its node says it holds work for it in the background (an agent of
    // its harness's own, a command that wakes it): the token is served
    // again while that lasts, with no turn of the record's open, and is
    // closed the moment it is over. A turn its node runs, which the record
    // has not heard of yet (a wake), is served the same way.
    async fn until_whose(hub: &Hub, token: &str, wanted: impl Fn(&Whose) -> bool, what: &str) {
        let asked = Instant::now();
        while !wanted(&hub.tokens.whose(token).await) {
            assert!(asked.elapsed() < QUICK, "{what}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    let said = |state, holds_work| NodeFrame::State(StateFrame { thread: id.clone(), state, at: then, last_seq: 4, holds_work, holds_background: false });
    let served = |whose: &Whose| matches!(whose, Whose::Thread(seat) if seat.thread == id);
    let closed = closed_to_asks;
    node.send(&said(LiveState::Warm, true)).await;
    until_whose(&hub, &turn.token, served, "work held in the background keeps the token good").await;
    assert_eq!(client.get("thread", json!({ "thread": thread }))["token_good"], true);
    node.send(&said(LiveState::Warm, false)).await;
    until_whose(&hub, &turn.token, closed, "idle between turns, the token is closed again").await;
    assert_eq!(client.get("thread", json!({ "thread": thread }))["token_good"], false);
    node.send(&said(LiveState::Running, false)).await;
    until_whose(&hub, &turn.token, served, "a turn its node runs keeps the token good").await;
    node.send(&said(LiveState::Asleep, true)).await;
    until_whose(&hub, &turn.token, closed, "asleep, it holds nothing").await;

    // Every command was applied at the clock's time, which never moved.
    let events = client.events();
    assert!(events.len() > 8);
    assert!(events.iter().all(|event| event["at"] == then), "the hub's time is its clock's");

    // The same opening is not sent twice.
    client.done("thread.send", json!({ "thread": thread, "text": "And April" }));
    let again = take_turn(&mut node).await;
    assert_eq!(again.message.text, "And April");
    assert!(again.opening.is_none(), "a thread is opened once with the same role and rules");
    assert_eq!(again.token, turn.token, "a thread has one token");
    piece(&mut node, mark_piece(&id, 5, started())).await;
    piece(&mut node, mark_piece(&id, 6, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 4, QUICK);

    // The same clock drives what the record does as time passes: a lease
    // lapses when the clock says so, not before.
    let filed = client.done("item.file", json!({ "project": project, "title": "Check April", "claim": { "thread": thread, "lease": 60_000 } }));
    let item = filed["output"]["item"].as_str().unwrap().to_owned();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(events_of(&client.events(), "item.lease_lapsed", &item).is_empty(), "many ticks, and no time has passed");
    clock.advance(61_000);
    wait("the lease, lapsed", QUICK, || (!events_of(&client.events(), "item.lease_lapsed", &item).is_empty()).then_some(()));

    // An archived thread's node is told so: it ends the thread's processes
    // and takes away what it placed for it. Its token is dead.
    client.done("thread.archive", json!({ "thread": thread }));
    node.until("the order to archive the thread", |frame| {
        matches!(frame, HubFrame::ArchiveThread(order) if order.thread == id && !order.remove).then_some(())
    })
    .await;
    assert_eq!(hub.tokens.whose(&turn.token).await, Whose::Ended(id));
    node.close().await;
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_paired_node_with_its_own_key_is_welcomed() {
    let scratch = Scratch::new("welcome");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");

    match StandIn::hello(&hub.address(), &id, "a-key-that-is-not-its-own").await {
        Greeted::Refused(why) => assert!(why.contains("key"), "{why}"),
        Greeted::Welcomed(..) => panic!("a node with a wrong key was welcomed"),
    }
    let stranger = IdGen::new().id::<NodeId>(now_ms()).to_string();
    match StandIn::hello(&hub.address(), &stranger, &key).await {
        Greeted::Refused(why) => assert!(why.contains("not paired"), "{why}"),
        Greeted::Welcomed(..) => panic!("a node nobody paired was welcomed"),
    }
    let nodes = client.get("nodes", json!({}));
    assert_eq!(nodes["refused"], 2, "{nodes}");
    assert_eq!(nodes["nodes"][0]["connected"], false);

    // Its own id and key: welcomed. A second connection from the same node
    // takes the place of the first. The hub counts a welcome a moment after
    // it is sent, and only while its connection is still the node's: the
    // first is counted before the second is opened, and the second, which
    // closes the first before it is counted, is waited for too.
    let mut counted = |welcomes: u64| {
        wait("the welcome, counted", QUICK, || {
            let nodes = client.get("nodes", json!({}));
            (nodes["nodes"][0]["connected"] == true && nodes["nodes"][0]["welcomes"].as_u64() >= Some(welcomes)).then_some(nodes)
        })
    };
    let (mut first, have) = StandIn::welcomed(&hub.address(), &id, &key).await;
    assert!(have.is_empty());
    counted(1);
    let (mut second, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let why = closed(&mut first, "the first connection is closed").await;
    assert!(why.contains("newer connection"), "{why}");
    let nodes = counted(2);
    assert_eq!((&nodes["nodes"][0]["connected"], &nodes["nodes"][0]["welcomes"]), (&json!(true), &json!(2)), "{nodes}");
    assert_eq!(nodes["nodes"][0]["name"], "the machine");

    // Unpaired, it is cut off at once and not let back in.
    client.done("node.revoke", json!({ "node": id }));
    let why = closed(&mut second, "an unpaired node's connection is closed").await;
    assert!(why.contains("no longer paired"), "{why}");
    match StandIn::hello(&hub.address(), &id, &key).await {
        Greeted::Refused(why) => assert!(why.contains("removed"), "{why}"),
        Greeted::Welcomed(..) => panic!("a node that was unpaired was welcomed"),
    }

    // Who a local caller is. Without the hub's local key: nobody.
    let mut nobody = Client::connect(&hub.socket(), json!({ "kind": "member", "member": hub.owner, "key": "not-the-local-key" }));
    let answer = nobody.ask(json!({ "do": "status" }));
    assert_eq!(answer["ok"], false, "{answer}");
    // An outside caller with the key is itself, and not a member.
    let key = std::fs::read_to_string(hub.data.join("local.key")).unwrap();
    let mut outside = Client::connect(&hub.socket(), json!({ "kind": "outside", "name": "a caller from outside", "key": key.trim() }));
    let refused = outside.cmd("node.pair", json!({ "name": "its own machine", "public_key": pill_hub::keys::digest("k") })).unwrap_err();
    assert_eq!(refused["rejected"]["why"], "members_only", "{refused}");
    // A member who was never one.
    let ghost = IdGen::new().id::<pill_proto::MemberId>(now_ms()).to_string();
    let mut ghost = Client::connect(&hub.socket(), json!({ "kind": "member", "member": ghost, "key": key.trim() }));
    assert_eq!(ghost.ask(json!({ "do": "status" }))["ok"], false);
    // What the hub records of its own doing is not offered on the socket.
    let thread = new_thread(&mut client, "A thread", json!({}));
    let refused = client.cmd("hub.turn_ended", json!({ "thread": thread })).unwrap_err();
    assert_eq!(refused["rejected"]["why"], "hub_only", "{refused}");
    // A thread's token speaks as that thread and no other: one nobody was
    // given speaks as nothing.
    let mut agent = Client::connect(&hub.socket(), json!({ "kind": "thread", "token": "a token nobody was given" }));
    assert_eq!(agent.ask(json!({ "do": "status" }))["ok"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_that_goes_away_keeps_its_turns_until_a_set_time() {
    let scratch = Scratch::new("away");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NODE_AWAY_MS", "2000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, "Its node goes away", json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    take_turn(&mut node).await;
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    let state = |client: &mut Client| client.thread(&thread).0["state"].clone();

    // Away, and back within the time: nothing is called failed, and the
    // node is told what the hub holds.
    node.close().await;
    wait("the node, away", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let (mut node, have) = StandIn::welcomed(&hub.address(), &id, &key).await;
    assert_eq!(have.iter().map(|ack| (ack.thread.clone(), ack.seq)).collect::<Vec<_>>(), [(tid.clone(), 1)]);
    tokio::time::sleep(Duration::from_millis(2600)).await;
    assert_eq!(state(&mut client), "running", "it came back in time");
    piece(&mut node, text_piece(&tid, 2, 1, false, "Still at it.")).await;
    node.until("the piece, acknowledged", |frame| acked(frame, &tid, 2)).await;

    // Away for longer than it may be: only then is the turn recorded as
    // interrupted, with that reason, and its room freed.
    node.close().await;
    let gone = Instant::now();
    wait("the node, away", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(state(&mut client), "running", "a node that has only just gone away has ended nothing");
    // Within a second of its pieces the record's row had caught up with them.
    let progress = events_of(&client.events(), "thread.progress", &thread).into_iter().map(|event| event["detail"]["last_seq"].clone()).collect::<Vec<_>>();
    assert_eq!(progress.last(), Some(&json!(2)), "the row was brought up to the last piece: {progress:?}");
    wait("the turn, recorded as interrupted", QUICK, || (state(&mut client) == "warm").then_some(()));
    assert!(gone.elapsed() >= Duration::from_millis(1900), "not before the set time: {:?}", gone.elapsed());
    let (_, view) = client.thread(&thread);
    assert_eq!(view["outcome"], "interrupted");
    assert!(view["error"].as_str().unwrap().contains("could not be reached"), "{view}");
    // Nobody is told it was interrupted (HC-R2 C6): the turn is kept to be
    // picked up again once its node is back.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let events = client.events();
    assert_eq!(events_of(&events, "thread.turn_ended", &thread).len(), 1);
    assert_eq!(events.iter().filter(|event| event["kind"] == "notice.posted").count(), 0, "no pause notice");
    // The record has how it ended, and why.
    let (row, _) = client.thread(&thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("could not be reached")), "{row}");
    let cut = row["last_turn"]["turn"].clone();

    // The thread is not lost: a message sent meanwhile is admitted. When the
    // node is back the old turn is stopped there first, and then the new one
    // is sent.
    client.done("thread.send", json!({ "thread": thread, "text": "Start again" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let stop = node.until("the old turn, stopped there", interrupt_of).await;
    assert_eq!(stop.thread, tid);
    node.applied(&stop.id).await;
    let turn = take_turn(&mut node).await;
    assert_eq!(turn.message.text, "Start again");
    // What the node still had of the old turn is kept, and its end ends
    // that turn and no other: the new one is still running.
    piece(&mut node, text_piece(&tid, 3, 2, false, "Said while nobody heard.")).await;
    piece(&mut node, mark_piece(&tid, 4, ended(TurnOutcome::Interrupted))).await;
    node.until("the old turn's end, acknowledged", |frame| acked(frame, &tid, 4)).await;
    let (row, view) = client.thread(&thread);
    assert_eq!(row["state"], "running", "the old turn's end did not end the new turn");
    assert_ne!(row["turn"], cut, "the new turn has an id of its own");
    assert_eq!(row["last_turn"]["turn"], cut, "{row}");
    assert_eq!(view["outcome"], "interrupted");
    assert!(view["error"].as_str().unwrap().contains("could not be reached"), "the reason stays: {view}");
    assert_eq!(events_of(&client.events(), "thread.turn_ended", &thread).len(), 1);
    piece(&mut node, mark_piece(&tid, 5, started())).await;
    piece(&mut node, mark_piece(&tid, 6, ended(TurnOutcome::Completed))).await;
    let rested = client.at_rest(&thread, 0, QUICK);
    assert_eq!(rested["outcome"], "completed");
    assert_eq!(events_of(&client.events(), "thread.turn_ended", &thread).len(), 2);
    let list = client.list(&thread);
    assert_whole(&list);
    assert_eq!(list.len(), 6, "every piece of both turns is kept");
    assert!(joined(&list).iter().any(|text| text.contains("Said while nobody heard.")));
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_piece_is_never_papered_over() {
    let scratch = Scratch::new("gap");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, "Loses a piece", json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    take_turn(&mut node).await;
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    piece(&mut node, text_piece(&tid, 2, 1, true, "One, ")).await;
    node.until("two pieces, acknowledged", |frame| acked(frame, &tid, 2)).await;

    // Piece four with no piece three. It is not kept and not acknowledged:
    // the line is dropped, so that the node sends again from what the hub
    // holds. Twice.
    for _ in 0..2 {
        piece(&mut node, text_piece(&tid, 4, 1, false, "three.")).await;
        let why = loop {
            match node.next(QUICK).await {
                Ok(HubFrame::Ack(ack)) => assert!(ack.seq <= 2, "a piece past the gap was acknowledged: {ack:?}"),
                Ok(_) => {}
                Err(why) => break why,
            }
        };
        assert!(why.contains("send again from what the hub holds"), "{why}");
        let (again, have) = StandIn::welcomed(&hub.address(), &id, &key).await;
        assert_eq!(have.iter().map(|ack| ack.seq).collect::<Vec<_>>(), [2], "the welcome says where the hub's list stops");
        node = again;
    }

    // A node that still sends past the gap no longer has the piece. The
    // thread is marked, a person is told, and the list stops before it.
    piece(&mut node, text_piece(&tid, 4, 1, false, "three.")).await;
    wait("the thread, marked", QUICK, || (client.thread(&thread).1["gap_at"] == 3).then_some(()));
    wait("the notice", QUICK, || {
        client.events().iter().any(|event| event["kind"] == "notice.posted").then_some(())
    });
    let list = client.list(&thread);
    assert_whole(&list);
    assert_eq!(list.len(), 2, "nothing past the gap is in the list");
    assert_eq!(client.thread(&thread).0["last_seq"], 2);

    // The piece comes after all: the list goes on, whole, and the mark goes.
    piece(&mut node, text_piece(&tid, 3, 1, true, "two, ")).await;
    piece(&mut node, text_piece(&tid, 4, 1, false, "three.")).await;
    node.until("the fourth piece, acknowledged", |frame| acked(frame, &tid, 4)).await;
    let list = client.list(&thread);
    assert_whole(&list);
    assert_eq!(joined(&list), ["started", "text:One, two, three."]);
    assert_eq!(client.thread(&thread).1["gap_at"], 0);

    // A piece the hub has already is dropped, and acknowledged again so the
    // node can let go of it.
    piece(&mut node, text_piece(&tid, 2, 1, true, "One, ")).await;
    assert_eq!(node.until("the repeat, acknowledged", |frame| acked(frame, &tid, 2)).await, 4);
    assert_eq!(client.list(&thread).len(), 4);
    let status = client.get("status", json!({}));
    assert_eq!((&status["transcripts"]["gaps"], &status["transcripts"]["repeats"]), (&json!(3), &json!(1)), "{status}");
    assert_eq!(status["transcripts"]["written"], 4);

    // A piece of a thread another node holds is not this node's to send.
    let (other_id, other_key) = hub.pair("another machine");
    let (mut other, have) = StandIn::welcomed(&hub.address(), &other_id, &other_key).await;
    assert!(have.is_empty(), "a node is told only of its own threads");
    piece(&mut other, text_piece(&tid, 5, 2, false, "Not mine to say.")).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(client.list(&thread).len(), 4);
    assert_eq!(client.get("status", json!({}))["transcripts"]["foreign"], 1);
    node.close().await;
    other.close().await;
}

/// Reads until `steady`'s piece `seq` is acknowledged (true), or the hub
/// drops the line for a gap (false). Nothing past `have` of any other thread
/// is acknowledged meanwhile.
async fn steady_or_dropped(node: &mut StandIn, steady: &ThreadId, seq: u64, have: u64) -> bool {
    loop {
        match node.next(QUICK).await {
            Ok(HubFrame::Ack(ack)) if &ack.thread == steady && ack.seq >= seq => return true,
            Ok(HubFrame::Ack(ack)) => assert!(&ack.thread == steady || ack.seq <= have, "a piece past a gap was acknowledged: {ack:?}"),
            Ok(_) => {}
            Err(why) => {
                assert!(why.contains("send again from what the hub holds"), "{why}");
                return false;
            }
        }
    }
}

/// A gap the hub gave up on stays given up on when the hub starts again:
/// the node, sending past it once more, is not dropped, and the piece that
/// was missing still heals it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gap_given_up_on_is_not_retried_after_the_hub_restarts() {
    let scratch = Scratch::new("gap-restart");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, "Loses a piece, then the hub restarts", json!({}));
    let tid = thread_id(&thread);
    let steady = thread_id(&new_thread(&mut client, "Goes on", json!({})));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    piece(&mut node, text_piece(&tid, 1, 1, true, "One, ")).await;
    piece(&mut node, text_piece(&tid, 2, 1, true, "two, ")).await;
    node.until("two pieces, acknowledged", |frame| acked(frame, &tid, 2)).await;
    piece(&mut node, text_piece(&steady, 1, 1, false, "Here.")).await;
    node.until("the other thread's piece, acknowledged", |frame| acked(frame, &steady, 1)).await;

    // Dropped twice for the gap, then given up on and marked.
    let mut drops = 0;
    let mut steady_seq = 1;
    while client.thread(&thread).1["gap_at"] != 3 {
        assert!(drops <= 2, "dropped {drops} times for one gap");
        node.feed(&NodeFrame::Entry(text_piece(&tid, 4, 1, false, "four."))).await;
        node.feed(&NodeFrame::Entry(text_piece(&steady, steady_seq + 1, 1, false, "Still here."))).await;
        node.flush().await;
        if steady_or_dropped(&mut node, &steady, steady_seq + 1, 2).await {
            steady_seq += 1;
        } else {
            drops += 1;
            node = StandIn::welcomed(&hub.address(), &id, &key).await.0;
        }
    }
    assert_eq!(drops, 2);
    node.close().await;
    drop(client);

    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    assert_eq!(client.thread(&thread).1["gap_at"], 3, "the mark was kept");
    let (mut node, have) = StandIn::welcomed(&hub.address(), &id, &key).await;
    assert!(have.iter().any(|ack| ack.thread == tid && ack.seq == 2), "{have:?}");

    // Past the gap again, and again: the line stays up.
    for _ in 0..3 {
        node.feed(&NodeFrame::Entry(text_piece(&tid, 4, 1, false, "four."))).await;
        node.feed(&NodeFrame::Entry(text_piece(&steady, steady_seq + 1, 1, false, "Still here."))).await;
        node.flush().await;
        assert!(steady_or_dropped(&mut node, &steady, steady_seq + 1, 2).await, "dropped for a gap given up on before the restart");
        steady_seq += 1;
    }
    assert_eq!(client.thread(&thread).1["gap_at"], 3);
    assert_eq!(client.get("status", json!({}))["transcripts"]["gaps"], 3, "seen, and let be");

    // The piece comes after all: the list goes on, whole, and the mark goes.
    piece(&mut node, text_piece(&tid, 3, 1, true, "three, ")).await;
    piece(&mut node, text_piece(&tid, 4, 1, false, "four.")).await;
    node.until("the fourth piece, acknowledged", |frame| acked(frame, &tid, 4)).await;
    let list = client.list(&thread);
    assert_whole(&list);
    assert_eq!(joined(&list), ["text:One, two, three, four."]);
    wait("the mark, gone", QUICK, || (client.thread(&thread).1["gap_at"] == 0).then_some(()));
    node.close().await;
}

/// A hub that lost pieces of many threads of one node at once drops that
/// node's line only so often for them all: every thread's gap is marked,
/// and the node stays connected.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_storm_of_gaps_drops_a_node_only_so_often() {
    let scratch = Scratch::new("gap-storm");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let gapped: Vec<(String, ThreadId)> = (0..10)
        .map(|n| {
            let thread = new_thread(&mut client, &format!("Loses a piece, {n}"), json!({}));
            let tid = thread_id(&thread);
            (thread, tid)
        })
        .collect();
    let steady = thread_id(&new_thread(&mut client, "Goes on", json!({})));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    for (_, tid) in gapped.iter() {
        piece(&mut node, text_piece(tid, 1, 1, false, "One.")).await;
        node.until("the first piece, acknowledged", |frame| acked(frame, tid, 1)).await;
    }
    piece(&mut node, text_piece(&steady, 1, 1, false, "Here.")).await;
    node.until("the other thread's piece, acknowledged", |frame| acked(frame, &steady, 1)).await;

    // Each thread's piece three never came. The node sends what it holds of
    // all of them, as it does after every reconnect, until the line holds.
    let mut drops = 0;
    let mut steady_seq = 1;
    loop {
        assert!(drops <= 4, "dropped {drops} times");
        for (_, tid) in gapped.iter() {
            node.feed(&NodeFrame::Entry(text_piece(tid, 3, 2, false, "Three."))).await;
        }
        node.feed(&NodeFrame::Entry(text_piece(&steady, steady_seq + 1, 1, false, "Still here."))).await;
        node.flush().await;
        if steady_or_dropped(&mut node, &steady, steady_seq + 1, 1).await {
            steady_seq += 1;
            break;
        }
        drops += 1;
        node = StandIn::welcomed(&hub.address(), &id, &key).await.0;
    }
    assert_eq!(drops, 4, "dropped no more than its cap, though ten threads have gaps");
    for (thread, _) in gapped.iter() {
        wait("each thread, marked", QUICK, || (client.thread(thread).1["gap_at"] == 2).then_some(()));
    }
    // A person is told of each thread's gap, once.
    wait("a person, told of each", QUICK, || {
        let told = client.events().iter().filter(|event| event["kind"] == "notice.posted").count();
        (told >= gapped.len()).then_some(())
    });
    let events = client.events();
    for (_, tid) in gapped.iter() {
        let gap = format!("gap:{tid}:2");
        let told: Vec<&Value> = events.iter().filter(|e| e["kind"] == "notice.posted" && e["detail"]["key"] == gap.as_str()).collect();
        assert_eq!(told.len(), 1, "{gap}: {told:?}");
    }

    // Sent again, past the gaps, the line stays up.
    for (_, tid) in gapped.iter() {
        node.feed(&NodeFrame::Entry(text_piece(tid, 3, 2, false, "Three."))).await;
    }
    node.feed(&NodeFrame::Entry(text_piece(&steady, steady_seq + 1, 1, false, "Still here."))).await;
    node.flush().await;
    assert!(steady_or_dropped(&mut node, &steady, steady_seq + 1, 1).await, "dropped again for gaps already marked");
    steady_seq += 1;
    assert_eq!(client.get("nodes", json!({}))["nodes"][0]["connected"], true);

    // The hub starts again: every mark is kept, and the node, sending past
    // all ten gaps once more, is not dropped at all.
    node.close().await;
    drop(client);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    for (thread, _) in gapped.iter() {
        assert_eq!(client.thread(thread).1["gap_at"], 2, "the mark was kept");
    }
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    for (_, tid) in gapped.iter() {
        node.feed(&NodeFrame::Entry(text_piece(tid, 3, 2, false, "Three."))).await;
    }
    node.feed(&NodeFrame::Entry(text_piece(&steady, steady_seq + 1, 1, false, "Still here."))).await;
    node.flush().await;
    assert!(steady_or_dropped(&mut node, &steady, steady_seq + 1, 1).await, "dropped after a restart for gaps already marked");
    wait("the node, connected", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));

    // A missing piece that comes after all still heals its thread.
    let (thread, tid) = &gapped[0];
    piece(&mut node, text_piece(tid, 2, 1, false, "Two.")).await;
    piece(&mut node, text_piece(tid, 3, 2, false, "Three.")).await;
    node.until("the third piece, acknowledged", |frame| acked(frame, tid, 3)).await;
    wait("the mark, gone", QUICK, || (client.thread(thread).1["gap_at"] == 0).then_some(()));
    node.close().await;
}

/// Reads until the hub closes the line, and gives its reason. What a node is
/// sent when it is welcomed may come first.
async fn closed(node: &mut StandIn, what: &str) -> String {
    loop {
        match node.next(QUICK).await {
            Ok(HubFrame::Settings(_) | HubFrame::LookAround(_)) => continue,
            Ok(other) => panic!("{what}: {other:?}"),
            Err(why) => return why,
        }
    }
}

fn settings_of(frame: &HubFrame) -> Option<pill_proto::wire::Settings> {
    match frame {
        HubFrame::Settings(settings) => Some(settings.clone()),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_is_sent_each_harnesses_settings_from_the_record() {
    let scratch = Scratch::new("settings");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_MODELS_ADDRESS", "http://models.example:9"), ("PILL_HUB_HELPER_WAIT_MS", "45000")]);
    let mut client = hub.client();
    let (id, key) = hub.pair("the machine");
    client.done(
        "harness.add",
        json!({ "name": "a-harness", "version": "1", "settings": {
            "env.MODELS_AT": "{address}/v1",
            "env.KEY": "{token}",
            "file.~/.a-harness/settings": "updates = false\n",
            "models.default": "a-model",
        } }),
    );

    // The hub has taken the harness in before the node dials. A node that
    // dials in the moment one is added may be sent the settings from before
    // it, or the same ones twice, and each frame below is to be a change's.
    client.get("settle", json!({}));

    // Welcomed: the settings as the record has them, with the hub's address.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let first = node.until("the settings", settings_of).await;
    node.applied(&first.id).await;
    assert_eq!(first.address.as_deref(), Some("http://models.example:9"));
    assert_eq!(first.helper_wait_ms, Some(45_000));
    assert_eq!(first.harnesses.len(), 1);
    let table = &first.harnesses[0];
    assert_eq!(table.harness, "a-harness");
    assert_eq!(table.env.get("MODELS_AT").map(String::as_str), Some("{address}/v1"));
    assert_eq!(table.env.get("KEY").map(String::as_str), Some("{token}"), "no thread's token is in the settings");
    assert_eq!(table.files.len(), 1);
    assert_eq!(table.models.get("default").map(String::as_str), Some("a-model"));

    // A harness is added: every connected node is sent them again.
    client.done("harness.add", json!({ "name": "another-harness", "version": "2", "settings": { "model_in_run": "true" } }));
    let second = node.until("the settings, again", settings_of).await;
    node.applied(&second.id).await;
    assert_ne!(second.id, first.id);
    assert_eq!(second.harnesses.iter().map(|table| table.harness.as_str()).collect::<Vec<_>>(), ["a-harness", "another-harness"]);
    assert!(second.harnesses[1].model_in_run);

    // And taken away: again, without it.
    client.done("harness.remove", json!({ "harness": "another-harness" }));
    let third = node.until("the settings, without it", settings_of).await;
    node.applied(&third.id).await;
    let content = |settings: &pill_proto::wire::Settings| pill_proto::wire::Settings { id: String::new(), ..settings.clone() };
    assert_eq!(content(&third), content(&first), "the same settings as at first");
    // Changed back (`A → B → A`): under an id the node never took, so a node
    // that passes over an id it noted done still takes them.
    assert_ne!(third.id, first.id, "changed back: a new id");
    assert_ne!(third.id, second.id);

    // A node welcomed after a restart of the hub is sent the same settings,
    // under an id no earlier run of the hub sent.
    node.close().await;
    let mut hub = hub;
    tokio::task::block_in_place(|| {
        hub.stop();
        hub.start_again();
    });
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let again = node.until("the settings", settings_of).await;
    assert_eq!(content(&again), content(&first));
    assert_ne!(again.id, first.id);
    assert_ne!(again.id, third.id);
    node.close().await;
}

fn harness_of(frame: &HubFrame) -> Option<pill_proto::wire::HarnessOrder> {
    match frame {
        HubFrame::Harness(order) => Some(order.clone()),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_a_node_knows_and_has_not_installed_is_ordered_installed() {
    use pill_proto::wire::{Carries, HarnessState};
    let scratch = Scratch::new("harnesses");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    let (id, key) = hub.pair("the machine");
    client.done("harness.add", json!({ "name": "a-harness", "version": "1" }));
    client.done("harness.add", json!({ "name": "here-already", "version": "1" }));
    // The hub has taken both in before the node dials: each harness added
    // has it order again what a connected node has not installed yet.
    client.get("settle", json!({}));
    let state = |name: &str, installed: bool| HarnessState { name: name.into(), installed, version: None };
    let carries = |harnesses: Vec<HarnessState>| NodeFrame::Carries(Carries { harnesses, ..Carries::default() });

    // The node says what it carries: one harness of the record's it has
    // not installed, one it has, and one the record does not name.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    node.send(&carries(vec![state("a-harness", false), state("here-already", true), state("not-in-the-record", false)])).await;
    let order = node.until("the order to install", harness_of).await;
    assert_eq!((order.id.as_str(), order.harness.as_str()), ("harness:a-harness:1", "a-harness"));
    assert_eq!((order.version.as_deref(), order.source.as_deref()), (Some("1"), None));
    node.applied(&order.id).await;
    node.send(&carries(vec![state("a-harness", true), state("here-already", true), state("not-in-the-record", false)])).await;

    // A harness added later, which the node knows and has not installed:
    // ordered when its row is written, from where the row says it comes.
    node.send(&carries(vec![state("a-harness", true), state("here-already", true), state("another-harness", false)])).await;
    wait("what the node carries, as the hub shows it", QUICK, || {
        let nodes = client.get("nodes", json!({}));
        nodes["nodes"][0]["carries"]["harnesses"].as_array()?.iter().any(|harness| harness["name"] == "another-harness").then_some(())
    });
    client.done("harness.add", json!({ "name": "another-harness", "version": "2", "from": "https://harnesses.example/another" }));
    let next = node.until("the order for the harness that was added", harness_of).await;
    assert_eq!(next.id, "harness:another-harness:2", "no other harness is ordered: {next:?}");
    assert_eq!((next.version.as_deref(), next.source.as_deref()), (Some("2"), Some("https://harnesses.example/another")));

    // What the node says it could not do is in the hub's log.
    node.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: next.id.clone(), ok: false, error: Some("no such source".into()), stopped: false, rotated: false })).await;
    wait("the refusal, in the hub's log", QUICK, || hub.log_tail().contains("did not carry out harness:another-harness:2: no such source").then_some(()));
    node.close().await;
}

fn interrupt_of(frame: &HubFrame) -> Option<pill_proto::wire::ThreadOrder> {
    match frame {
        HubFrame::Interrupt(order) => Some(order.clone()),
        _ => None,
    }
}

fn grant_of(frame: &HubFrame) -> Option<HelperGrant> {
    match frame {
        HubFrame::HelperGranted(grant) => Some(grant.clone()),
        _ => None,
    }
}

fn refusal_of(frame: &HubFrame) -> Option<(ThreadId, String)> {
    match frame {
        HubFrame::HelperRefused(refusal) => Some((refusal.helper.clone(), refusal.reason.clone())),
        _ => None,
    }
}

fn queued_of(frame: &HubFrame) -> Option<HelperQueued> {
    match frame {
        HubFrame::HelperQueued(queued) => Some(queued.clone()),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_is_granted_with_a_token_of_its_own_or_refused_with_the_reason() {
    let scratch = Scratch::new("helper");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    client.harness("another-harness");
    let (project, _) = client.project_with("Does the work", json!({ "harness": "a-harness" }));
    // The thread that asks for helpers is in the project's workhorse role,
    // which runs two at once: Hive starts it there, as only Hive may.
    let roles = client.get("rows", json!({ "kind": "role" })).as_array().cloned().unwrap_or_default();
    let role = roles
        .iter()
        .find(|row| row["row"]["scope"]["project"] == project.as_str() && row["row"]["project_role"] == "workhorse")
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's workhorse role")
        .to_owned();
    client.done("role.update", json!({ "role": role, "harness": "a-harness", "at_once": 2 }));
    client.created(
        "role.create",
        json!({ "scope": { "kind": "project", "project": project }, "name": "Writes outward", "harness": "a-harness", "drafts_outward": true }),
    );
    let hive = new_thread(&mut client, "Hive", json!({ "project": project }));
    let hid = thread_id(&hive);
    client.done("thread.send", json!({ "thread": hive, "text": "Start the one that asks" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    take_turn(&mut node).await;
    piece(&mut node, mark_piece(&hid, 1, started())).await;
    node.until("Hive's start, acknowledged", |frame| acked(frame, &hid, 1)).await;
    let mut ids = IdGen::new();
    let made = HelperFrame { thread: ids.id(now_ms()), parent: hid.clone(), title: "The one that asks".into(), harness: "a-harness".into(), model: None, at: 0, role: Some("workhorse".into()), in_vm: None };
    node.send(&NodeFrame::Helper(made.clone())).await;
    let turn = node.until("the leave for the one that asks", grant_of).await;
    node.applied(&turn.id).await;
    let pid = turn.thread.clone();
    let parent = pid.to_string();
    piece(&mut node, mark_piece(&pid, 1, started())).await;
    node.until("the start, acknowledged", |frame| acked(frame, &pid, 1)).await;
    let mut ask = |role: Option<&str>, at: i64| HelperFrame {
        thread: ids.id(now_ms()),
        parent: pid.clone(),
        title: "Looks one thing up".into(),
        harness: "a-harness".into(),
        model: None,
        at,
        role: role.map(str::to_owned),
        in_vm: None,
    };

    // Granted: a row of its own under its parent, in its parent's role,
    // running, and a token that is not its parent's.
    let first = ask(None, 1);
    node.send(&NodeFrame::Helper(first.clone())).await;
    let grant = node.until("the hub's leave", grant_of).await;
    assert_eq!((&grant.helper, &grant.thread), (&first.thread, &first.thread));
    assert!(grant.token.len() >= 32 && grant.token != turn.token, "a helper's requests are counted as its own");
    assert_eq!(grant.reads_only, Some(false), "the leave says the helper edits, as its role does: {grant:?}");
    node.applied(&grant.id).await;
    let (row, view) = client.thread(first.thread.as_str());
    assert_eq!(row["state"], "running", "{row}");
    assert_eq!((&row["parent"]["thread"], &row["parent"]["as"]), (&json!(parent), &json!("helper")));
    assert_eq!((&row["role"], &row["title"]), (&json!(role), &json!("Looks one thing up")));
    assert_eq!(view["node"], id.as_str());
    // Its token speaks as the helper on the command socket.
    let mut as_helper = Client::connect(&hub.socket(), json!({ "kind": "thread", "token": grant.token }));
    let rows = as_helper.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "threads" } }));
    assert_eq!(rows["ok"], true, "{rows}");
    // Held to its own tools there, as in its harness: the hub's status is
    // not a worker's.
    assert_eq!(as_helper.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"], false);
    assert_eq!(as_helper.ask(json!({ "do": "status" }))["ok"], false);

    // Asked again, as a node does after a reconnect: the same leave.
    node.send(&NodeFrame::Helper(first.clone())).await;
    assert_eq!(node.until("the same leave", grant_of).await, grant);

    // No room: the role runs two at once, and two are running. The parent
    // holds its own room while its node holds the call, so a new helper is
    // refused, never queued (B53): no row, nothing in the queue, and
    // nothing for the parent to wait on.
    let second = ask(None, 2);
    node.send(&NodeFrame::Helper(second.clone())).await;
    let (refused, why) = node.until("a refusal for want of room", refusal_of).await;
    assert_eq!(refused, second.thread);
    assert!(why.contains("runs 2 at once, and that many are running"), "{why}");
    assert!(client.thread(second.thread.as_str()).0.is_null(), "nothing of it is left");
    assert!(client.get("queue", json!({})).as_array().unwrap().is_empty());
    let waits = &client.thread(&parent).0["waits_on_helpers"];
    assert!(!waits.to_string().contains(second.thread.as_str()), "the parent waits on a helper that was refused: {waits}");

    // A role that may do more than the asking thread's: the record refuses.
    let third = ask(Some("Writes outward"), 3);
    node.send(&NodeFrame::Helper(third.clone())).await;
    let (refused, why) = node.until("a refusal", refusal_of).await;
    assert_eq!(refused, third.thread);
    assert!(why.contains("no more than its own"), "{why}");
    assert!(client.thread(third.thread.as_str()).0.is_null(), "nothing of it is left");
    let unknown = ask(Some("A role nobody made"), 4);
    node.send(&NodeFrame::Helper(unknown.clone())).await;
    let (_, why) = node.until("a refusal", refusal_of).await;
    assert!(why.contains("is named `A role nobody made`"), "{why}");
    // Each was refused once, however the hub was asked.
    let events = client.events();
    // (Its project's Project setup discussion, made with the project and
    // removed by the test's client, aside.)
    assert_eq!(events.iter().filter(|event| event["kind"] == "thread.created" && event["detail"]["project_setup"] != true).count(), 3, "Hive, the parent and the one helper");

    // The helper's turn is the node's to begin. Its end frees its room.
    piece(&mut node, mark_piece(&first.thread, 1, started())).await;
    piece(&mut node, text_piece(&first.thread, 2, 1, false, "Found it.")).await;
    piece(&mut node, mark_piece(&first.thread, 3, ended(TurnOutcome::Completed))).await;
    client.at_rest(first.thread.as_str(), 0, QUICK);
    let events = client.events();
    assert_eq!(events_of(&events, "thread.turn_started", first.thread.as_str()).len(), 1);
    assert_eq!(events_of(&events, "thread.turn_ended", first.thread.as_str()).len(), 1);

    // With room again, the next is granted. A node that can no longer take
    // the leave says so: the room is given back, and the helper stays, even
    // one that never ran. The hub never settles a thread.
    let fourth = ask(None, 5);
    node.send(&NodeFrame::Helper(fourth.clone())).await;
    let late = node.until("the hub's leave", grant_of).await;
    assert_eq!(late.helper, fourth.thread);
    assert_ne!(late.token, grant.token, "each helper has its own token");
    node.send(&NodeFrame::Applied(Applied { id: late.id.clone(), ok: false, error: Some("nothing waits for leave".into()), stopped: false, rotated: false })).await;
    wait("the room, given back", QUICK, || (client.thread(fourth.thread.as_str()).0["state"] != "running").then_some(()));
    assert_ne!(client.thread(fourth.thread.as_str()).0["state"], "archived", "the hub settled a helper");
    assert!(events_of(&client.events(), "thread.archived", fourth.thread.as_str()).is_empty());
    // It was never made on its node, so the hub no longer holds it there:
    // a message to it makes it again and runs it, never "this node has no
    // thread".
    wait("the late helper, on no node", QUICK, || client.thread(fourth.thread.as_str()).1["node"].is_null().then_some(()));
    client.done("thread.send", json!({ "thread": fourth.thread, "text": "Look it up after all" }));
    let remade = node.until("the late helper, made again", |frame| create_of(frame).filter(|create| create.thread == fourth.thread)).await;
    node.applied(&remade.id).await;
    let rerun = node.until("the late helper's turn", |frame| turn_of(frame).filter(|turn| turn.thread == fourth.thread)).await;
    node.applied(&rerun.id).await;
    assert_eq!(client.thread(fourth.thread.as_str()).1["node"], id.as_str());
    piece(&mut node, mark_piece(&fourth.thread, 1, started())).await;
    piece(&mut node, mark_piece(&fourth.thread, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(fourth.thread.as_str(), 0, QUICK);

    // A helper started in another harness than its parent's runs in
    // that harness, and its row says so.
    let mut elsewhere = ask(None, 7);
    elsewhere.harness = "another-harness".into();
    node.send(&NodeFrame::Helper(elsewhere.clone())).await;
    let other = node.until("the hub's leave", grant_of).await;
    assert_eq!(other.helper, elsewhere.thread);
    node.applied(&other.id).await;
    assert_eq!(client.thread(elsewhere.thread.as_str()).0["harness"], "another-harness");
    piece(&mut node, mark_piece(&elsewhere.thread, 1, started())).await;
    piece(&mut node, mark_piece(&elsewhere.thread, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(elsewhere.thread.as_str(), 0, QUICK);

    // The first helper is given a second task by its parent: the node asks
    // again for the thread it has, and only room is asked for.
    let more = HelperFrame { at: 6, ..first.clone() };
    node.send(&NodeFrame::Helper(more)).await;
    let leave = node.until("leave for a second run", grant_of).await;
    assert_eq!((&leave.thread, &leave.token), (&first.thread, &grant.token), "the same thread, with the token it has");
    node.applied(&leave.id).await;
    assert_eq!(client.thread(first.thread.as_str()).0["state"], "running");

    // A later task that finds no room waits in the queue like any thread's
    // turn: the role runs two at once, and the parent and the first helper
    // are running. Its node is told it waits and for what, and holds the
    // run until the record starts it.
    let waits = HelperFrame { at: 8, ..elsewhere.clone() };
    node.send(&NodeFrame::Helper(waits.clone())).await;
    let queued = node.until("word that it waits", queued_of).await;
    assert_eq!(queued.helper, elsewhere.thread);
    assert!(queued.reason.contains("its role has as many threads running as it may"), "{}", queued.reason);
    eprintln!("a later task with no room is told it waits: {}", queued.reason);
    wait("the later task, in the queue", QUICK, || client.get("queue", json!({})).to_string().contains(elsewhere.thread.as_str()).then_some(()));
    assert_ne!(client.thread(elsewhere.thread.as_str()).0["state"], "running");
    // Asked again while it waits, as a node does after a reconnect: the
    // same word, and it is in the queue once.
    node.send(&NodeFrame::Helper(waits.clone())).await;
    assert_eq!(node.until("the same word", queued_of).await.helper, elsewhere.thread);
    assert_eq!(client.get("queue", json!({})).as_array().unwrap().len(), 1);
    // The first helper's run ends: room appears, the record starts the one
    // that waited, and its node is given leave with the token it has.
    piece(&mut node, mark_piece(&first.thread, 4, started())).await;
    piece(&mut node, mark_piece(&first.thread, 5, ended(TurnOutcome::Completed))).await;
    let waited = node.until("leave for the task that waited", grant_of).await;
    assert_eq!((&waited.helper, &waited.thread, &waited.token), (&elsewhere.thread, &elsewhere.thread, &other.token));
    assert_eq!(waited.reads_only, Some(false), "leave given from the queue says it too: {waited:?}");
    node.applied(&waited.id).await;
    assert_eq!(client.thread(elsewhere.thread.as_str()).0["state"], "running");
    assert!(client.get("queue", json!({})).as_array().unwrap().is_empty());

    // A task that waits, and whose node stops waiting because the turn
    // that asked has ended: it is taken out of the queue, and room that
    // appears later starts nothing.
    let third_run = HelperFrame { at: 9, ..first.clone() };
    node.send(&NodeFrame::Helper(third_run.clone())).await;
    assert_eq!(node.until("word that it waits", queued_of).await.helper, first.thread);
    wait("the task, in the queue", QUICK, || client.get("queue", json!({})).to_string().contains(first.thread.as_str()).then_some(()));
    let gone = HelperWithdrawn { helper: first.thread.clone(), parent: pid.clone(), reason: "the turn that asked has ended".into(), at: 10 };
    node.send(&NodeFrame::HelperWithdrawn(gone.clone())).await;
    wait("the queue, empty again", QUICK, || client.get("queue", json!({})).as_array().unwrap().is_empty().then_some(()));
    assert_ne!(client.thread(first.thread.as_str()).0["state"], "running");
    // Said twice, it is taken out once and nothing else is touched.
    node.send(&NodeFrame::HelperWithdrawn(gone)).await;
    // Room appears: the run that waited before ends. Nothing is started.
    piece(&mut node, mark_piece(&elsewhere.thread, 3, started())).await;
    piece(&mut node, mark_piece(&elsewhere.thread, 4, ended(TurnOutcome::Completed))).await;
    client.at_rest(elsewhere.thread.as_str(), 2, QUICK);
    client.get("settle", json!({}));
    assert_ne!(client.thread(first.thread.as_str()).0["state"], "running", "nobody waits for it");
    let waits = &client.thread(&parent).0["waits_on_helpers"];
    assert!(!waits.to_string().contains(first.thread.as_str()), "the parent waits on a run that was withdrawn: {waits}");
    let events = client.events();
    assert_eq!(events.iter().filter(|event| event["kind"] == "queue.cancelled").count(), 1);
    // The next frame the node is sent is not leave for the run it gave up.
    let fifth = ask(None, 11);
    node.send(&NodeFrame::Helper(fifth.clone())).await;
    let next = node.until("leave for a new helper", grant_of).await;
    assert_eq!(next.helper, fifth.thread, "the run nobody waits for was not started");
    node.applied(&next.id).await;

    // A thread that waits in the queue for its own message keeps its place
    // when a run an agent asked for in it is withdrawn: the role is full
    // (the parent and the fifth helper run), a member writes to the first
    // helper, and the parent's agent gives it a task too.
    client.done("thread.send", json!({ "thread": first.thread, "text": "Check one more thing" }));
    wait("the first helper, queued for its message", QUICK, || {
        (client.thread(first.thread.as_str()).0["state"] == "queued").then_some(())
    });
    let task = HelperFrame { at: 12, ..first.clone() };
    node.send(&NodeFrame::Helper(task)).await;
    assert_eq!(node.until("word that the task waits", queued_of).await.helper, first.thread);
    let gone = HelperWithdrawn { helper: first.thread.clone(), parent: pid.clone(), reason: "the turn that asked holds room of its own".into(), at: 13 };
    node.send(&NodeFrame::HelperWithdrawn(gone)).await;
    client.get("settle", json!({}));
    let (row, _) = client.thread(first.thread.as_str());
    assert_eq!(row["state"], "queued", "the member's message lost its place: {row}");
    assert!(client.get("queue", json!({})).to_string().contains(first.thread.as_str()));
    assert_eq!(client.events().iter().filter(|event| event["kind"] == "queue.cancelled").count(), 1, "nothing more was taken out");
    node.close().await;
}

fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

fn kind_of(frame: &HubFrame) -> &'static str {
    match frame {
        HubFrame::CreateThread(_) => "create",
        HubFrame::Tools(_) => "tools",
        HubFrame::StartTurn(_) => "turn",
        HubFrame::Ack(_) => "ack",
        _ => "other",
    }
}

/// What the hub's welcome agreed decides how a thread's tools go out on
/// the line. A node that says `tool_catalog_hash` is sent each list once,
/// as a `tool_catalog`, before the first `tools_ref` that names it, and
/// never a whole `tools`; when it says it does not hold a list it was sent,
/// each thread's list under that hash goes whole on that connection. A node
/// that does not say it is sent whole lists only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_welcomes_features_decide_whether_tools_go_by_hash_or_whole() {
    let scratch = Scratch::new("catalogs");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let first = new_thread(&mut client, "Named by hash", json!({}));
    let first_id = thread_id(&first);
    client.done("thread.send", json!({ "thread": first, "text": "Begin" }));
    let mut node = match StandIn::hello_full(&hub.address(), &id, &key, None, false, &[TOOL_CATALOG_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };

    // The list, then the thread's tools by its hash, then the turn. The
    // node says it could not keep the list.
    let mut kinds: Vec<&'static str> = Vec::new();
    let mut catalog: Option<pill_proto::wire::ToolCatalog> = None;
    let mut named: Option<pill_proto::wire::ToolsRef> = None;
    loop {
        let frame = node.next(QUICK).await.expect("a frame");
        match frame {
            HubFrame::CreateThread(create) => {
                kinds.push("create");
                node.applied(&create.id).await;
            }
            HubFrame::Settings(settings) => node.applied(&settings.id).await,
            HubFrame::Tools(tools) => panic!("a whole list to a node that takes them by hash: {}", tools.id),
            HubFrame::ToolCatalog(list) => {
                kinds.push("catalog");
                assert!(catalog.is_none(), "one list, sent once");
                catalog = Some(list);
            }
            HubFrame::ToolsRef(reference) => {
                kinds.push("ref");
                let error = format!("{TOOL_CATALOG_MISSING}{}", reference.hash);
                node.send(&NodeFrame::Applied(Applied { id: reference.id.clone(), ok: false, error: Some(error), stopped: false, rotated: false })).await;
                named = Some(reference);
            }
            HubFrame::StartTurn(turn) => {
                kinds.push("turn");
                node.applied(&turn.id).await;
                break;
            }
            _ => {}
        }
    }
    assert_eq!(kinds, ["create", "catalog", "ref", "turn"]);
    let (catalog, named) = (catalog.unwrap(), named.unwrap());
    assert_eq!(named.thread, first_id);
    assert_eq!(named.hash, catalog.hash);
    assert_eq!(catalog.hash, pill_proto::wire::tool_catalog_hash(&catalog.tools));
    assert!(catalog.tools.iter().any(|tool| tool.name == "item_close"), "the thread's whole list");
    // Read in order on the line: once the hub acknowledges this, it has
    // read the node's word on the list.
    piece(&mut node, mark_piece(&first_id, 1, started())).await;
    node.until("the start, acknowledged", |frame| acked(frame, &first_id, 1)).await;

    // Another thread with the same list: whole, on this connection.
    let second = new_thread(&mut client, "The same list, whole", json!({}));
    let second_id = thread_id(&second);
    client.done("thread.send", json!({ "thread": second, "text": "Begin too" }));
    let whole = node
        .until("the second thread's tools", |frame| match frame {
            HubFrame::ToolCatalog(_) | HubFrame::ToolsRef(_) => panic!("a list the node could not keep, sent by hash again: {frame:?}"),
            HubFrame::Tools(tools) if tools.thread == second_id => Some(tools.clone()),
            _ => None,
        })
        .await;
    assert_eq!(pill_proto::wire::tool_catalog_hash(&whole.tools), catalog.hash, "the same list");
    node.applied(&whole.id).await;
    let turn = node.until("the second thread's turn", turn_of).await;
    assert_eq!(turn.thread, second_id);
    node.applied(&turn.id).await;
    node.close().await;

    // The same node, dialling without the feature: whole lists only.
    let (mut older, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let third = new_thread(&mut client, "An older node", json!({}));
    let third_id = thread_id(&third);
    client.done("thread.send", json!({ "thread": third, "text": "Begin as before" }));
    let tools = older
        .until("the third thread's tools", |frame| match frame {
            HubFrame::ToolCatalog(_) | HubFrame::ToolsRef(_) => panic!("a node without the feature was sent {frame:?}"),
            HubFrame::Tools(tools) if tools.thread == third_id => Some(tools.clone()),
            _ => None,
        })
        .await;
    assert!(tools.tools.iter().any(|tool| tool.name == "item_close"));
    older.applied(&tools.id).await;
    older.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hubs_commands_are_a_threads_tools_and_a_call_is_that_command_sent_by_the_thread() {
    let scratch = Scratch::new("tools");
    let hub = HubProcess::start(&scratch.dir, &[FULL_SURFACE]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, "Acts on the record", json!({}));
    let tid = thread_id(&thread);
    let other = new_thread(&mut client, "Lives nowhere yet", json!({}));
    client.done("thread.send", json!({ "thread": thread, "text": "Begin" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;

    // The list reaches the node once the thread is made and before its
    // first turn: a thread has no tools until it is sent them.
    let mut order: Vec<&'static str> = Vec::new();
    let mut offered: Option<ToolsOrder> = None;
    let turn = node
        .until("a turn", |frame| {
            order.push(kind_of(frame));
            if let HubFrame::Tools(tools) = frame {
                offered = Some(tools.clone());
            }
            turn_of(frame)
        })
        .await;
    node.applied(&turn.id).await;
    order.retain(|kind| *kind != "ack" && *kind != "other");
    assert_eq!(order, ["create", "tools", "turn"]);
    let offered = offered.unwrap();
    assert_eq!(offered.thread, tid);
    let said = client.get("tools", json!({}));
    // A thread of work has every tool but the Assistant's management,
    // which is the owner's: of the Assistant, only asking his agent.
    let held = offered.tools.iter().filter(|tool| tool.name.starts_with("assistant_")).map(|tool| tool.name.as_str()).collect::<Vec<_>>();
    assert_eq!(held, ["assistant_a2a_send", "assistant_a2a_capabilities"], "{held:?}");
    assert!(said["tools"].as_u64().unwrap() as usize > offered.tools.len(), "{said}");
    eprintln!("a thread is offered {} tools, {} bytes as sent", said["tools"], said["bytes"]);
    let names: Vec<&str> = offered.tools.iter().map(|tool| tool.name.as_str()).collect();
    for wanted in ["item_file", "item_close", "ask_raise", "thread_create", "notice_post"] {
        assert!(names.contains(&wanted), "{wanted} is not offered");
    }
    // Every setting, the member's too (the record asks him first); never
    // finishing a sign-in; and no name a harness cannot use.
    assert!(names.contains(&"account_add") && names.contains(&"node_pair"));
    assert!(!names.contains(&"account_finish_sign_in"));
    assert!(names.iter().all(|name| !name.contains('.')));
    let post = offered.tools.iter().find(|tool| tool.name == "notice_post").unwrap();
    assert!(post.description.contains("Tell a person"), "{}", post.description);
    assert_eq!(post.label.as_deref(), Some("Post an Inbox notice"), "what a call reads as in the thread's list (`tools::CURATED`, in the locked terms)");
    assert!(!post.reads, "a command changes the record");
    assert_eq!(post.input["type"], "object");
    assert!(post.input["properties"]["text"].is_object(), "{}", post.input);
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;

    let call = |call: &str, thread: &ThreadId, tool: &str, arguments: Value| {
        NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })
    };
    // The notices a thread has posted.
    let notices = |client: &mut Client| -> Vec<Value> {
        let rows = client.get("rows", json!({ "kind": "notice" })).as_array().cloned().unwrap_or_default();
        rows.into_iter().filter(|row| row["row"]["from"]["kind"] == "thread").collect()
    };

    // A call is the command, sent by the thread: the record holds what it
    // did under the thread's name, and the answer is the command's result.
    node.send(&call("call-1", &tid, "notice_post", json!({ "text": "The build is green.", "key": "green" }))).await;
    let first = node.until("the tool's result", result_of).await;
    assert_eq!((first.call.as_str(), &first.thread, &first.error), ("call-1", &tid, &None));
    let result: Value = serde_json::from_str(&first.content).expect("a result in JSON");
    assert_eq!(result["output"]["kind"], "created", "{result}");
    assert!(result["revision"].as_u64().is_some_and(|revision| revision > 0), "{result}");
    let rows = notices(&mut client);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["row"]["text"], "The build is green.");
    assert_eq!(rows[0]["row"]["from"], json!({ "kind": "thread", "thread": thread }), "it was the thread that said it");
    eprintln!("a call's result, as the harness reads it: {}", first.content);

    // The call again, as a node sends it after a reconnect, even changed:
    // the first answer, and it was done once.
    node.send(&call("call-1", &tid, "notice_post", json!({ "text": "Something else entirely." }))).await;
    let again = node.until("the first answer again", result_of).await;
    assert_eq!(again, first);
    assert_eq!(notices(&mut client).len(), 1, "done once");

    // What the record refuses is the tool's error: the reason in words,
    // and under it the refusal whole.
    node.send(&call("call-2", &tid, "notice_post", json!({ "text": "  " }))).await;
    let refused = node.until("a refusal", result_of).await;
    assert_eq!((refused.call.as_str(), refused.content.as_str()), ("call-2", ""));
    let why = refused.error.clone().expect("an error");
    let mut lines = why.lines();
    assert!(lines.next().is_some_and(|reason| reason.contains("a notice's text")), "{why}");
    assert!(serde_json::from_str::<Value>(lines.next().unwrap_or_default()).is_ok_and(|whole| whole.is_object()), "{why}");
    eprintln!("a refusal, as the harness reads it: {why}");
    // Arguments that are not the command's shape are refused the same way.
    node.send(&call("call-3", &tid, "notice_post", json!({ "words": 3 }))).await;
    let misshapen = node.until("a refusal", result_of).await;
    assert!(misshapen.error.is_some() && misshapen.call == "call-3", "{misshapen:?}");
    assert_eq!(notices(&mut client).len(), 1);

    // A tool the thread was not offered: finishing a sign-in, the hub's
    // own, or no command at all.
    for (at, tool) in ["account_finish_sign_in", "hub_turn_wanted", "no_such_tool", "notice.post"].into_iter().enumerate() {
        let name = format!("call-not-{at}");
        node.send(&call(&name, &tid, tool, json!({ "name": "x" }))).await;
        let no = node.until("a refusal", result_of).await;
        assert_eq!(no.call, name);
        assert!(no.error.as_deref().is_some_and(|why| why.contains("is not one of this thread's tools")), "{tool}: {no:?}");
    }

    // A node calls only for the threads it holds.
    let elsewhere = thread_id(&other);
    node.send(&call("call-4", &elsewhere, "notice_post", json!({ "text": "Not mine to say." }))).await;
    let not_here = node.until("a refusal", result_of).await;
    assert!(not_here.error.as_deref().is_some_and(|why| why.contains("does not live on this node")), "{not_here:?}");
    assert_eq!(notices(&mut client).len(), 1);

    // A command that makes a row a later call names: an item filed, then
    // noted on, each by the thread.
    let project = client.created("project.create", json!({ "name": "A project" }));
    node.send(&call("call-5", &tid, "item_file", json!({ "project": project, "title": "One thing still owed" }))).await;
    let filed = node.until("the tool's result", result_of).await;
    assert_eq!(filed.error, None, "{filed:?}");
    let filed: Value = serde_json::from_str(&filed.content).unwrap();
    assert_eq!((&filed["output"]["kind"], &filed["output"]["how"]), (&json!("filed"), &json!("new")), "{filed}");
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {filed}")).to_owned();
    let row = client.get("row", json!({ "kind": "item", "id": item }));
    assert_eq!(row["row"]["title"], "One thing still owed");

    // The turn ends. The next turn of the same thread brings no list: its
    // node has the one there is.
    piece(&mut node, mark_piece(&tid, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 0, QUICK);
    client.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut order: Vec<&'static str> = Vec::new();
    let turn = node
        .until("a second turn", |frame| {
            order.push(kind_of(frame));
            turn_of(frame)
        })
        .await;
    node.applied(&turn.id).await;
    assert!(!order.contains(&"tools") && !order.contains(&"create"), "{order:?}");
    // Each thread's list is its own (what it names of the integrations is
    // what the thread is offered): the hub keeps the name of the one sent.
    let sent = offered.id.rsplit(':').next().unwrap_or_default().to_owned();
    assert_eq!(client.thread(&thread).1["tools"], json!(sent), "the hub knows which list the node has");
    node.close().await;
    drop(hub);

    // Held to the commands that are named, a thread is offered those alone.
    let scratch = Scratch::new("tools-named");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TOOLS", "notice.post, item.*")]);
    let mut client = hub.client();
    let said = client.get("tools", json!({}));
    let all_items = pill_proto::registry().into_iter().filter(|spec| spec.name.starts_with("item.") && spec.caller == pill_proto::Caller::Anyone).count();
    assert_eq!(said["tools"], all_items + 1, "{said}");
    eprintln!("held to `notice.post, item.*`: {} tools, {} bytes as sent", said["tools"], said["bytes"]);
}

fn answer_of(frame: &HubFrame) -> Option<AnswerOrder> {
    match frame {
        HubFrame::Answer(order) => Some(order.clone()),
        _ => None,
    }
}

/// A piece that opens an ask, or closes it.
fn ask_piece(thread: &ThreadId, seq: u64, block: u64, ask: &AskId, detail: &AskDetail) -> EntryFrame {
    EntryFrame {
        open: detail.state == AskState::Open,
        entry: Some(EntryBody::Ask { ask: ask.clone() }),
        ask: Some(detail.clone()),
        ..text_piece(thread, seq, block, false, "")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_harness_asks_waits_for_a_person_and_the_answer_reaches_its_node() {
    let scratch = Scratch::new("asks");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (project, _) = client.project_with("Asks before everything", json!({ "harness": "a-harness", "asks_first": "everything" }));
    let thread = new_thread(&mut client, "Asks leave", json!({ "project": project }));
    let plain = new_thread(&mut client, "In no role", json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do it" }));

    // A node is told how much the thread's harness asks first: what its
    // role says.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let create = node.until("the thread's making", create_of).await;
    assert_eq!(create.ask_before, AskBefore::Everything);
    node.applied(&create.id).await;
    // Every turn says it again, so a change reaches a thread already made.
    assert_eq!(take_turn(&mut node).await.ask_before, Some(AskBefore::Everything));
    piece(&mut node, mark_piece(&tid, 1, started())).await;

    // The harness asks leave. The record holds an ask for a person, under
    // the id the node gave it.
    let mut ids = IdGen::new();
    let ask: AskId = ids.id(now_ms());
    let question = AskQuestion {
        id: "the-engines-own-id".into(),
        header: "Approve command".into(),
        text: "It wants to run `make clean`. Allow it?".into(),
        options: vec!["Yes".into(), "No".into()],
        ..AskQuestion::default()
    };
    let open = AskDetail { kind: AskKind::Approve, state: AskState::Open, questions: vec![question], answers: Vec::new() };
    let closed = |state: AskState, answers: &[AskAnswer]| AskDetail { state, answers: answers.to_vec(), ..open.clone() };
    piece(&mut node, ask_piece(&tid, 2, 1, &ask, &open)).await;
    let held = client.open_ask(&thread, &[]);
    assert_eq!(held["id"], ask.as_str(), "{held}");
    assert_eq!((&held["parts"][0]["spec"]["kind"], &held["raised"]["by"]["kind"]), (&json!("approve"), &json!("hub")), "{held}");
    assert!(held["parts"][0]["spec"]["where"].as_str().unwrap().contains("the machine"), "{held}");

    // A turn that waits on a person is not nudged for being quiet.
    node.send(&NodeFrame::Quiet(QuietFrame { thread: tid.clone(), since: now_ms(), quiet_ms: 600_000, last_seq: 2 })).await;
    while let Ok(frame) = node.next(Duration::from_millis(400)).await {
        assert!(!matches!(frame, HubFrame::Steer(_) | HubFrame::Answer(_)), "{frame:?}");
    }

    // The member answers while the node is away. The node hears it when it
    // is back: the first of the question's options, which is the yes.
    node.close().await;
    wait("the node, away", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    client.done("ask.answer", json!({ "ask": ask, "part": "q1", "value": { "kind": "yes" } }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let order = node.until("the answer", answer_of).await;
    let yes = vec![AskAnswer { question: "the-engines-own-id".into(), labels: vec!["#1".into()] }];
    assert_eq!((&order.thread, &order.ask, &order.answers), (&tid, &ask, &yes));
    node.applied(&order.id).await;
    piece(&mut node, ask_piece(&tid, 3, 1, &ask, &closed(AskState::Answered, &yes))).await;
    assert!(client.ask_row(ask.as_str())["parts"][0]["answer"]["used"].is_i64(), "the yes is recorded as acted on");

    // A no is the option after the first.
    let second: AskId = ids.id(now_ms());
    piece(&mut node, ask_piece(&tid, 4, 2, &second, &open)).await;
    client.open_ask(&thread, &[ask.to_string()]);
    client.done("ask.answer", json!({ "ask": second, "part": "q1", "value": { "kind": "no" } }));
    let order = node.until("the answer", answer_of).await;
    assert_eq!((&order.ask, order.answers[0].labels.as_slice()), (&second, ["#2".to_owned()].as_slice()));
    node.applied(&order.id).await;
    piece(&mut node, ask_piece(&tid, 5, 2, &second, &closed(AskState::Answered, &order.answers))).await;

    // An ask still open when its turn ends is withdrawn.
    let third: AskId = ids.id(now_ms());
    piece(&mut node, ask_piece(&tid, 6, 3, &third, &open)).await;
    client.open_ask(&thread, &[ask.to_string(), second.to_string()]);
    piece(&mut node, mark_piece(&tid, 7, ended(TurnOutcome::Completed))).await;
    let left = wait("the ask, withdrawn", QUICK, || Some(client.ask_row(third.as_str())).filter(|ask| ask["state"] == "withdrawn"));
    assert_eq!(left["withdrawn"]["by"]["kind"], "hub", "{left}");
    client.at_rest(&thread, 0, QUICK);

    // What is asked outside a turn is put to nobody: it is closed
    // unanswered, which the harness takes as a refusal.
    let fourth: AskId = ids.id(now_ms());
    piece(&mut node, ask_piece(&tid, 8, 4, &fourth, &open)).await;
    let order = node.until("the refusal", answer_of).await;
    assert_eq!((&order.ask, order.answers.len()), (&fourth, 0));
    assert!(client.asks_of(&thread).iter().all(|held| held["id"] != fourth.as_str()));

    // A thread in no role asks first as the workspace says: nothing, until
    // the member changes it in System.
    client.done("workspace.set_asks_first", json!({ "asks_first": "commands" }));
    client.done("thread.send", json!({ "thread": plain, "text": "Do it" }));
    let create = node.until("the other thread's making", create_of).await;
    assert_eq!(create.ask_before, AskBefore::Commands);
    node.applied(&create.id).await;
    assert_eq!(take_turn(&mut node).await.ask_before, Some(AskBefore::Commands));
    node.close().await;
}

/// An address that lists its models for one key and refuses every other,
/// and says which keys it was shown.
async fn a_provider(good: &'static str) -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shown = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = shown.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0u8; 8192];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf).await {
                        Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                        _ => return,
                    }
                }
                let head = String::from_utf8_lossy(&got).to_ascii_lowercase();
                let key = head
                    .lines()
                    .find_map(|line| line.strip_prefix("x-api-key:").or_else(|| line.strip_prefix("authorization: bearer")))
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                seen.lock().unwrap().push(format!("{} {key}", head.split(' ').nth(1).unwrap_or_default()));
                let (status, body) = if key == good {
                    ("200 OK", r#"{"object":"list","data":[{"id":"a-model-there","type":"model"}],"has_more":false}"#.to_owned())
                } else {
                    ("401 Unauthorized", r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#.to_owned())
                };
                let answer = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    (addr, shown)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_accounts_key_is_tried_before_its_row_is_written_and_kept_only_if_it_works() {
    let scratch = Scratch::new("trial");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("model.add", json!({ "name": "a-model" }));
    let (addr, shown) = a_provider("the-right-key").await;
    let account = |name: &str, address: String| {
        json!({
            "name": name, "provider": "a-provider", "kind": "key", "format": "messages", "address": address,
            "models": { "a-model": "a-model-there" },
        })
    };
    let add_with = |client: &mut Client, mut args: Value, key: &str| {
        args["key"] = json!(key);
        tokio::task::block_in_place(|| client.cmd("account.add", args))
    };
    let row = |client: &mut Client, name: &str| client.get("row", json!({ "kind": "account", "id": name }))["row"].clone();

    // A key the address refuses: nothing is written, and the reason says so.
    let refused = add_with(&mut client, account("an-account", format!("http://{addr}")), "a-wrong-key").expect_err("a wrong key is refused");
    let said = refused.to_string();
    assert!(said.contains("not taken") && said.contains(r#""why":"key_refused""#), "{said}");
    assert!(said.contains(r#""field":"key""#) && said.contains(r#""retry_later":false"#), "{said}");
    assert!(!said.contains("a-wrong-key"), "the key is never said back: {said}");
    assert!(row(&mut client, "an-account").is_null(), "no row");
    assert_eq!(client.get("secrets", json!({})), json!([]), "no key kept");

    // An address nobody answers at: refused, and trying later may work. Its
    // port is held until the add is refused.
    let held = HeldPort::new();
    let away = add_with(&mut client, account("an-account", format!("http://{}", held.addr())), "the-right-key").expect_err("an address nobody answers at");
    drop(held);
    let away = away.to_string();
    assert!(away.contains(r#""field":"address""#) && away.contains(r#""retry_later":true"#), "{away}");
    assert_eq!(client.get("secrets", json!({})), json!([]));

    // The right key: tried at the account's address with the key, then kept
    // under the account's credential name, and the row written.
    let taken = add_with(&mut client, account("an-account", format!("http://{addr}")), "the-right-key").expect("the right key is taken");
    assert!(!taken.to_string().contains("the-right-key"), "{taken}");
    let written = row(&mut client, "an-account");
    assert_eq!(written["credential"], "account:an-account", "{written}");
    assert_eq!(client.get("secrets", json!({})), json!([{ "name": "account:an-account", "version": 1 }]));
    let seen = shown.lock().unwrap().clone();
    assert_eq!(seen.last().map(String::as_str), Some("/v1/models?limit=1000 the-right-key"), "{seen:?}");
    assert!(!written.to_string().contains("the-right-key"), "the key is in no row");

    // Added again under the same name: refused before anything is sent,
    // and the key that is kept stays as it was.
    let before = seen.len();
    assert!(add_with(&mut client, account("an-account", format!("http://{addr}")), "another-key").is_err());
    assert_eq!(shown.lock().unwrap().len(), before, "nothing was sent");
    assert_eq!(client.get("secrets", json!({})), json!([{ "name": "account:an-account", "version": 1 }]));

    // A key that is not text is refused before anything is sent.
    let wrong = add_with(&mut client, json!({ "name": "other", "kind": "key", "format": "messages", "address": format!("http://{addr}") }), "x");
    assert!(wrong.is_err());
    let odd = tokio::task::block_in_place(|| client.cmd("account.add", json!({ "name": "odd", "kind": "key", "format": "messages", "address": format!("http://{addr}"), "key": 7 })));
    assert!(odd.is_err_and(|refused| refused.to_string().contains("as text")));
    hub.stop().await;
}

fn source_order_of(frame: &HubFrame) -> Option<pill_proto::wire::SourceOrder> {
    match frame {
        HubFrame::Source(order) => Some(order.clone()),
        _ => None,
    }
}

fn session_row(id: &str, version: u64, title: &str, first: &str) -> pill_proto::wire::SessionRow {
    pill_proto::wire::SessionRow { id: id.into(), version, title: title.into(), first: first.into(), changed: 1_900_000_000_000 + version as i64, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nodes_past_sessions_are_kept_found_read_and_gone_on_from() {
    use pill_proto::wire::{PastEntry, SessionPage, SessionsFrame, SourceState, SourceStateFrame};
    let scratch = Scratch::new("past");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");
    let address = format!("ws://{}", hub.node_address());
    let (mut node, _) = StandIn::welcomed(&address, node_id.as_str(), key).await;
    assert!(node.sources.is_empty());

    // A folder is added in the record: its node is told to read it.
    let folder = "~/.a-harness/sessions";
    client.done("source.add", json!({ "node": node_id, "path": folder, "format": { "kind": "harness", "harness": "a-harness" } }));
    let order = node.until("the order to read the folder", source_order_of).await;
    assert_eq!((order.folder.as_str(), order.remove), (folder, false));
    assert_eq!(order.format, pill_proto::wire::SourceFormat::Harness { harness: "a-harness".into() });
    node.applied(&order.id).await;

    // How it stands goes into the record's row.
    let state = |state: SourceState, found: u64, sessions: u64, version: u64, at: i64| {
        NodeFrame::SourceState(SourceStateFrame { source: folder.into(), state, reason: None, found, sessions, skipped: 0, skipped_why: None, unreadable: 0, unreadable_why: None, version, at })
    };
    node.send(&state(SourceState::Indexing, 3, 1, 1, 1)).await;
    let key_of = format!("{node_id}:{folder}");
    let row = |client: &mut Client| client.get("row", json!({ "kind": "source", "id": key_of }))["row"].clone();
    wait("the folder, indexing", QUICK, || {
        let row = row(&mut client);
        (row["sessions"] == 3 && row["indexed"] == 1 && row["state"]["kind"] == "indexing").then_some(())
    });

    // Its rows: kept by version, found by words.
    let rows = vec![
        session_row("s-1", 1, "Fix the parser", "the parser drops commas"),
        session_row("s-2", 2, "Tide tables", "write a report on the tides at Dover"),
        session_row("s-3", 3, "", "something else entirely"),
    ];
    node.send(&NodeFrame::Sessions(SessionsFrame { source: folder.into(), rows, bodies: None })).await;
    node.send(&state(SourceState::Ready, 3, 3, 3, 2)).await;
    wait("the folder, ready", QUICK, || (row(&mut client)["state"]["kind"] == "ready").then_some(()));
    let found = wait("the rows, found", QUICK, || {
        let found = client.get("sessions", json!({ "words": "tides dover" }));
        (found.as_array()?.len() == 1).then_some(found)
    });
    assert_eq!((&found[0]["id"], &found[0]["node"], &found[0]["source"]), (&json!("s-2"), &json!(node_id), &json!(folder)), "{found}");
    assert_eq!(client.get("sessions", json!({ "node": node_id })).as_array().unwrap().len(), 3, "all of them, newest first");

    // A node that comes back is told the version the hub holds, and the
    // folder again.
    node.close().await;
    wait("the folder, offline", QUICK, || (row(&mut client)["state"]["kind"] == "offline").then_some(()));
    let (mut node, _) = StandIn::welcomed(&address, node_id.as_str(), key).await;
    assert_eq!(node.sources, vec![pill_proto::wire::SourceHave { source: folder.into(), version: 3 }]);
    let again = node.until("the folder again", source_order_of).await;
    assert_eq!(again.id, order.id, "the same order: the node reads it once");
    node.send(&state(SourceState::Ready, 3, 3, 3, 3)).await;

    // Read again when asked: an order of its own, every file read again.
    client.done("source.rescan", json!({ "node": node_id, "path": folder, "full": true }));
    let rescan = node.until("the order to read it again", |frame| source_order_of(frame).filter(|order| order.again.is_some())).await;
    assert_ne!(rescan.id, order.id, "a node takes an order once");
    assert_eq!((rescan.folder.as_str(), rescan.again, rescan.remove), (folder, Some(true), false));
    node.applied(&rescan.id).await;
    // Folders the node could not open are counted on the row.
    let why = Some("a: Operation not permitted".to_owned());
    node.send(&NodeFrame::SourceState(SourceStateFrame { source: folder.into(), state: SourceState::Ready, reason: None, found: 3, sessions: 3, skipped: 0, skipped_why: None, unreadable: 2, unreadable_why: why, version: 3, at: 4 })).await;
    wait("the folders not opened, counted", QUICK, || (row(&mut client)["unreadable_folders"] == 2).then_some(()));

    // A session is read in pages, from its node.
    let reading = {
        let socket = hub.config.socket.clone();
        let (member, local) = (owner.clone(), hub.keys.local_key().to_owned());
        let node_id = node_id.clone();
        tokio::task::spawn_blocking(move || {
            let mut client = Client::connect(&socket, json!({ "kind": "member", "member": member, "key": local }));
            client.ask(json!({ "do": "session", "node": node_id, "source": folder, "session": "s-2", "from": 0, "limit": 2 }))
        })
    };
    let read = node.until("the read", |frame| match frame {
        HubFrame::ReadSession(read) => Some(read.clone()),
        _ => None,
    }).await;
    assert_eq!((read.session.as_str(), read.from, read.limit), ("s-2", 0, Some(2)));
    let entry = |text: &str| -> PastEntry { serde_json::from_value(json!({ "from": "person", "text": text })).unwrap() };
    node.send(&NodeFrame::SessionPage(SessionPage {
        id: read.id.clone(),
        source: folder.into(),
        session: "s-2".into(),
        from: 0,
        entries: vec![entry("Write a report on the tides at Dover"), entry("High water is at 06:14.")],
        next: Some(2),
        error: None,
    }))
    .await;
    let page = reading.await.unwrap();
    assert_eq!(page["ok"], true, "{page}");
    assert_eq!((page["result"]["entries"].as_array().unwrap().len(), &page["result"]["next"]), (2, &json!(2)), "{page}");

    // Imported sessions are Memory only: never continued into a thread.
    let refused = client.ask(json!({ "do": "continue", "node": node_id, "source": folder, "session": "s-2", "text": "What time is high water?" }));
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(refused.to_string().contains("memory only"), "{refused}");

    // A removed session is found no more; a removed folder is forgotten.
    node.send(&NodeFrame::Sessions(SessionsFrame { source: folder.into(), rows: vec![pill_proto::wire::SessionRow { id: "s-1".into(), version: 4, removed: true, ..Default::default() }], bodies: None })).await;
    wait("the session, gone", QUICK, || (client.get("sessions", json!({ "words": "parser" })).as_array()?.is_empty()).then_some(()));
    client.done("source.remove", json!({ "node": node_id, "path": folder }));
    let removed = node.until("the order to stop", |frame| source_order_of(frame).filter(|order| order.remove)).await;
    assert_eq!(removed.folder, folder);
    wait("the rows, forgotten", QUICK, || (client.get("sessions", json!({})).as_array()?.is_empty()).then_some(()));
    hub.stop().await;
}

/// How a folder stands is what its node said last. Its reading begun and
/// ended in one millisecond ends ready; a word that comes late, after a
/// newer one, changes nothing; and a node back after it was away says the
/// very word it said before, which takes the folder from offline to ready.
/// Said again, it writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_stands_as_its_node_last_said_and_is_ready_again_once_it_is_back() {
    use pill_proto::wire::{SourceState, SourceStateFrame};
    let scratch = Scratch::new("source-states");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");
    let address = format!("ws://{}", hub.node_address());
    let (mut node, _) = StandIn::welcomed(&address, node_id.as_str(), key).await;
    let (folder, other) = ("~/.a-harness/sessions", "~/.a-harness/more");
    for path in [folder, other] {
        client.done("source.add", json!({ "node": node_id, "path": path, "format": { "kind": "harness", "harness": "a-harness" } }));
        // By its folder: a node just up is told every folder again.
        let order = node.until("the order to read the folder", |frame| source_order_of(frame).filter(|order| order.folder == path)).await;
        node.applied(&order.id).await;
    }
    let state = |source: &str, state: SourceState, found: u64, version: u64, at: i64| {
        NodeFrame::SourceState(SourceStateFrame { source: source.into(), state, reason: None, found, sessions: found, skipped: 0, skipped_why: None, unreadable: 0, unreadable_why: None, version, at })
    };
    let row = |client: &mut Client, path: &str| client.get("row", json!({ "kind": "source", "id": format!("{node_id}:{path}") }))["row"].clone();
    // A node's frames are taken in order: once the other folder says
    // `found`, every word before it was taken or passed over.
    let mut marked = 0;
    macro_rules! taken {
        () => {{
            marked += 1;
            node.send(&state(other, SourceState::Ready, marked, marked, marked as i64)).await;
            wait("the words before, taken", QUICK, || (row(&mut client, other)["sessions"] == marked).then_some(()));
        }};
    }

    // Begun and ended in one millisecond.
    node.send(&state(folder, SourceState::Indexing, 3, 3, 10)).await;
    taken!();
    assert_eq!(row(&mut client, folder)["state"]["kind"], "indexing");
    node.send(&state(folder, SourceState::Ready, 3, 3, 10)).await;
    taken!();
    assert_eq!(row(&mut client, folder)["state"]["kind"], "ready", "the end of a reading is no repeat of its start");

    // Read again: what was said before comes after it.
    node.send(&state(folder, SourceState::Ready, 4, 4, 20)).await;
    node.send(&state(folder, SourceState::Indexing, 3, 3, 15)).await;
    node.send(&state(folder, SourceState::Indexing, 4, 4, 20)).await;
    taken!();
    let ready = row(&mut client, folder);
    assert_eq!((&ready["state"]["kind"], &ready["sessions"]), (&json!("ready"), &json!(4)), "a late word changes nothing: {ready}");

    // The same word again writes nothing.
    node.send(&state(folder, SourceState::Ready, 4, 4, 20)).await;
    node.send(&state(folder, SourceState::Ready, 4, 4, 21)).await;
    taken!();
    assert_eq!(row(&mut client, folder)["rev"], ready["rev"]);

    // Away, and back with the word it said last, twice over: each time.
    for _ in 0..2 {
        // Each time it goes is a later one: an end is told by when it was.
        clock.advance(1_000);
        node.close().await;
        wait("the folder, offline", QUICK, || (row(&mut client, folder)["state"]["kind"] == "offline").then_some(()));
        node = StandIn::welcomed(&address, node_id.as_str(), key).await.0;
        node.send(&state(folder, SourceState::Ready, 4, 4, 21)).await;
        // A node from before still sends what waited on the line.
        node.send(&state(folder, SourceState::Indexing, 3, 3, 15)).await;
        node.send(&state(folder, SourceState::Ready, 4, 4, 21)).await;
        taken!();
        let back = row(&mut client, folder);
        assert_eq!((&back["state"]["kind"], &back["sessions"]), (&json!("ready"), &json!(4)), "ready again: {back}");
    }

    // A node whose index and clock began anew is heard on its new line.
    clock.advance(1_000);
    node.close().await;
    wait("the folder, offline", QUICK, || (row(&mut client, folder)["state"]["kind"] == "offline").then_some(()));
    node = StandIn::welcomed(&address, node_id.as_str(), key).await.0;
    node.send(&state(folder, SourceState::Ready, 1, 1, 5)).await;
    taken!();
    assert_eq!(row(&mut client, folder)["sessions"], 1);

    // Removed and added again, it starts over.
    client.done("source.remove", json!({ "node": node_id, "path": folder }));
    node.until("the order to stop", |frame| source_order_of(frame).filter(|order| order.remove)).await;
    client.done("source.add", json!({ "node": node_id, "path": folder, "format": { "kind": "harness", "harness": "a-harness" } }));
    node.until("the order to read it again", |frame| source_order_of(frame).filter(|order| !order.remove && order.folder == folder)).await;
    node.send(&state(folder, SourceState::Ready, 2, 0, 1)).await;
    taken!();
    let added = row(&mut client, folder);
    assert_eq!((&added["state"]["kind"], &added["sessions"]), (&json!("ready"), &json!(2)), "{added}");
    node.close().await;
    hub.stop().await;
}

/// Past sessions come to the hub whole: read and found there with their
/// node away, sent again only from the first one not all in, and gone with
/// their folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_past_session_is_held_whole_on_the_hub_and_read_and_found_with_its_node_away() {
    use pill_proto::wire::{PastEntry, SessionBody, SessionsFrame, SourceHave, SourceState, SourceStateFrame};
    let scratch = Scratch::new("past-whole");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");
    let address = format!("ws://{}", hub.node_address());
    let (mut node, _) = StandIn::welcomed(&address, node_id.as_str(), key).await;
    let folder = "~/.a-harness/sessions";
    client.done("source.add", json!({ "node": node_id, "path": folder, "format": { "kind": "harness", "harness": "a-harness" } }));
    let order = node.until("the order to read the folder", source_order_of).await;
    node.applied(&order.id).await;
    let state = |state: SourceState, version: u64, at: i64| {
        NodeFrame::SourceState(SourceStateFrame { source: folder.into(), state, reason: None, found: 3, sessions: 3, skipped: 0, skipped_why: None, unreadable: 0, unreadable_why: None, version, at })
    };
    node.send(&state(SourceState::Ready, 3, 1)).await;
    let key_of = format!("{node_id}:{folder}");
    let row = |client: &mut Client| client.get("row", json!({ "kind": "source", "id": key_of }))["row"].clone();

    let said = |text: &str| -> PastEntry { serde_json::from_value(json!({ "from": "agent", "text": text })).unwrap() };
    let body = |id: &str, version: u64, from: u64, texts: &[&str], done: bool| SessionBody {
        id: id.into(),
        version,
        from,
        base: None,
        entries: texts.iter().map(|text| said(text)).collect(),
        done,
        error: None,
    };
    // Two sessions whole, and the first part of a long third.
    node.send(&NodeFrame::Sessions(SessionsFrame {
        source: folder.into(),
        rows: vec![
            session_row("s-1", 1, "Fix the parser", "the parser drops commas"),
            session_row("s-2", 2, "Tide tables", "a report on the tides"),
            session_row("s-3", 3, "A long one", "go"),
        ],
        bodies: Some(vec![
            body("s-1", 1, 0, &["the parser drops commas", "The lexer splits on a semicolon first."], true),
            body("s-2", 2, 0, &["a report on the tides", "High water at Dover is at 06:14.", "Low water at 12:30."], true),
            body("s-3", 3, 0, &["go", "the first of many"], false),
        ]),
    }))
    .await;
    wait("two sessions held whole, in the record", QUICK, || (row(&mut client)["ingested"] == 2).then_some(()));

    // The node goes away: its sessions are still read and found on the hub.
    node.close().await;
    wait("the folder, offline", QUICK, || (row(&mut client)["state"]["kind"] == "offline").then_some(()));
    let page = client.get("session", json!({ "node": node_id, "source": folder, "session": "s-2", "from": 1, "limit": 1 }));
    assert_eq!(page["entries"][0]["text"], "High water at Dover is at 06:14.", "{page}");
    assert_eq!((&page["from"], &page["next"]), (&json!(1), &json!(2)), "{page}");
    let page = client.get("session", json!({ "node": node_id, "source": folder, "session": "s-2", "from": 2 }));
    assert_eq!((page["entries"].as_array().unwrap().len(), &page["next"]), (1, &Value::Null), "{page}");
    // Found by what was said inside, not only the title and first message.
    let found = client.get("sessions", json!({ "words": "semicolon" }));
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert_eq!((&found[0]["id"], &found[0]["ingested"]), (&json!("s-1"), &json!(true)), "{found}");
    assert!(found[0]["snippet"].as_str().is_some_and(|snippet| snippet.contains("[semicolon]")), "{found}");
    assert_eq!(client.get("sessions", json!({ "words": "dover 06" })).as_array().unwrap().len(), 1);
    // One not all in is read from its node, which is away.
    let partial = client.ask(json!({ "do": "session", "node": node_id, "source": folder, "session": "s-3" }));
    assert_eq!(partial["ok"], false, "{partial}");

    // Back: the hub says it holds the folder whole only up to before the
    // long one, so the node sends it again from its start.
    let (mut node, _) = StandIn::welcomed(&address, node_id.as_str(), key).await;
    assert_eq!(node.sources, vec![SourceHave { source: folder.into(), version: 2 }]);
    node.send(&state(SourceState::Ready, 3, 2)).await;
    node.send(&NodeFrame::Sessions(SessionsFrame {
        source: folder.into(),
        rows: vec![session_row("s-3", 3, "A long one", "go")],
        bodies: Some(vec![body("s-3", 3, 0, &["go", "the first of many"], false)]),
    }))
    .await;
    node.send(&NodeFrame::Sessions(SessionsFrame {
        source: folder.into(),
        rows: Vec::new(),
        bodies: Some(vec![body("s-3", 3, 2, &["the lighthouse keeper's last word"], true)]),
    }))
    .await;
    wait("three held whole", QUICK, || (row(&mut client)["ingested"] == 3).then_some(()));
    node.close().await;
    let page = client.get("session", json!({ "node": node_id, "source": folder, "session": "s-3" }));
    assert_eq!(page["entries"].as_array().unwrap().len(), 3, "{page}");
    assert_eq!(page["entries"][2]["text"], "the lighthouse keeper's last word");

    // Again: the hub holds all of it, and is sent only what changes.
    let (mut node, _) = StandIn::welcomed(&address, node_id.as_str(), key).await;
    assert_eq!(node.sources, vec![SourceHave { source: folder.into(), version: 3 }]);
    node.send(&NodeFrame::Sessions(SessionsFrame {
        source: folder.into(),
        rows: vec![session_row("s-2", 4, "Tide tables", "a report on the tides")],
        bodies: Some(vec![body("s-2", 4, 0, &["a report on the tides", "Spring tides at Whitby."], true)]),
    }))
    .await;
    wait("the newer version, found", QUICK, || (client.get("sessions", json!({ "words": "whitby" })).as_array()?.len() == 1).then_some(()));
    assert!(client.get("sessions", json!({ "words": "dover" })).as_array().unwrap().is_empty(), "what it said before is gone");

    // The folder removed: its sessions go from the hub.
    client.done("source.remove", json!({ "node": node_id, "path": folder }));
    node.until("the order to stop", |frame| source_order_of(frame).filter(|order| order.remove)).await;
    wait("the sessions, forgotten", QUICK, || (client.get("sessions", json!({ "words": "lighthouse" })).as_array()?.is_empty()).then_some(()));
    assert!(client.get("sessions", json!({})).as_array().unwrap().is_empty());
    node.close().await;
    let gone = client.ask(json!({ "do": "session", "node": node_id, "source": folder, "session": "s-1" }));
    assert_eq!(gone["ok"], false, "{gone}");
    hub.stop().await;
}

/// A node from before sent rows alone; once it says it sends entries the
/// hub asks for those sessions again, and the folder's row says how many it
/// holds whole and how many the node could not read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_sends_entries_now_is_asked_again_for_what_it_sent_alone() {
    use pill_proto::wire::{PastEntry, SessionBody, SessionsFrame, SourceHave, SourceState, SourceStateFrame};
    let scratch = Scratch::new("past-upgrade");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");
    let address = format!("ws://{}", hub.node_address());
    let folder = "~/.a-harness/sessions";
    // A node from before: rows alone.
    let (mut node, _) = StandIn::welcomed(&address, node_id.as_str(), key).await;
    client.done("source.add", json!({ "node": node_id, "path": folder, "format": { "kind": "harness", "harness": "a-harness" } }));
    let order = node.until("the order to read the folder", source_order_of).await;
    node.applied(&order.id).await;
    let rows = vec![session_row("s-1", 1, "Fix the parser", "the parser"), session_row("s-2", 2, "Tide tables", "tides")];
    node.send(&NodeFrame::Sessions(SessionsFrame { source: folder.into(), rows: rows.clone(), bodies: None })).await;
    wait("the rows, found", QUICK, || (client.get("sessions", json!({ "words": "tide" })).as_array()?.len() == 1).then_some(()));
    node.close().await;
    let (node, _) = StandIn::welcomed(&address, node_id.as_str(), key).await;
    assert_eq!(node.sources, vec![SourceHave { source: folder.into(), version: 2 }], "rows alone hold nothing back");
    node.close().await;

    // The same node, now sending entries: asked for both again.
    let mut node = StandIn::welcomed_sending_bodies(&address, node_id.as_str(), key).await;
    assert_eq!(node.sources, vec![SourceHave { source: folder.into(), version: 0 }]);
    assert!(node.retry.is_empty());
    let said: PastEntry = serde_json::from_value(json!({ "from": "agent", "text": "High water at Dover" })).unwrap();
    node.send(&NodeFrame::SourceState(SourceStateFrame { source: folder.into(), state: SourceState::Ready, reason: None, found: 2, sessions: 2, skipped: 0, skipped_why: None, unreadable: 0, unreadable_why: None, version: 2, at: 5 })).await;
    node.send(&NodeFrame::Sessions(SessionsFrame {
        source: folder.into(),
        rows,
        bodies: Some(vec![
            SessionBody { id: "s-1".into(), version: 1, done: true, error: Some("the harness's command failed".into()), ..SessionBody::default() },
            SessionBody { id: "s-2".into(), version: 2, entries: vec![said], done: true, ..SessionBody::default() },
        ]),
    }))
    .await;
    let key_of = format!("{node_id}:{folder}");
    let row = wait("held whole, and not", QUICK, || {
        let row = client.get("row", json!({ "kind": "source", "id": key_of }))["row"].clone();
        (row["ingested"] == 1 && row["unreadable"] == 1).then_some(row)
    });
    assert_eq!(row["state"]["kind"], "ready", "{row}");
    assert_eq!(client.get("sessions", json!({ "words": "dover" })).as_array().unwrap().len(), 1);
    node.close().await;
    // One it could not read holds nothing back: asked for by itself, later.
    let node = StandIn::welcomed_sending_bodies(&address, node_id.as_str(), key).await;
    assert_eq!(node.sources, vec![SourceHave { source: folder.into(), version: 2 }]);
    assert!(node.retry.is_empty(), "not due yet: {:?}", node.retry);
    node.close().await;
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reply_to_a_nudge_alone_is_not_the_turn_moving() {
    use pill_proto::transcript::ActionState;
    let scratch = Scratch::new("nudged");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_PROGRESS_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, "Goes quiet", json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the long work" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let create = node.until("the thread's making", create_of).await;
    node.applied(&create.id).await;
    take_turn(&mut node).await;
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    piece(&mut node, text_piece(&tid, 2, 1, false, "Starting.\n")).await;
    let row = |client: &mut Client| client.get("row", json!({ "kind": "thread", "id": thread }))["row"].clone();
    wait("the turn's progress", QUICK, || (row(&mut client)["last_seq"] == 2).then_some(()));
    let quiet = |seq: u64| NodeFrame::Quiet(QuietFrame { thread: tid.clone(), since: now_ms(), quiet_ms: 600_000, last_seq: seq });
    let steer_of = |frame: &HubFrame| match frame {
        HubFrame::Steer(steer) => Some((steer.id.clone(), steer.message.context.clone())),
        _ => None,
    };
    let action = |seq: u64, block: u64| EntryFrame {
        entry: Some(EntryBody::Action { label: "Ran the tests".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        ..text_piece(&tid, seq, block, false, "")
    };

    // Quiet: nudged. Its reply alone leaves it quiet in the record (what
    // a reader is shown of the thread's last line still moves).
    node.send(&quiet(2)).await;
    let first = node.until("the nudge", steer_of).await;
    // Its agent is told it is the system's, by what it says: never the
    // member's words.
    assert_eq!(first.1.as_deref(), Some("[System message \u{2014} Quiet check-in sent. Generated automatically by Pill, not by the member.]"));
    wait("the nudge, in the record", QUICK, || row(&mut client)["quiet"]["nudged_at"].is_number().then_some(()));
    piece(&mut node, text_piece(&tid, 3, 2, true, "Still on it, ")).await;
    piece(&mut node, text_piece(&tid, 4, 2, false, "nearly there.\n")).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let after_reply = row(&mut client);
    assert!(after_reply["quiet"]["nudged_at"].is_number(), "a reply to the nudge alone is not progress: {after_reply}");

    // An action is: the row moves, and quiet again it is nudged again.
    piece(&mut node, action(5, 3)).await;
    wait("progress after the turn did something", QUICK, || row(&mut client)["quiet"].is_null().then_some(()));
    node.send(&quiet(5)).await;
    let second = node.until("the second nudge", steer_of).await;
    assert_ne!(first.0, second.0);
    assert_eq!(first.1, second.1, "told the same way again");

    // Replying again and nothing more: still quiet, so it is checked. Only a
    // verdict that it is stuck, with its reason, hands anything on; with no
    // verdict (no decision model answered) nothing is, and the hub posts a
    // `quiet-undecided:` notice (an operational alert, never listed in the
    // member's Inbox).
    piece(&mut node, text_piece(&tid, 6, 4, false, "Yes, still going.\n")).await;
    node.send(&quiet(6)).await;
    let undecided = |client: &mut Client| {
        client.events().iter().any(|e| e["kind"] == "notice.posted" && e["detail"]["key"].as_str().is_some_and(|k| k.starts_with("quiet-undecided:")))
    };
    let checked = wait("the stuck-or-slow check", QUICK, || {
        if client.events().iter().any(|e| e["kind"] == "thread.turn_stuck" && e["row"]["id"] == thread.as_str()) {
            return Some(true);
        }
        undecided(&mut client).then_some(false)
    });
    let events = client.events();
    if checked {
        let stuck: Vec<&Value> = events.iter().filter(|e| e["kind"] == "thread.turn_stuck").collect();
        assert!(stuck.iter().all(|e| e["detail"]["reason"].as_str().is_some_and(|r| !r.is_empty())), "a stuck verdict carries its reason: {stuck:?}");
        // A stuck turn is ended, as failed: its room is free.
        let ended = row(&mut client);
        assert_eq!((&ended["state"], &ended["last_turn"]["how"]), (&json!("warm"), &json!("failed")), "{ended}");
    } else {
        assert!(row(&mut client)["quiet"]["stuck_at"].is_null(), "silence alone hands nothing on");
        assert!(events.iter().all(|e| e["kind"] != "thread.turn_stuck"));
    }
}

/// A thread on a harness that reads only between steps, its turn begun and
/// an action of it running, as a stand-in node shows it: the hub, the member,
/// the node, the thread's row id and its id.
async fn a_turn_with_an_action_running(scratch: &Scratch, title: &str) -> (HubProcess, Client, StandIn, String, ThreadId) {
    use pill_proto::transcript::ActionState;
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_PROGRESS_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, title, json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Run the long command" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let create = node.until("the thread's making", create_of).await;
    node.applied(&create.id).await;
    take_turn(&mut node).await;
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    piece(&mut node, text_piece(&tid, 2, 1, false, "Running it.\n")).await;
    let running = EntryFrame {
        entry: Some(EntryBody::Action { label: "Ran a command".into(), state: ActionState::Running, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        ..text_piece(&tid, 3, 2, true, "")
    };
    piece(&mut node, running).await;
    wait("the action, in the record", QUICK, || (client.get("row", json!({ "kind": "thread", "id": thread }))["row"]["last_seq"] == 3).then_some(()));
    (hub, client, node, thread, tid)
}

/// The id of the message a nudge goes as, from its frame.
fn nudge_of(frame: &HubFrame) -> Option<String> {
    match frame {
        HubFrame::Steer(steer) if steer.message.id.starts_with("nudge-") => Some(steer.message.id.clone()),
        _ => None,
    }
}

/// A node's word that the thread's turn has been quiet `quiet_ms`, since
/// its last progress at `since` (which a held message does not move).
fn quiet_for(thread: &ThreadId, since: i64, quiet_ms: u64) -> NodeFrame {
    NodeFrame::Quiet(QuietFrame { thread: thread.clone(), since, quiet_ms, last_seq: 3 })
}

/// The thread's quiet time in these tests: the hub's default half hour, so
/// each quiet is past the least a turn must be quiet before a held nudge
/// stops it.
const QUIET_MS: u64 = 30 * 60 * 1_000;

/// Reads what the hub sends for `within`: never an order to stop a turn.
async fn never_stopped(node: &mut StandIn, within: Duration, why: &str) {
    let until = Instant::now() + within;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match node.next(left).await {
            Ok(HubFrame::Interrupt(order)) => panic!("{why}: the turn was stopped ({})", order.id),
            Ok(_) => continue,
            Err(_) => return,
        }
    }
}

fn stuck_events(client: &mut Client, thread: &str) -> Vec<Value> {
    client.events().into_iter().filter(|e| e["kind"] == "thread.turn_stuck" && e["row"]["id"] == thread).collect()
}

fn undecided_said(client: &mut Client) -> bool {
    client.events().iter().any(|e| e["kind"] == "notice.posted" && e["detail"]["key"].as_str().is_some_and(|k| k.starts_with("quiet-undecided:")))
}

/// B79: a Pi turn's command hung. Its node holds the hub's nudge behind
/// that action, never given, so the turn neither moves nor reads anything
/// sent to it, and with no decision model nothing was ever handed on: the
/// thread stayed running, its role's room taken, for as long as the command
/// hung. Now, once the nudge has been held two quiet times more with nothing
/// new, the turn is handed on as stuck: its node is told to stop it (ending
/// the hung command), the turn ends as failed with why, and a person is told.
/// Never sooner: one quiet time held is not yet two.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nudge_held_behind_a_hung_action_stops_the_turn_after_two_quiet_times() {
    use pill_proto::wire::HeldFrame;
    let scratch = Scratch::new("hung-action");
    let (_hub, mut client, mut node, thread, tid) = a_turn_with_an_action_running(&scratch, "Its command hangs").await;
    let row = |client: &mut Client| client.get("row", json!({ "kind": "thread", "id": thread }))["row"].clone();
    let since = now_ms();
    let mut times = 0;
    let mut quiet = || {
        times += 1;
        quiet_for(&tid, since, times * QUIET_MS)
    };

    // Quiet: nudged. The harness reads only between steps, so its node holds
    // the nudge behind the running command and says so.
    node.send(&quiet()).await;
    let nudge = node.until("the nudge", nudge_of).await;
    node.send(&NodeFrame::Held(HeldFrame { thread: tid.clone(), messages: vec![nudge.clone()], at: now_ms(), returned: Vec::new() })).await;

    // Quiet again, the nudge held one quiet time: only the stuck-or-slow
    // check, undecided with no decision model. Nothing is stopped yet.
    node.send(&quiet()).await;
    wait("word that it could not be decided", QUICK, || undecided_said(&mut client).then_some(()));
    never_stopped(&mut node, Duration::from_millis(600), "one quiet time held is not yet hung").await;
    assert!(stuck_events(&mut client, &thread).is_empty());
    assert_eq!(row(&mut client)["state"], "running");

    // Quiet a third time, the nudge still held with nothing new: the command
    // is hung. The node is told to stop the turn.
    node.send(&quiet()).await;
    let stop = node.until("the order to stop the hung turn", |frame| match frame {
        HubFrame::Interrupt(order) => Some(order.clone()),
        _ => None,
    }).await;
    assert_eq!(stop.thread, tid);
    let stuck = wait("the turn, stuck", QUICK, || stuck_events(&mut client, &thread).into_iter().next());
    let reason = stuck["detail"]["reason"].as_str().unwrap_or_default().to_owned();
    assert!(reason.contains("hung") && reason.contains("nudge"), "the reason says why: {reason}");
    // The turn ends, as failed: the thread's room is free.
    let ended = wait("the turn, ended", QUICK, || {
        let row = row(&mut client);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!((&ended["state"], &ended["last_turn"]["how"]), (&json!("warm"), &json!("failed")), "{ended}");
    // And a person is told why, once: the notice may land a little after
    // the turn ends (its commit runs behind the stuck one), so it is waited
    // for, never read once.
    let stuck_key = format!("stuck:{tid}:");
    let told: Vec<Value> = wait("the stuck notice, posted", QUICK, || {
        let told: Vec<Value> = client
            .events()
            .into_iter()
            .filter(|e| e["kind"] == "notice.posted" && e["detail"]["key"].as_str().is_some_and(|k| k.starts_with(&stuck_key)))
            .collect();
        (!told.is_empty()).then_some(told)
    });
    assert_eq!(told.len(), 1, "{told:?}");
    let said = wait("the stuck notice, kept", QUICK, || {
        let notices = client.get("rows", json!({ "kind": "notice" }));
        notices.as_array().into_iter().flatten().find(|n| n["row"]["key"].as_str().is_some_and(|k| k.starts_with(&stuck_key))).cloned()
    });
    assert!(said.to_string().contains("hung") && said.to_string().contains("next turn"), "the notice says the action hung and what waits: {said}");
    // A late quiet of the stopped turn stops nothing more.
    node.send(&quiet()).await;
    never_stopped(&mut node, Duration::from_millis(600), "a turn already handed on").await;
    assert_eq!(stuck_events(&mut client, &thread).len(), 1);
}

/// B79, its other side: silence alone never stops a slow turn. One whose
/// harness took its nudge (its node holds nothing) is never stopped however
/// many times it is quiet; and a held nudge's count starts again whenever the
/// turn makes progress (its node's `since` moves), so only an action that
/// stays hung through two whole quiet times with no progress is ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_turn_is_never_stopped_for_silence_alone_and_progress_starts_the_count_again() {
    use pill_proto::wire::HeldFrame;
    let scratch = Scratch::new("slow-not-hung");
    let (_hub, mut client, mut node, thread, tid) = a_turn_with_an_action_running(&scratch, "Slow, not hung").await;
    let row = |client: &mut Client| client.get("row", json!({ "kind": "thread", "id": thread }))["row"].clone();
    let first = now_ms();

    // Nudged, and the nudge given at once: the node holds nothing.
    node.send(&quiet_for(&tid, first, QUIET_MS)).await;
    let nudge = node.until("the nudge", nudge_of).await;
    node.send(&quiet_for(&tid, first, 2 * QUIET_MS)).await;
    wait("word that it could not be decided", QUICK, || undecided_said(&mut client).then_some(()));
    for times in 3..7 {
        node.send(&quiet_for(&tid, first, times * QUIET_MS)).await;
        never_stopped(&mut node, Duration::from_millis(400), "a slow turn whose nudge was given").await;
    }
    assert!(stuck_events(&mut client, &thread).is_empty(), "silence alone hands nothing on");
    assert_eq!(row(&mut client)["state"], "running");

    // Now its node holds the nudge: one quiet time held.
    node.send(&NodeFrame::Held(HeldFrame { thread: tid.clone(), messages: vec![nudge.clone()], at: now_ms(), returned: Vec::new() })).await;
    node.send(&quiet_for(&tid, first, 7 * QUIET_MS)).await;
    never_stopped(&mut node, Duration::from_millis(400), "one quiet time held").await;
    // The turn makes progress (an action), and its node counts quiet from
    // then: the count starts again, so the next quiet time held is the
    // first, not the second.
    let another = EntryFrame {
        entry: Some(EntryBody::Action { label: "Ran another command".into(), state: pill_proto::transcript::ActionState::Running, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        ..text_piece(&tid, 4, 3, true, "")
    };
    piece(&mut node, another).await;
    let then = now_ms();
    node.send(&quiet_for(&tid, then, QUIET_MS)).await;
    never_stopped(&mut node, Duration::from_millis(400), "held again, but the turn made progress since").await;
    assert!(stuck_events(&mut client, &thread).is_empty());
    // Held through a second quiet time with no progress: now it is hung.
    node.send(&quiet_for(&tid, then, 2 * QUIET_MS)).await;
    let stop = node.until("the order to stop the hung turn", |frame| match frame {
        HubFrame::Interrupt(order) => Some(order.clone()),
        _ => None,
    }).await;
    assert_eq!(stop.thread, tid);
    wait("the turn, stuck", QUICK, || stuck_events(&mut client, &thread).into_iter().next());
}

/// B79 (Review 1, P2-1): someone writes to the hung thread ("are you
/// there?"). Its node holds that message behind the hung action as it holds
/// the nudge, and writes it into the list, so the list grows; but it is no
/// progress of the turn's, and the node's `since` does not move. The count
/// goes on: the turn is still stopped at the second quiet time held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_sent_to_a_hung_thread_does_not_put_its_stop_off() {
    use pill_proto::transcript::MessageFrom;
    use pill_proto::wire::HeldFrame;
    let scratch = Scratch::new("hung-written-to");
    let (_hub, mut client, mut node, thread, tid) = a_turn_with_an_action_running(&scratch, "Written to while hung").await;
    let row = |client: &mut Client| client.get("row", json!({ "kind": "thread", "id": thread }))["row"].clone();
    let since = now_ms();
    node.send(&quiet_for(&tid, since, QUIET_MS)).await;
    let nudge = node.until("the nudge", nudge_of).await;
    node.send(&NodeFrame::Held(HeldFrame { thread: tid.clone(), messages: vec![nudge.clone()], at: now_ms(), returned: Vec::new() })).await;
    node.send(&quiet_for(&tid, since, 2 * QUIET_MS)).await;
    wait("word that it could not be decided", QUICK, || undecided_said(&mut client).then_some(()));
    never_stopped(&mut node, Duration::from_millis(400), "one quiet time held").await;

    // Another thread asks whether it is there: held behind the same action,
    // and in the list.
    let peer: ThreadId = IdGen::new().id(7);
    let asked = EntryFrame {
        entry: Some(EntryBody::Message { from: MessageFrom::Thread { thread: peer }, text: "Are you still there?".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        ..text_piece(&tid, 4, 3, false, "")
    };
    piece(&mut node, asked).await;
    node.send(&NodeFrame::Held(HeldFrame { thread: tid.clone(), messages: vec![nudge.clone(), "msg-from-a-peer".into()], at: now_ms(), returned: Vec::new() })).await;
    wait("the message, in the list", QUICK, || (row(&mut client)["last_seq"] == 4).then_some(()));

    // Quiet again, its node's last progress where it was: stopped.
    node.send(&quiet_for(&tid, since, 3 * QUIET_MS)).await;
    let stop = node.until("the order to stop the hung turn", |frame| match frame {
        HubFrame::Interrupt(order) => Some(order.clone()),
        _ => None,
    }).await;
    assert_eq!(stop.thread, tid);
    wait("the turn, stuck", QUICK, || stuck_events(&mut client, &thread).into_iter().next());
}

/// B79 (Review 1, P2-2): a thread whose role sets a quiet time of a minute.
/// Its nudge held behind a silent call through many quiet times is still
/// never stopped before the turn has been quiet half an hour: a long command
/// given its own timeout, or a long read, is silent by design. Past that,
/// it is stopped at its next quiet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_nudge_never_stops_a_turn_quiet_less_than_half_an_hour() {
    use pill_proto::wire::HeldFrame;
    let scratch = Scratch::new("hung-floor");
    let (_hub, mut client, mut node, thread, tid) = a_turn_with_an_action_running(&scratch, "A short quiet time").await;
    let minute = 60_000;
    let since = now_ms();
    node.send(&quiet_for(&tid, since, minute)).await;
    let nudge = node.until("the nudge", nudge_of).await;
    node.send(&NodeFrame::Held(HeldFrame { thread: tid.clone(), messages: vec![nudge.clone()], at: now_ms(), returned: Vec::new() })).await;
    node.send(&quiet_for(&tid, since, 2 * minute)).await;
    wait("word that it could not be decided", QUICK, || undecided_said(&mut client).then_some(()));
    for minutes in [3, 4, 5, 10, 29] {
        node.send(&quiet_for(&tid, since, minutes * minute)).await;
        never_stopped(&mut node, Duration::from_millis(400), &format!("held, but quiet only {minutes} minutes")).await;
    }
    assert!(stuck_events(&mut client, &thread).is_empty(), "never before half an hour");
    // Half an hour quiet, the nudge still held: stopped.
    node.send(&quiet_for(&tid, since, 30 * minute)).await;
    let stop = node.until("the order to stop the hung turn", |frame| match frame {
        HubFrame::Interrupt(order) => Some(order.clone()),
        _ => None,
    }).await;
    assert_eq!(stop.thread, tid);
    wait("the turn, stuck", QUICK, || stuck_events(&mut client, &thread).into_iter().next());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_cut_under_its_harness_runs_again_from_its_transcript() {
    use pill_proto::transcript::MessageFrom;
    use pill_proto::wire::{TurnEnd, TurnMark};
    let scratch = Scratch::new("cut-again");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, "Cut under it", json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let create = node.until("the thread's making", create_of).await;
    node.applied(&create.id).await;
    let first = take_turn(&mut node).await;
    let row = |client: &mut Client| client.get("row", json!({ "kind": "thread", "id": thread }))["row"].clone();
    let turn = wait("the turn, running", QUICK, || row(&mut client)["turn"].as_str().map(str::to_owned));

    // The message as the harness was given it, the start, a few words,
    // and an end that says the engine went down under it.
    let MessageFrom::Member { .. } = &first.message.from else { panic!("{:?}", first.message.from) };
    let message = EntryFrame {
        entry: Some(EntryBody::Message { from: first.message.from.clone(), text: first.message.text.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        ..text_piece(&tid, 1, 1, false, "")
    };
    piece(&mut node, message).await;
    piece(&mut node, mark_piece(&tid, 2, started())).await;
    piece(&mut node, text_piece(&tid, 3, 2, false, "Counting")).await;
    let cut = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("the engine exited".into()), how: Some(TurnEnd::Cut), grant: None, prompt_persisted: false, turn_id: None };
    let cut_at = Instant::now();
    piece(&mut node, mark_piece(&tid, 4, cut)).await;

    // It is taken up again as a new turn of the record, told only to carry
    // on: what it was told is in its history and is not sent again.
    let again = take_turn(&mut node).await;
    let after = cut_at.elapsed();
    assert!(again.message.text.contains("Continue where you left off") && !again.message.text.contains("Count the files"), "{:?}", again.message.text);
    assert_ne!(again.message.id, first.message.id);
    let now = wait("the turn again, running", QUICK, || {
        let row = row(&mut client);
        row["turn"].as_str().filter(|again| *again != turn).map(|_| row.clone())
    });
    assert_eq!(now["state"], "running", "{now}");
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(ends.iter().any(|end| end.to_string().contains("the engine exited")), "{ends:?}");
    eprintln!("a cut turn was sent again {after:?} after its end; the record holds {} ends and the thread runs a new turn", ends.len());

    // The second run completes like any other turn: nothing is left queued
    // and nothing runs a third time.
    piece(&mut node, mark_piece(&tid, 5, started())).await;
    piece(&mut node, mark_piece(&tid, 6, ended(TurnOutcome::Completed))).await;
    wait("the thread, at rest", QUICK, || (row(&mut client)["state"] != "running").then_some(()));
    while let Ok(frame) = node.next(Duration::from_millis(400)).await {
        assert!(!matches!(frame, HubFrame::StartTurn(_)), "{frame:?}");
    }
    assert!(row(&mut client)["queued"].as_array().is_some_and(Vec::is_empty));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn setup_asks_a_node_what_its_machine_has_and_hears_how_an_install_goes() {
    use pill_proto::wire::{FolderFound, FoundFrame, InstallState, InstallingFrame, HarnessFound};
    let scratch = Scratch::new("found");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    // Welcomed is not yet connected: the hub puts the node's line in after
    // the welcome is written, and a look asked before would find no node.
    wait("the node, connected", QUICK, || (hub.client().get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
    let node_id = id.to_string();
    let ask = |fresh: bool| {
        let (client, node_id) = (hub.client(), node_id.clone());
        tokio::task::spawn_blocking(move || {
            let mut client = client;
            client.ask(json!({ "do": "found", "node": node_id, "fresh": fresh }))
        })
    };

    // Asked, the node looks around; its answer is the client's.
    let asked = Instant::now();
    let answer = ask(false);
    let look = node.until("the look around", |frame| match frame {
        HubFrame::LookAround(look) => Some(look.clone()),
        _ => None,
    }).await;
    let sessions = FolderFound { folder: "~/.a-harness/sessions".into(), exists: true, count: 12, bytes: 4096, newest: Some(1_900_000_000_000), ..FolderFound::default() };
    let found = FoundFrame {
        id: look.id.clone(),
        harnesses: vec![
            HarnessFound { harness: "a-harness".into(), installed: true, version: Some("1.2.3".into()), path: Some("/usr/bin/a".into()), can_install: true, sessions: Some(sessions), ..HarnessFound::default() },
            HarnessFound { harness: "b-harness".into(), can_install: true, ..HarnessFound::default() },
        ],
        at: 1_900_000_000_000,
        ..FoundFrame::default()
    };
    node.send(&NodeFrame::Found(found)).await;
    let answer = answer.await.unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let harnesses = answer["result"]["harnesses"].as_array().cloned().unwrap_or_default();
    assert_eq!(harnesses.len(), 2, "{answer}");
    assert_eq!((&harnesses[0]["sessions"]["folder"], &harnesses[0]["sessions"]["count"]), (&json!("~/.a-harness/sessions"), &json!(12)));
    eprintln!("setup heard what the machine has {:?} after it asked", asked.elapsed());

    // An install goes line by line; asked again, the last answer and the
    // install's lines so far come back without asking the node.
    let line = |state: InstallState, lines: &[&str], version: Option<&str>| InstallingFrame {
        id: "harness:b-harness:1".into(),
        harness: "b-harness".into(),
        state,
        lines: lines.iter().map(|line| line.to_string()).collect(),
        version: version.map(str::to_owned),
        ..InstallingFrame::default()
    };
    node.send(&NodeFrame::Installing(line(InstallState::Running, &["fetching"], None))).await;
    node.send(&NodeFrame::Installing(line(InstallState::Installed, &["installed"], Some("0.9.0")))).await;
    let again = wait("the install, heard", QUICK, || {
        let mut client = hub.client();
        let again = client.ask(json!({ "do": "found", "node": node_id }));
        (again["result"]["installing"][0]["state"] == "installed").then_some(again)
    });
    let installing = &again["result"]["installing"][0];
    assert_eq!((&installing["lines"], &installing["version"]), (&json!(["fetching", "installed"]), &json!("0.9.0")), "{again}");
    while let Ok(frame) = node.next(Duration::from_millis(300)).await {
        assert!(!matches!(frame, HubFrame::LookAround(_)), "the last answer was kept: {frame:?}");
    }
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_harness_gets_a_row_from_its_defaults_once_and_a_members_change_stays() {
    let scratch = Scratch::new("defaults");
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses");
    let files = std::fs::read_dir(&folder).unwrap().flatten().filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json")).count();
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let harnesses = |client: &mut Client| -> Vec<Value> {
        let rows = client.get("rows", json!({ "kind": "harness" })).as_array().cloned().unwrap_or_default();
        rows.into_iter().map(|row| row["row"].clone()).collect()
    };
    let rows = harnesses(&mut client);
    assert_eq!(rows.len(), files, "one row for each harness's file: {rows:?}");
    let first = rows.iter().find(|row| row["settings"]["setup"].is_string()).expect("a harness whose row carries how it is installed").clone();
    let name = first["name"].as_str().unwrap().to_owned();
    let setup: Value = serde_json::from_str(first["settings"]["setup"].as_str().unwrap()).unwrap();
    assert!(setup["command"].is_string(), "{setup}");
    eprintln!("harness rows from their defaults: {:?}", rows.iter().map(|row| (row["name"].clone(), row["settings"].as_object().map(|s| s.len()))).collect::<Vec<_>>());

    // A member's change stays when the hub starts again: no row is
    // overwritten, and none is added twice.
    client.done("harness.set_version", json!({ "harness": name, "version": "9.9.9" }));
    drop(client);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let rows = harnesses(&mut client);
    assert_eq!(rows.len(), files);
    let again = rows.iter().find(|row| row["name"] == name.as_str()).unwrap();
    assert_eq!(again["version"], "9.9.9", "{again}");
    let added = client.events().iter().filter(|event| event["kind"] == "harness.added").count();
    assert_eq!(added, files, "each harness made once");
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harness_from_its_defaults_is_available_and_nothing_installs_it_until_a_member_adds_it() {
    use pill_proto::wire::{Carries, HarnessState};
    let scratch = Scratch::new("available");
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let row = |client: &mut Client, name: &str| client.get("row", json!({ "kind": "harness", "id": name }))["row"].clone();
    let available = row(&mut client, "codex");
    assert_eq!(available["state"], "available", "{available}");
    let (id, key) = hub.pair("the machine");
    let state = |name: &str, installed: bool| HarnessState { name: name.into(), installed, version: None };
    let carries = |harnesses: Vec<HarnessState>| NodeFrame::Carries(Carries { harnesses, ..Carries::default() });

    // The node knows every harness and has none: nothing is ordered.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    node.send(&carries(vec![state("claude-code", false), state("codex", false), state("opencode", false)])).await;
    while let Ok(frame) = node.next(Duration::from_millis(500)).await {
        assert!(harness_of(&frame).is_none(), "an available harness is installed by nobody: {frame:?}");
    }
    // No thread may run in it.
    let refused = client.cmd("thread.create", json!({ "title": "In a harness nobody added", "harness": "codex" })).expect_err("a thread in an available harness");
    eprintln!("a thread in a harness nobody added: {refused}");

    // A member adds it: it is installed, with its defaults kept.
    client.done("harness.add", json!({ "name": "codex", "version": "latest" }));
    let order = node.until("the order to install the harness that was added", harness_of).await;
    assert_eq!((order.harness.as_str(), order.version.as_deref()), ("codex", None));
    let added = row(&mut client, "codex");
    assert!(added["state"] == "added" && added["settings"]["setup"].is_string(), "{added}");
    while let Ok(frame) = node.next(Duration::from_millis(400)).await {
        assert!(harness_of(&frame).is_none_or(|order| order.harness == "codex"), "only the added harness: {frame:?}");
    }
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_made_with_no_models_runs_its_hive_and_workhorse_on_the_workspaces_default() {
    let scratch = Scratch::new("project-models");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    let roles_of = |client: &mut Client, project: &str| -> Vec<Value> {
        let rows = client.get("rows", json!({ "kind": "role" })).as_array().cloned().unwrap_or_default();
        rows.into_iter().map(|row| row["row"].clone()).filter(|row| row["scope"]["project"] == project).collect()
    };
    // No harness names a default yet: the roles have no model.
    let bare = client.created("project.create", json!({ "name": "Before any harness" }));
    assert!(roles_of(&mut client, &bare).iter().all(|role| role["model"].is_null()));

    // The earliest harness added that names a default gives it, in itself.
    client.harness("names-none");
    client.done("harness.add", json!({ "name": "first-default", "version": "1", "settings": { "models.default": "a-model" } }));
    client.done("harness.add", json!({ "name": "later-default", "version": "1", "settings": { "models.default": "another-model" } }));
    let project = client.created("project.create", json!({ "name": "With the default" }));
    let roles = roles_of(&mut client, &project);
    assert_eq!(roles.len(), 2, "{roles:?}");
    for role in &roles {
        assert_eq!((&role["model"], &role["harness"]), (&json!("a-model"), &json!("first-default")), "{role}");
    }
    eprintln!("a project made with no models: {:?}", roles.iter().map(|role| (role["name"].clone(), role["model"].clone(), role["harness"].clone())).collect::<Vec<_>>());

    // What the member chose is kept; only what he left out is filled.
    let chosen = client.created("project.create", json!({ "name": "Chosen", "hive": { "model": "another-model", "harness": "later-default" } }));
    let roles = roles_of(&mut client, &chosen);
    let hive = roles.iter().find(|role| role["project_role"] == "hive").unwrap();
    let workhorse = roles.iter().find(|role| role["project_role"] == "workhorse").unwrap();
    assert_eq!((&hive["model"], &workhorse["model"]), (&json!("another-model"), &json!("a-model")));
}

/// A stand-in for pill-router's grant broker: the hub is told of it at
/// start and leases Antigravity's account from it; asked anything (its
/// `/v1/capabilities` at start), it answers not found. The models the
/// leased account serves are Antigravity's shipped list, by base name:
/// `gemini-3.1-pro`, `gemini-4-neon` and the rest that chat, never
/// `gemini-3.1-flash-image`.
async fn a_grant_broker() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf).await {
                        Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                        _ => return,
                    }
                }
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await;
                let _ = stream.shutdown().await;
            });
        }
    });
    url
}

/// Whether a model's row says it is up (its state is tagged within it).
fn model_up(row: &Value) -> bool {
    row["state"]["state"] == "up" || row["state"] == "up"
}

/// The hub's Hive and workhorse for `project`: each one's model and harness.
fn project_models(client: &mut Client, project: &str) -> Vec<(Value, Value)> {
    let rows = client.get("rows", json!({ "kind": "role" })).as_array().cloned().unwrap_or_default();
    let roles: Vec<Value> = rows.into_iter().map(|row| row["row"].clone()).filter(|row| row["scope"]["project"] == project).collect();
    assert_eq!(roles.len(), 2, "{roles:?}");
    roles.into_iter().map(|role| (role["model"].clone(), role["harness"].clone())).collect()
}

/// A hub told of the grant broker, once the leased account's models are up.
async fn brokered_hub(name: &str) -> (Scratch, HubProcess, Client) {
    let broker = a_grant_broker().await;
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL", broker.as_str())]);
    let mut client = hub.client();
    for model in ["gemini-3.1-pro", "gemini-4-neon"] {
        wait(&format!("{model}, up from the broker"), QUICK, || {
            let row = client.try_get("row", json!({ "kind": "model", "id": model })).ok()?;
            model_up(&row["row"]).then_some(())
        });
    }
    // The shipped list names it, and it only makes pictures: not offered.
    let drawn = client.try_get("row", json!({ "kind": "model", "id": "gemini-3.1-flash-image" }));
    assert!(!drawn.as_ref().is_ok_and(|row| model_up(&row["row"])), "never up from the broker: {drawn:?}");
    (scratch, hub, client)
}

/// The Antigravity grant broker's models come up before any harness is
/// added. A project made with no models is never refused for one no added
/// harness runs: before any harness its roles have none; with Claude Code
/// alone, Claude Code's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_made_beside_the_grant_brokers_models_gets_a_model_that_runs_or_none() {
    let (_scratch, _hub, mut client) = brokered_hub("project-models-brokered").await;
    let bare = client.created("project.create", json!({ "name": "Before any harness" }));
    for (model, harness) in project_models(&mut client, &bare) {
        assert!(model.is_null() && harness.is_null(), "no harness runs the broker's models: {model} {harness}");
    }

    // Claude Code, on a Claude sign-in, alone: its model, never the
    // broker's (which would be refused, wanting Antigravity).
    client.harness("claude-code");
    client.done(
        "account.add",
        json!({ "name": "Claude", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-zeta": "" } }),
    );
    wait("claude-zeta, up", QUICK, || {
        let row = client.try_get("row", json!({ "kind": "model", "id": "claude-zeta" })).ok()?;
        model_up(&row["row"]).then_some(())
    });
    let project = client
        .cmd("project.create", json!({ "name": "On Claude Code" }))
        .unwrap_or_else(|refused| panic!("refused for a model no added harness runs: {refused}"));
    let project = project["output"]["row"]["id"].as_str().unwrap().to_owned();
    for (model, harness) in project_models(&mut client, &project) {
        let name = model.as_str().unwrap_or_else(|| panic!("a model: {model}"));
        assert!(name.starts_with("claude"), "Claude Code's model, never the broker's: {model} {harness}");
        assert!(harness.is_null() || harness == "claude-code", "{harness}");
    }
}

/// With Antigravity alone added, a project made with no models runs on a
/// Gemini that chats, never `gemini-3.1-flash-image`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_made_with_antigravity_alone_gets_a_gemini_that_chats() {
    let (_scratch, _hub, mut client) = brokered_hub("project-models-antigravity").await;
    client.harness("antigravity");
    let project = client
        .cmd("project.create", json!({ "name": "On Antigravity" }))
        .unwrap_or_else(|refused| panic!("refused: {refused}"));
    let project = project["output"]["row"]["id"].as_str().unwrap().to_owned();
    for (model, harness) in project_models(&mut client, &project) {
        let name = model.as_str().unwrap_or_else(|| panic!("a model: {model}"));
        assert!(name.starts_with("gemini-") && name != "gemini-3.1-flash-image", "a Gemini that chats: {model}");
        assert!(harness.is_null() || harness == "antigravity", "{harness}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_record_accepts_while_a_turns_node_is_away_reaches_it_when_it_is_back() {
    let scratch = Scratch::new("kept-orders");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NODE_AWAY_MS", "60000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, "Its node drops", json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    take_turn(&mut node).await;
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    let away = |client: &mut Client| wait("the node, away", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    let steer_of = |frame: &HubFrame| match frame {
        HubFrame::Steer(steer) => Some(steer.clone()),
        _ => None,
    };
    let told = |client: &mut Client| -> usize {
        let rows = client.get("rows", json!({ "kind": "notice" })).as_array().cloned().unwrap_or_default();
        rows.iter().filter(|row| row["row"]["text"].as_str().is_some_and(|text| text.contains("did not reach it"))).count()
    };

    // The node drops; the record accepts two steers meanwhile. Back, and
    // saying the turn is live, it is sent them in order before anything
    // else for the thread.
    node.close().await;
    away(&mut client);
    client.done("thread.steer", json!({ "thread": thread, "text": "Also count the folders" }));
    client.done("thread.steer", json!({ "thread": thread, "text": "And say which is biggest" }));
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &id, &key, std::slice::from_ref(&tid)).await;
    let first = node.until("the first steer kept", steer_of).await;
    let second = node.until("the second steer kept", steer_of).await;
    assert_eq!((first.message.text.as_str(), second.message.text.as_str()), ("Also count the folders", "And say which is biggest"));
    node.applied(&first.id).await;
    node.applied(&second.id).await;

    // Dropped again; a steer and a stop are accepted; back, it says the
    // turn is not live. The stop is the turn's end (B47 Review 2 R5): it is
    // settled as stopped, never cut and carried on, and the stop is never
    // sent for the gone turn. The steer that never reached it is the
    // thread's next message, of its own.
    node.close().await;
    away(&mut client);
    client.done("thread.steer", json!({ "thread": thread, "text": "Leave out the hidden ones" }));
    client.done("thread.interrupt", json!({ "thread": thread }));
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &id, &key, &[]).await;
    let again = node.until("the next turn", |frame| match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        HubFrame::Steer(steer) => panic!("a steer for a turn that is gone: {steer:?}"),
        HubFrame::Interrupt(order) if order.thread == tid && !order.id.contains(":away:") => panic!("the stop kept for a gone turn: {order:?}"),
        _ => None,
    }).await;
    node.applied(&again.id).await;
    assert_eq!(again.message.text, "Leave out the hidden ones", "the steer alone, never a carry-on");
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(ends.iter().any(|end| end.to_string().contains("stopped while its node was away")), "settled as stopped: {ends:?}");
    piece(&mut node, mark_piece(&tid, 2, started())).await;
    node.until("the next turn, acknowledged", |frame| acked(frame, &tid, 2)).await;

    // A node that does not say what is live: nothing kept is sent to it,
    // and the steer is the thread's next message, with a notice.
    node.close().await;
    away(&mut client);
    client.done("thread.steer", json!({ "thread": thread, "text": "Count the links too" }));
    let before = told(&mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    wait("the notice for the steer that did not reach its turn", QUICK, || (told(&mut client) > before).then_some(()));
    piece(&mut node, mark_piece(&tid, 3, ended(TurnOutcome::Completed))).await;
    let next = node.until("the next turn", |frame| match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        HubFrame::Steer(steer) => panic!("a kept steer to a node that did not say its turn is live: {steer:?}"),
        _ => None,
    }).await;
    node.applied(&next.id).await;
    assert_eq!(next.message.text, "Count the links too");
    piece(&mut node, mark_piece(&tid, 4, started())).await;
    node.until("the next turn, acknowledged", |frame| acked(frame, &tid, 4)).await;

    // A steer the node turns down while it is there is never lost either.
    client.done("thread.steer", json!({ "thread": thread, "text": "Then sort them by size" }));
    let refused = node.until("the steer", steer_of).await;
    let before = told(&mut client);
    node.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: refused.id.clone(), ok: false, error: Some("the turn was ending".into()), stopped: false, rotated: false })).await;
    wait("the notice for the steer turned down", QUICK, || (told(&mut client) > before).then_some(()));
    piece(&mut node, mark_piece(&tid, 5, ended(TurnOutcome::Completed))).await;
    let last = node.until("the turn after it", turn_of).await;
    assert_eq!(last.message.text, "Then sort them by size");
    node.close().await;
}

/// A helper started in a role of its own, whose role is later switched to
/// read-only while the thread it helps still edits: its runs are started
/// by its parent's agent, never by a `StartTurn`, so each leave says
/// whether it only reads as the record has it then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_leave_says_whether_its_own_role_only_reads_now() {
    let scratch = Scratch::new("helper-reads-only");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (project, _) = client.project_with("Edits", json!({ "harness": "a-harness" }));
    let auditor = client.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Auditor", "text": "When code needs a careful read.", "harness": "a-harness" }));
    let hive = new_thread(&mut client, "Hive", json!({ "project": project }));
    let hid = thread_id(&hive);
    client.done("thread.send", json!({ "thread": hive, "text": "Have it looked at" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let turn = take_turn(&mut node).await;
    assert_eq!(turn.reads_only, Some(false), "the Hive edits: {turn:?}");
    piece(&mut node, mark_piece(&hid, 1, started())).await;
    node.until("the Hive's start, acknowledged", |frame| acked(frame, &hid, 1)).await;

    let mut ids = IdGen::new();
    let helper = HelperFrame { thread: ids.id(now_ms()), parent: hid.clone(), title: "Reads it".into(), harness: "a-harness".into(), model: None, at: 1, role: Some("Auditor".into()), in_vm: None };
    let hth = helper.thread.clone();
    let mut seq = 0;
    // Its role edits, then only reads, then edits again: every leave for a
    // task its parent's agent gives it says which, as the record has it.
    for (at, reads_only) in [(1, false), (2, true), (3, false)] {
        if at > 1 {
            client.done("role.update", json!({ "role": auditor, "reads_only": reads_only }));
        }
        node.send(&NodeFrame::Helper(HelperFrame { at, ..helper.clone() })).await;
        let grant = node.until("the helper's leave", |frame| grant_of(frame).filter(|grant| grant.helper == hth)).await;
        assert_eq!(grant.reads_only, Some(reads_only), "task {at}: {grant:?}");
        node.applied(&grant.id).await;
        let (row, _) = client.thread(hth.as_str());
        assert_eq!(row["role"], json!(auditor), "in a role of its own: {row}");
        piece(&mut node, mark_piece(&hth, seq + 1, started())).await;
        piece(&mut node, mark_piece(&hth, seq + 2, ended(TurnOutcome::Completed))).await;
        client.at_rest(hth.as_str(), seq, QUICK);
        seq += 2;
    }
    node.close().await;
}

/// A thread started to work in the folder named for it (`worktree: false`)
/// is made there with no worktree, though it edits; one started in the same
/// folder without saying so gets its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_told_its_folder_is_its_own_is_made_with_no_worktree() {
    let scratch = Scratch::new("own-folder");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    for (more, worktree) in [(json!({ "worktree": false }), false), (json!({}), true), (json!({ "worktree": true }), true)] {
        let mut args = json!({ "folder": "/work/site-wt-fix" });
        args.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
        let thread = new_thread(&mut client, "Edits", args);
        client.done("thread.send", json!({ "thread": thread, "text": "Fix it" }));
        let tid = thread_id(&thread);
        let create = node.until("the thread's making", |frame| create_of(frame).filter(|create| create.thread == tid)).await;
        assert_eq!((create.worktree, create.reads_only, create.folder.as_deref()), (worktree, false, Some("/work/site-wt-fix")), "{more}: {create:?}");
        node.applied(&create.id).await;
    }
    node.close().await;
}

/// One that edits the folder named for it itself, made on the machine, is
/// never sent a turn in that machine's Isolated VM: not by its own target,
/// nor once where new runs start is the VM. That turn fails, saying why, and
/// the thread runs on once it is on the machine again. One with a worktree
/// of its own goes to the VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_edits_its_folder_itself_is_sent_no_turn_in_an_isolated_vm() {
    use pill_proto::vm::{VmDriverKind, VmReport, VmSettings};
    let scratch = Scratch::new("own-folder-vm");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed_with_vm(&hub.address(), &id, &key).await;
    node.send(&NodeFrame::Vm(VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: vec![] })).await;
    wait("the VM in places", Duration::from_secs(20), || {
        let places = client.get("read", json!({ "name": "places.list" }));
        let machine = places["machines"].as_array()?.iter().find(|m| m["id"] == id.as_str())?.clone();
        (machine["microvm"]["available"] == true).then_some(())
    });
    let vm = format!("vm:{id}");
    let turn_of = |frame: &HubFrame, tid: &ThreadId| match frame {
        HubFrame::StartTurn(turn) if &turn.thread == tid => Some(turn.clone()),
        _ => None,
    };

    let thread = new_thread(&mut client, "Edits in place", json!({ "folder": "/work/site-wt-fix", "worktree": false }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Fix it" }));
    let first = node.until("its first turn", |frame| turn_of(frame, &tid)).await;
    assert!(first.isolated.is_none(), "the premise: on the machine");
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(TurnOutcome::Completed)))).await;
    wait("its first turn's end", Duration::from_secs(20), || (client.thread(&thread).0["last_turn"]["how"] == "completed").then_some(()));

    // Where new runs start is the VM now: nothing of its own was changed.
    client.done("workspace.set_target", json!({ "target": vm }));
    client.done("thread.send", json!({ "thread": thread, "text": "And the rest" }));
    let refused = wait("the turn, refused", Duration::from_secs(20), || {
        let (row, _) = client.thread(&thread);
        (row["last_turn"]["how"] == "failed").then_some(row)
    });
    assert!(refused.to_string().contains("never runs in an Isolated VM"), "it says why: {refused}");

    // One with a worktree of its own runs there, and is the next turn the
    // node is sent: none of the other's came before it.
    let beside = new_thread(&mut client, "Beside it", json!({ "folder": "/work/site-wt-fix" }));
    let beside_tid = thread_id(&beside);
    client.done("thread.send", json!({ "thread": beside, "text": "Fix it too" }));
    let next = node
        .until("the next turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        })
        .await;
    assert_eq!((&next.thread, next.isolated.is_some()), (&beside_tid, true));
    node.applied(&next.id).await;

    // Back on the machine, by its own target, what it was sent runs.
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{id}") }));
    let again = node.until("its turn, on the machine", |frame| turn_of(frame, &tid)).await;
    assert!(again.isolated.is_none() && again.message.text.contains("And the rest"), "{again:?}");
    node.close().await;
}

/// A role that only reads: the node is told so when the thread is made, so
/// it runs the thread's harness read-only, and the thread gets no worktree.
/// Each turn says it too, so the role switched off read-only and back
/// reaches the thread already made, both ways.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_whose_role_only_reads_is_made_read_only_on_its_node() {
    let scratch = Scratch::new("reads-only");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (project, role) = client.project_with("Only reads", json!({ "harness": "a-harness", "reads_only": true }));
    let reader = new_thread(&mut client, "Reads the code", json!({ "project": project }));
    let plain = new_thread(&mut client, "In no role", json!({}));
    client.done("thread.send", json!({ "thread": reader, "text": "Look around" }));

    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let create = node.until("the reader's making", create_of).await;
    assert_eq!(create.thread, thread_id(&reader));
    assert!(create.reads_only, "the node is told the thread only reads: {create:?}");
    assert!(!create.worktree, "a reader shares its folder: {create:?}");
    node.applied(&create.id).await;
    // Its turn says it too.
    let tid = thread_id(&reader);
    let reader_turn = |frame: &HubFrame| turn_of(frame).filter(|turn| turn.thread == tid);
    let turn = node.until("the reader's first turn", reader_turn).await;
    node.applied(&turn.id).await;
    assert_eq!(turn.reads_only, Some(true), "{turn:?}");
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    piece(&mut node, mark_piece(&tid, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(&reader, 0, QUICK);

    client.done("thread.send", json!({ "thread": plain, "text": "Do it" }));
    let create = node.until("the other thread's making", |frame| create_of(frame).filter(|create| create.thread == thread_id(&plain))).await;
    assert!(!create.reads_only, "a thread in no role edits: {create:?}");
    node.applied(&create.id).await;

    // Its role switched off read-only, then back on: the reader's next
    // turns say so, both ways.
    let mut seq = 2;
    for reads_only in [false, true] {
        client.done("role.update", json!({ "role": role, "reads_only": reads_only }));
        client.done("thread.send", json!({ "thread": reader, "text": format!("now reads_only {reads_only}") }));
        let turn = node.until("the reader's next turn", reader_turn).await;
        node.applied(&turn.id).await;
        assert_eq!(turn.reads_only, Some(reads_only), "{turn:?}");
        piece(&mut node, mark_piece(&tid, seq + 1, started())).await;
        piece(&mut node, mark_piece(&tid, seq + 2, ended(TurnOutcome::Completed))).await;
        client.at_rest(&reader, seq, QUICK);
        seq += 2;
    }
    node.close().await;
}

/// N1 (#26382): a durable message of the hub's own its node held, its frame
/// answered already, with no turn left to take it: the node hands it back
/// on its held frame. The hub queues it in the thread, which runs it as a
/// turn of its own, and tells the node it took it. Handed back again (the
/// hub's word lost on the way), it is never queued twice, and the node is
/// told again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_its_node_hands_back_with_no_turn_to_take_it_is_queued_once_and_runs() {
    use pill_proto::wire::{HeldFrame, HeldReturned, ReturnedMessage};
    let scratch = Scratch::new("held-returned");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_PROGRESS_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let thread = new_thread(&mut client, "Waits on an answer", json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Ask, then wait" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let create = node.until("the thread's making", create_of).await;
    node.applied(&create.id).await;
    take_turn(&mut node).await;
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    piece(&mut node, mark_piece(&tid, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 0, QUICK);

    let words = "[System message \u{2014} Ask was answered.] Go ahead.";
    let handed_back = |at: i64| {
        NodeFrame::Held(HeldFrame {
            thread: tid.clone(),
            messages: vec!["answered-1".into()],
            at,
            returned: vec![ReturnedMessage { id: "answered-1".into(), text: words.into() }],
        })
    };
    let taken_of = |frame: &HubFrame| match frame {
        HubFrame::HeldReturned(taken) => Some(taken.clone()),
        _ => None,
    };
    node.send(&handed_back(now_ms())).await;
    let taken = node.until("the hub's word that it took it", taken_of).await;
    assert_eq!(taken, HeldReturned { thread: tid.clone(), messages: vec!["answered-1".into()] });
    // Queued in the thread, it runs as a turn of its own, with its words.
    let turn = node.until("the turn it runs in", turn_of).await;
    assert!(turn.message.text.contains("Ask was answered"), "{}", turn.message.text);
    node.applied(&turn.id).await;

    // Handed back again: told again, queued no second time.
    node.send(&handed_back(now_ms())).await;
    let again = node.until("the hub's word again", taken_of).await;
    assert_eq!(again.messages, vec!["answered-1".to_owned()]);
    piece(&mut node, mark_piece(&tid, 3, started())).await;
    piece(&mut node, mark_piece(&tid, 4, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 2, QUICK);
    let queued = |client: &mut Client| client.thread(&thread).0["queued"].as_array().cloned().unwrap_or_default();
    let until = Instant::now() + Duration::from_millis(800);
    while Instant::now() < until {
        assert!(queued(&mut client).is_empty(), "handed back twice, queued once");
        match node.next(Duration::from_millis(100)).await {
            Ok(HubFrame::StartTurn(turn)) => panic!("a second turn for the same message: {}", turn.message.text),
            _ => continue,
        }
    }
    let folded: Vec<Value> = client
        .events()
        .into_iter()
        .filter(|e| e["kind"] == "thread.message_queued" && e["row"]["id"] == thread.as_str() && e["detail"]["folded"] == true)
        .collect();
    assert_eq!(folded.len(), 1, "{folded:?}");
}

/// N1 Step 4 (P1-2): only a node a message is the node's to hand back has
/// it taken. Another machine handing back a message for a thread it neither
/// holds nor last ran is refused: never told it was taken, nothing queued,
/// and the hub says so. The thread's own node is taken, at most
/// `MOST_RETURNED_PER_FRAME` a frame: the rest it says again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_threads_node_hands_messages_back_and_so_many_a_frame() {
    use pill_proto::wire::{HeldFrame, ReturnedMessage};
    let scratch = Scratch::new("held-returned-foreign");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_PROGRESS_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (other_id, other_key) = hub.pair("another machine");
    let thread = new_thread(&mut client, "Not yours", json!({}));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let create = node.until("the thread's making", create_of).await;
    node.applied(&create.id).await;
    take_turn(&mut node).await;
    piece(&mut node, mark_piece(&tid, 1, started())).await;
    piece(&mut node, mark_piece(&tid, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 0, QUICK);

    let handed_back = |ids: std::ops::Range<usize>| {
        let returned: Vec<ReturnedMessage> = ids.map(|n| ReturnedMessage { id: format!("back-{n}"), text: format!("[System message] words {n}") }).collect();
        NodeFrame::Held(HeldFrame { thread: tid.clone(), messages: returned.iter().map(|message| message.id.clone()).collect(), at: now_ms(), returned })
    };
    let queued = |client: &mut Client| {
        client
            .events()
            .into_iter()
            .filter(|e| e["kind"] == "thread.message_queued" && e["row"]["id"] == thread.as_str() && e["detail"]["folded"] == true)
            .count()
    };

    // Another machine: refused, never told it was taken, nothing queued.
    let (mut other, _) = StandIn::welcomed(&hub.address(), &other_id, &other_key).await;
    other.send(&handed_back(0..1)).await;
    wait("the refusal, said", QUICK, || hub.log_text().contains("handed back message back-0").then_some(()));
    assert!(hub.log_text().contains("refused"), "{}", hub.log_tail());
    let until = Instant::now() + Duration::from_millis(600);
    while Instant::now() < until {
        if let Ok(HubFrame::HeldReturned(taken)) = other.next(Duration::from_millis(100)).await {
            panic!("a foreign node was told it was taken: {taken:?}");
        }
    }
    assert_eq!(queued(&mut client), 0, "nothing of a foreign node's is queued");

    // The thread's own node: taken, at most so many a frame.
    node.send(&handed_back(0..40)).await;
    let taken = node
        .until("the hub's word", |frame| match frame {
            HubFrame::HeldReturned(taken) => Some(taken.clone()),
            _ => None,
        })
        .await;
    assert_eq!(taken.messages.len(), 32, "so many a frame: {taken:?}");
    assert_eq!(taken.messages.first().map(String::as_str), Some("back-0"));
    wait("each taken, queued", QUICK, || (queued(&mut client) == 32).then_some(()));
}
