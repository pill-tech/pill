//! A thread moved out of the project of the Agent-Managed server it ran on
//! (`itm_01MAGPJX00J6BJY9TABT2JWGJR`): the move takes the server off its
//! row, and the hub stops noting it as the machine the thread lives on, for
//! the thread moved and for each helper under it that lived there. Their
//! next turns are placed afresh, made on a machine their work reaches,
//! never sent to the server nor refused by its name. So are those of a
//! thread the hub still notes there from before it let go of one. What the
//! server had said of the thread holds nothing more: its background work is
//! let go of and its token is no longer taken; and nothing it says after
//! makes it the thread's machine again, whatever the hub notes of it by
//! then; nor does it take up a thread of another project that never ran.
//! A turn it left open there holds back none after it, nor does an idle
//! compaction of the hub's own, which is sent to no server its thread left;
//! and a rewind of the thread asks the server nothing.
//!
//! Nor is the server a machine system jobs and consults run on
//! (`itm_01MB6VKECNHSK4S16B50940VBJ`): it is sent none, and never named to
//! whoever asked, but the read-only consult of a thread of its own project
//! that it runs.
//!
//! Nor does it drive another machine's desktop
//! (`itm_01MB6F2D115A8G33NKCSGAFAGG`): told of none, it is refused when it
//! names one all the same, in the open turn of its own project's thread.
//!
//! Run with `cargo test -p pill-hub --test nodes agent_managed_moves::`.

use crate::common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::asker::{AskExtra, AskJob, Asked, Choice, JobKind};
use pill_hub::transcripts::{Host, Meta, Taken};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::cua::{ComputerUseStatus, CUA_FEATURE};
use pill_proto::remote_cua::{CuaRpcOp, CuaRpcReq, REMOTE_CUA_FEATURE};
use pill_proto::skills_mcp::{McpProxyReq, MCP_ACCESS_DENIED};
use pill_proto::transcript::{EntryBody, PeerArrival, PeerAskState, PeerDirection};
use pill_proto::vault::{VAULT_LOGIN_ANYWHERE_FEATURE, VAULT_LOGIN_FILL_FEATURE};
use pill_proto::wire::{
    AskHarness, Carries, EntryFrame, HarnessAnswer, HarnessState, Hello, HelperFrame, HubFrame, LiveState, NodeFrame, StartTurn, StateFrame, ToolCallFrame, TurnOutcome, HOLDS_BACKGROUND_FEATURE, HUB_COMPACT_FEATURE, HUB_MCP_PROXY_FEATURE,
    THREAD_ENTRY_FEATURE, WIRE_VERSION,
};
use pill_proto::{Actor, Command, Envelope, IdGen, MemberId, NodeId, Place, ThreadId};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const CLOUD: &str = "hetzner-cloud";
const TOKEN: &str = "pj_a-join-token-of-its-own";
const SERVER: &str = "Staging web";
const STUDIO_KEY: &str = "the-key-the-studio-was-given-here";
const SERVER_KEY: &str = "the-key-the-server-was-given-here";
const QUIET: Duration = Duration::from_millis(700);

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    shop: String,
    other: String,
    studio: (NodeId, StandIn),
    server: (NodeId, StandIn),
}

/// What a machine was sent of threads: each made there (whether as one that
/// moved to it), each turn's words, and the hub's own entries.
#[derive(Debug, Default, PartialEq)]
struct Sent {
    made: HashMap<ThreadId, bool>,
    turns: Vec<(ThreadId, String)>,
    /// The key of each entry the hub said of its own.
    entries: Vec<(ThreadId, String)>,
}

impl World {
    async fn start(name: &str) -> World {
        World::start_with(name, |_| {}).await
    }

    /// [`World::start`], its hub's settings changed by `set` first.
    async fn start_with(name: &str, set: impl FnOnce(&mut Config)) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(1_900_000_000_000));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        set(&mut config);
        let owner: MemberId = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock).await.unwrap();
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
        member.harness("a-harness");
        member.harness("claude-code");
        let studio: NodeId = IdGen::new().id(1);
        member.done("node.pair", json!({ "id": studio, "name": "Studio", "public_key": pill_hub::keys::digest(STUDIO_KEY) }));
        let shop = member.created("project.create", json!({ "name": "Shop" }));
        let other = member.created("project.create", json!({ "name": "Other" }));
        let ops = member.created("thread.create", json!({ "title": "Ops", "project": shop, "harness": "a-harness" }));

        // The Shop's server, joining with its attach's token.
        let digest = pill_hub::keys::digest(TOKEN);
        for (name, args) in [
            ("integration.connect", json!({ "integration_id": CLOUD, "tier": "open_source_cli" })),
            ("integration.profile_add", json!({ "integration_id": CLOUD, "name": "Work", "account_label": "ops", "capability_tier": "admin" })),
            (
                "agent_node.attach",
                json!({ "integration_id": CLOUD, "profile": "work", "label": SERVER, "purpose": "Serve the staging site", "transport": "outbound_join", "thread": ops, "integration_name": "Hetzner Cloud", "digest": digest }),
            ),
        ] {
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            hub.record.apply(Envelope::new(name, Actor::Member { member: owner.clone() }, command)).await.unwrap();
        }
        let address = format!("ws://{}", hub.node_address());
        let server: NodeId = IdGen::new().id(2);
        joins(&address, &server).await;
        let on_server = match StandIn::hello_full(&address, server.as_str(), SERVER_KEY, None, false, &["durable_steer", HOLDS_BACKGROUND_FEATURE, HUB_COMPACT_FEATURE, HUB_MCP_PROXY_FEATURE]).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let (on_studio, _) = StandIn::welcomed(&address, studio.as_str(), STUDIO_KEY).await;
        World { _scratch: scratch, hub, member, shop, other, studio: (studio, on_studio), server: (server, on_server) }
    }

    fn thread(&mut self, title: &str, project: &str, more: serde_json::Value) -> ThreadId {
        let mut args = json!({ "title": title, "project": project, "harness": "a-harness" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        thread_id(&self.member.created("thread.create", args))
    }

    fn say(&mut self, thread: &ThreadId, text: &str) {
        self.member.done("thread.send", json!({ "thread": thread, "text": text }));
    }

    fn lives_on(&self, thread: &ThreadId) -> Option<NodeId> {
        self.hub.transcripts.view(thread).and_then(|view| view.node)
    }
}

const NOT_THERE: &str = "that thread does not live on this node";
const NOT_HERE: &str = "this thread does not run at this place";
const NOT_TAKEN_THERE: &str = "it no longer runs on the machine that asked to start it";

/// What the hub answers a tool `server` calls for `thread`: its error.
async fn tool_call(server: &mut StandIn, thread: &ThreadId, call: &str) -> Option<String> {
    let frame = ToolCallFrame { call: call.into(), thread: thread.clone(), tool: "board_read".into(), arguments: json!({}), at: now_ms() };
    server.send(&NodeFrame::ToolCall(frame)).await;
    server
        .until("the call's answer", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == call => Some(result.error.clone()),
            _ => None,
        })
        .await
}

/// `server` calls a hub tool, a hosted MCP server and another machine's
/// desktop for `thread`: each refused, as of a thread not there.
async fn calls_nothing_for(server: &mut StandIn, thread: &ThreadId, call: &str) {
    assert_eq!(tool_call(server, thread, call).await.as_deref(), Some(NOT_THERE));
    let message = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/list" });
    server.send(&NodeFrame::McpProxyReq(McpProxyReq { call_id: call.into(), thread: thread.clone(), server: IdGen::new().id(3), session_id: None, message, expects_reply: true })).await;
    let mcp = server
        .until("the MCP call's answer", |frame| match frame {
            HubFrame::McpProxyReply(reply) if reply.call_id == call => Some(reply.clone()),
            _ => None,
        })
        .await;
    assert_eq!(mcp.error.as_deref(), Some(NOT_HERE));
    let said = mcp.message.unwrap();
    assert_eq!((&said["id"], &said["error"]["code"]), (&json!(7), &json!(MCP_ACCESS_DENIED)), "{said}");
    server.send(&NodeFrame::CuaRpcReq(CuaRpcReq { req_id: call.into(), thread: thread.clone(), target: None, turn_mark: None, op: CuaRpcOp::ListTools })).await;
    let cua = server
        .until("the desktop call's answer", |frame| match frame {
            HubFrame::CuaRpcReply(reply) if reply.req_id == call => Some(reply.clone()),
            _ => None,
        })
        .await;
    assert_eq!(cua.error.as_deref(), Some(NOT_HERE));
}

/// The server's first dial: it shows its join token, is paired, and goes.
async fn joins(address: &str, node: &NodeId) {
    let hello = NodeFrame::Hello(Hello {
        microvm: None,
        computer_use: None,
        capacity: None,
        sandbox: None,
        jobs: Vec::new(),
        binary_version: None,
        protocol_version: None,
        capabilities: Vec::new(),
        arch: None,
        update: None,
        tool_catalogs: Vec::new(),
        boot_id: None,
        wire: WIRE_VERSION,
        min_version: None,
        max_version: None,
        features: Vec::new(),
        node: node.clone(),
        key: SERVER_KEY.into(),
        engine: "stand-in".into(),
        version: "0".into(),
        carries: Carries::default(),
        live: None,
        sends_bodies: false,
        join: Some(TOKEN.into()),
        machine: Some("ubuntu-4gb".into()),
        os: Some("Ubuntu 24.04".into()),
        threads_dir: None,
        home: None,
    });
    let (mut socket, _) = tokio_tungstenite::connect_async(address).await.expect("the hub's port");
    socket.send(Message::Text(serde_json::to_string(&hello).unwrap())).await.unwrap();
    let said = tokio::time::timeout(Duration::from_secs(20), socket.next()).await.expect("an answer to the hello");
    match said {
        Some(Ok(Message::Text(text))) => assert!(matches!(serde_json::from_str::<HubFrame>(&text), Ok(HubFrame::Welcome(_))), "{text}"),
        other => panic!("not welcomed: {other:?}"),
    }
    let _ = socket.close(None).await;
}

/// `node` dials again as one that runs system jobs and reads a thread's
/// folder for a consult, with Claude Code installed.
async fn runs_asks(hub: &Hub, node: &NodeId, key: &str) -> StandIn {
    let carries = Carries { harnesses: vec![HarnessState { name: "claude-code".into(), installed: true, version: None }], ..Carries::default() };
    let features = ["durable_steer", "thread_entry", "harness_ask_bare", "read_only_consult"];
    let stand = match StandIn::hello_carrying(&format!("ws://{}", hub.node_address()), node.as_str(), key, None, false, &features, None, carries).await {
        Greeted::Welcomed(stand, _) => stand,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected_when(hub, node, "harness_ask_bare", |nodes| nodes.says(node, "harness_ask_bare")).await;
    stand
}

/// The next system job or consult `node` is sent.
async fn asked(node: &mut StandIn) -> AskHarness {
    node.until("a job", |frame| match frame {
        HubFrame::AskHarness(ask) => Some(ask.clone()),
        _ => None,
    })
    .await
}

/// `node` is sent no system job and no consult for a while.
async fn asked_nothing(node: &mut StandIn) {
    while let Ok(frame) = node.next(QUIET).await {
        assert!(!matches!(frame, HubFrame::AskHarness(_)), "{frame:?}");
    }
}

/// Asks `kind` of the hub in a task of its own, held to `extra`.
fn ask(hub: &Hub, kind: JobKind, extra: AskExtra) -> tokio::task::JoinHandle<Result<Asked, String>> {
    let asker = hub.asker.clone();
    tokio::spawn(async move { asker.ask_with(AskJob { kind, choice: Choice::named("claude-code", "test-model-x", None), system: "s", prompt: "p", required: &[] }, extra).await })
}

async fn answers(node: &mut StandIn, job: &AskHarness) {
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: job.id.clone(), text: Some("Milo.".into()), ..HarnessAnswer::default() })).await;
}

/// Waits until the record has each of `threads` at rest.
fn at_rest(member: &mut Client, threads: &[&ThreadId]) {
    for thread in threads {
        wait(&format!("{thread} at rest"), Duration::from_secs(20), || (member.thread(thread.as_str()).0["state"] == "warm").then_some(()));
    }
}

/// Runs every turn `node` is sent to its end, until it is sent none for a
/// while, and at least one of each of `wanted` ran: what it was sent.
async fn serve(hub: &Hub, node: &mut StandIn, wanted: &[&ThreadId]) -> Sent {
    let mut sent = Sent::default();
    let until = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let frame = match node.next(QUIET).await {
            Ok(frame) => frame,
            Err(why) if why.contains("no frame in time") => {
                let missing: Vec<_> = wanted.iter().filter(|thread| !sent.turns.iter().any(|(ran, _)| ran == **thread)).collect();
                if missing.is_empty() {
                    return sent;
                }
                assert!(std::time::Instant::now() < until, "no turn of {missing:?}: {sent:?}");
                continue;
            }
            Err(why) => panic!("its line: {why}"),
        };
        match frame {
            HubFrame::Settings(settings) => node.applied(&settings.id).await,
            HubFrame::Tools(tools) => node.applied(&tools.id).await,
            HubFrame::CreateThread(create) => {
                sent.made.insert(create.thread.clone(), create.moved);
                node.applied(&create.id).await;
            }
            HubFrame::StartTurn(turn) => {
                sent.turns.push((turn.thread.clone(), turn.message.text.clone()));
                node.applied(&turn.id).await;
                let from = hub.transcripts.view(&turn.thread).map_or(0, |view| view.last_seq) + 1;
                node.send(&NodeFrame::Entry(mark_piece(&turn.thread, from, started()))).await;
                node.send(&NodeFrame::Entry(text_piece(&turn.thread, from + 1, from + 1, false, "Done."))).await;
                node.send(&NodeFrame::Entry(mark_piece(&turn.thread, from + 2, ended(TurnOutcome::Completed)))).await;
            }
            HubFrame::ThreadEntry(order) => sent.entries.push((order.thread.clone(), order.key.clone())),
            _ => {}
        }
    }
}

/// The threads `node` is told to end, until it is sent nothing for a while,
/// told to archive none.
async fn told_to_end(node: &mut StandIn) -> Vec<ThreadId> {
    let mut told = Vec::new();
    while let Ok(frame) = node.next(QUIET).await {
        match frame {
            HubFrame::EndThread(order) => told.push(order.thread.clone()),
            HubFrame::ArchiveThread(_) => panic!("its thread is not archived: {frame:?}"),
            _ => {}
        }
    }
    told.sort();
    told
}

/// The thread moved, and a helper under it that stays in its project, both
/// lived on the server: the hub notes neither there once the move is taken
/// up, and the next turn of each runs on the studio, made there as one that
/// moved, the server connected all along and sent neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_moved_thread_and_the_helpers_under_it_are_placed_afresh_off_the_server() {
    let mut w = World::start("amn-moves").await;
    let on_it = json!({ "target": format!("node:{}", w.server.0) });
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let parent = w.thread("Parent", &shop, on_it.clone());
    let mut under = on_it;
    under["parent"] = json!({ "thread": parent, "as": "helper" });
    let helper = w.thread("Helper", &shop, under);
    w.say(&parent, "First");
    w.say(&helper, "First");
    serve(&w.hub, &mut w.server.1, &[&parent, &helper]).await;
    at_rest(&mut w.member, &[&parent, &helper]);
    for thread in [&parent, &helper] {
        assert_eq!(w.lives_on(thread), Some(w.server.0.clone()), "the premise: it lives on the server");
    }

    w.member.done("thread.move", json!({ "thread": parent, "project": other }));
    w.hub.settle().await;
    for thread in [&parent, &helper] {
        assert_eq!(w.lives_on(thread), None, "let go of as the move is taken up");
        let (row, _) = w.member.thread(thread.as_str());
        assert_eq!((row["node"].clone(), row["target"].clone()), (json!(null), json!(null)), "{row}");
    }
    let mut both = vec![parent.clone(), helper.clone()];
    both.sort();
    assert_eq!(told_to_end(&mut w.server.1).await, both, "the server ends what it ran of each, told once");

    w.say(&parent, "Second");
    w.say(&helper, "Second");
    let sent = serve(&w.hub, &mut w.studio.1, &[&parent, &helper]).await;
    for thread in [&parent, &helper] {
        assert_eq!(sent.made.get(thread), Some(&true), "made there as one that moved: {sent:?}");
        assert_eq!(w.lives_on(thread), Some(w.studio.0.clone()));
        let (row, view) = w.member.thread(thread.as_str());
        assert_ne!(row["last_turn"]["how"], "failed", "{row} {view}");
    }
    assert_eq!(serve(&w.hub, &mut w.server.1, &[]).await, Sent::default(), "the server is sent nothing of them");
    w.hub.stop().await;
}

/// What two threads say of a question, or a consult says, is never written
/// on a server its thread has left, though the hub still notes the thread
/// there: not as it is said, nor as the server is back, nor as the hub
/// settles what it left open there. What the consults and the questions keep
/// is said on the thread's next machine. A thread of the server's own project is told
/// there as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_is_sent_no_entry_of_a_thread_that_left_it() {
    let mut w = World::start("amn-entries").await;
    let (shop, other, server, studio) = (w.shop.clone(), w.other.clone(), w.server.0.clone(), w.studio.0.clone());
    let features = ["durable_steer", THREAD_ENTRY_FEATURE];
    w.server.1 = dials(&w.hub, &server, SERVER_KEY, &features).await;
    w.studio.1 = dials(&w.hub, &studio, STUDIO_KEY, &features).await;
    let on_it = json!({ "target": format!("node:{server}") });
    let (ours, left) = (w.thread("Ours", &shop, on_it.clone()), w.thread("Left", &shop, on_it));
    w.say(&ours, "First");
    w.say(&left, "First");
    serve(&w.hub, &mut w.server.1, &[&ours, &left]).await;
    at_rest(&mut w.member, &[&ours, &left]);
    // A question it asked, left waiting on its transcript by a hub before
    // this one: written once the look at what is left there as the server
    // first connects is over, which would settle it before the thread moves.
    tokio::time::sleep(pill_hub::consult::ORPHAN_GRACE + Duration::from_secs(1)).await;
    let question = EntryBody::PeerAsk {
        ask_id: "pa_left".into(),
        direction: PeerDirection::Outgoing,
        peer_thread: ours.clone(),
        peer_label: "Ours".into(),
        peer_role: None,
        question: "Which branch?".into(),
        blocking: true,
        asked_at: Some(now_ms()),
        wait_ms: None,
        woke: false,
        state: PeerAskState::Waiting,
        answer: None,
        answered_at: None,
    };
    let seq = w.hub.transcripts.view(&left).unwrap().last_seq + 1;
    w.server.1.send(&NodeFrame::Entry(EntryFrame { entry: Some(question), ..text_piece(&left, seq, seq, true, "") })).await;
    w.server.1.until("the question, acknowledged", |frame| acked(frame, &left, seq)).await;
    w.hub.transcripts.flush().await;
    assert_eq!(w.hub.transcripts.peers_of(&left).unwrap().len(), 1, "the premise: left open there");

    w.member.done("thread.move", json!({ "thread": left, "project": other }));
    w.hub.settle().await;
    told_to_end(&mut w.server.1).await;
    w.hub.transcripts.set(&left, Meta::Node(server.clone()));

    let late = |id: &str| EntryBody::PeerAnswer { ask_id: id.into(), peer_thread: ours.clone(), peer_label: "Ours".into(), arrival: PeerArrival::Late, answer: "main".into() };
    let (consults, entries) = (w.hub.tools.consults().clone(), w.hub.tools.peer_entries().clone());
    assert!(consults.say(&ours, "consult:ours", false, late("pa_consult")) && !consults.say(&left, "consult:left", false, late("pa_consult")));
    assert_eq!(consults.pending(), 1, "kept for the thread's next machine");
    assert!(entries.say(&ours, "peer_answer:ours", late("pa_ours")) && !entries.say(&left, "peer_answer:left", late("pa_late")));
    assert_eq!(entries.pending(), 1, "kept for the thread's next machine");
    consults.node_up(&server);
    entries.node_up(&server);
    entries.settle_orphans(&server).await;
    assert_eq!(entries.pending(), 2, "so is how its question ended");
    let sent = serve(&w.hub, &mut w.server.1, &[]).await;
    assert_eq!(sent, Sent { entries: vec![(ours.clone(), "consult:ours".into()), (ours.clone(), "peer_answer:ours".into())], ..Sent::default() });

    // The server dials again.
    w.server.1 = dials(&w.hub, &server, SERVER_KEY, &features).await;
    w.hub.settle().await;
    assert_eq!(serve(&w.hub, &mut w.server.1, &[]).await, Sent::default(), "nor as it is back");
    assert_eq!((consults.pending(), entries.pending(), w.lives_on(&left)), (1, 2, Some(server.clone())), "the premise: noted there all along");

    w.say(&left, "Carry on");
    let sent = serve(&w.hub, &mut w.studio.1, &[&left]).await;
    assert_eq!(sent.made.get(&left), Some(&true), "{sent:?}");
    let mut said = sent.entries.clone();
    said.sort();
    assert_eq!(said, [(left.clone(), "consult:left".to_owned()), (left.clone(), "peer_answer:left".to_owned()), (left.clone(), "peer_ask:pa_left".to_owned())]);
    assert_eq!((consults.pending(), entries.pending()), (0, 0));
    assert_eq!(serve(&w.hub, &mut w.server.1, &[]).await, Sent::default());
    w.hub.stop().await;
}

/// What a consult kept while a server refused its thread is said on the
/// thread's next machine, connected all along, behind the `CreateThread`
/// that makes the thread there: a node drops an entry of a thread it does
/// not have. What the consult says next goes behind that in turn. The hub's
/// writes are far apart here, and one was just made, so `CreateThread` waits
/// for the next: an entry sent past what waits would come first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_consult_kept_is_said_behind_what_makes_its_thread_on_its_next_machine() {
    let mut w = World::start_with("amn-entry-order", |config| config.group_ms = 3_000).await;
    let (other, server, studio) = (w.other.clone(), w.server.0.clone(), w.studio.0.clone());
    // Both take entries: nothing is kept for a machine connected that does not.
    let features = ["durable_steer", THREAD_ENTRY_FEATURE];
    w.server.1 = dials(&w.hub, &server, SERVER_KEY, &features).await;
    w.studio.1 = dials(&w.hub, &studio, STUDIO_KEY, &features).await;
    let thread = w.thread("Left", &other, json!({}));
    w.hub.transcripts.set(&thread, Meta::Node(server));
    w.hub.transcripts.set(&thread, Meta::Created(true));
    let consults = w.hub.tools.consults().clone();
    let says = |answer: &str| EntryBody::PeerAnswer { ask_id: "pa_consult".into(), peer_thread: thread.clone(), peer_label: "Left".into(), arrival: PeerArrival::Late, answer: answer.into() };
    assert!(!consults.say(&thread, "consult:left", true, says("Running")) && consults.pending() == 1, "the premise: kept, the server refusing it");

    w.hub.transcripts.flush().await;
    w.say(&thread, "Carry on");
    wait("what was kept to be handed on", Duration::from_secs(20), || (consults.pending() == 0).then_some(()));
    assert_eq!(w.lives_on(&thread), Some(studio), "the premise: placed on the studio");
    assert!(consults.say(&thread, "consult:left", false, says("Done")));

    let mut came = Vec::new();
    w.studio
        .1
        .until("the thread made, and both entries", |frame| {
            match frame {
                HubFrame::CreateThread(create) if create.thread == thread => came.push("made"),
                HubFrame::ThreadEntry(order) if order.thread == thread && order.key == "consult:left" => came.push(if order.open { "running" } else { "done" }),
                _ => {}
            }
            (came.len() == 3).then_some(())
        })
        .await;
    assert_eq!(came, ["made", "running", "done"], "an entry overtook what was handed to the node before it");
    w.hub.stop().await;
}

/// A thread the hub still notes on another project's server, its row naming
/// no machine (it moved before the hub let go of one, or as it stopped):
/// its next turn is placed afresh, where the places send it or at its
/// project's target, the server connected or away, and made there as one
/// that moved though nothing was kept of where it last ran.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_still_noted_on_a_server_it_left_is_placed_afresh_at_its_next_turn() {
    let mut w = World::start("amn-stale-view").await;
    let (shop, other, server) = (w.shop.clone(), w.other.clone(), w.server.0.clone());
    let mut stale = Vec::new();
    for (n, targeted) in [false, true].into_iter().enumerate() {
        if targeted {
            w.member.done("project.set_target", json!({ "project": other, "target": format!("node:{}", w.studio.0) }));
        }
        let thread = w.thread(&format!("Left {n}"), &other, json!({}));
        w.hub.transcripts.set(&thread, Meta::Node(server.clone()));
        w.hub.transcripts.set(&thread, Meta::Created(true));
        assert_eq!(w.hub.transcripts.view(&thread).unwrap().last_host, None, "the premise: from before it was kept");
        w.say(&thread, "Carry on");
        let sent = serve(&w.hub, &mut w.studio.1, &[&thread]).await;
        assert_eq!(sent.made.get(&thread), Some(&true), "targeted: {targeted}, {sent:?}");
        assert_eq!(w.lives_on(&thread), Some(w.studio.0.clone()));
        assert_eq!(w.hub.transcripts.view(&thread).unwrap().last_host, Some(Host::Node(w.studio.0.clone())));
        let (row, view) = w.member.thread(thread.as_str());
        assert!(row["last_turn"]["how"] != "failed" && !view.to_string().contains(SERVER), "{row} {view}");
        stale.push(thread);
    }

    // One of the server's own project noted there, its row not saying so
    // yet, stays: its turn goes to the server.
    let ours = w.thread("Ours", &shop, json!({ "target": format!("node:{server}") }));
    w.hub.transcripts.set(&ours, Meta::Node(server.clone()));
    w.say(&ours, "Deploy");
    let sent = serve(&w.hub, &mut w.server.1, &[&ours]).await;
    assert!(sent.turns.iter().all(|(thread, _)| !stale.contains(thread)), "{sent:?}");
    assert_eq!(w.lives_on(&ours), Some(server.clone()));

    // The server away: neither waited for nor named.
    let thread = w.thread("Left, away", &other, json!({}));
    w.hub.transcripts.set(&thread, Meta::Node(server));
    let World { hub, mut member, mut studio, server: (_, line), .. } = w;
    line.close().await;
    member.done("thread.send", json!({ "thread": thread, "text": "Carry on" }));
    let sent = serve(&hub, &mut studio.1, &[&thread]).await;
    assert_eq!(sent.turns, [(thread.clone(), "Carry on".to_owned())]);
    hub.stop().await;
}

/// A thread at rest whose server says it holds work in the background, moved
/// out of the server's project: its token, served for that work, is no
/// longer taken from anyone (its next machine is given another), and the
/// record holds it for no work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_held_on_a_server_is_let_go_of_and_its_token_ends_as_the_thread_leaves() {
    let mut w = World::start("amn-held-work").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let thread = w.thread("Holds a server", &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&thread, "First");
    serve(&w.hub, &mut w.server.1, &[&thread]).await;
    at_rest(&mut w.member, &[&thread]);
    let last_seq = w.hub.transcripts.view(&thread).unwrap().last_seq;
    let state = NodeFrame::State(StateFrame { thread: thread.clone(), state: LiveState::Warm, at: now_ms(), last_seq, holds_work: true, holds_background: true });
    w.server.1.send(&state).await;
    wait("the record to hold it for its work", Duration::from_secs(20), || (w.member.thread(thread.as_str()).0["holds_work"] == true).then_some(()));
    assert!(w.hub.tokens.turn_open(&thread), "the premise: served for the work it holds");
    let token = w.hub.tokens.for_thread(&thread, now_ms()).unwrap();
    assert_eq!(w.hub.tokens.thread_of(&token), Some(thread.clone()));

    w.member.done("thread.move", json!({ "thread": thread, "project": other }));
    w.hub.settle().await;
    let let_go = |w: &mut World| {
        assert!(!w.hub.tokens.turn_open(&thread) && w.hub.tokens.thread_of(&token).is_none(), "the server's token is no thread's");
        let row = w.member.thread(thread.as_str()).0;
        assert_ne!(row["holds_work"], true, "{row}");
    };
    let_go(&mut w);
    // The server says so again: heard no more.
    w.server.1.send(&state).await;
    assert_eq!(serve(&w.hub, &mut w.server.1, &[]).await, Sent::default());
    w.hub.settle().await;
    let_go(&mut w);

    // Running elsewhere, its token is another: the server's stays no one's.
    w.say(&thread, "Second");
    serve(&w.hub, &mut w.studio.1, &[&thread]).await;
    assert_ne!(w.hub.tokens.for_thread(&thread, now_ms()).unwrap(), token);
    assert_eq!(w.hub.tokens.thread_of(&token), None);
    w.hub.stop().await;
}

/// The server a thread left goes on: it sends the thread's next piece, and
/// again one the hub has. Each is acknowledged, or it would send them for
/// good; neither is kept, nor makes it the thread's machine again, so a tool
/// it calls for the thread is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_a_thread_left_never_takes_it_up_again_by_what_it_sends() {
    let mut w = World::start("amn-late-pieces").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let thread = w.thread("Left", &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&thread, "First");
    serve(&w.hub, &mut w.server.1, &[&thread]).await;
    at_rest(&mut w.member, &[&thread]);
    w.member.done("thread.move", json!({ "thread": thread, "project": other }));
    w.hub.settle().await;
    let last = w.hub.transcripts.view(&thread).unwrap().last_seq;
    assert!(last > 0 && w.lives_on(&thread).is_none(), "the premise: let go of, with a conversation");

    // The next, a repeat, and the next again.
    for seq in [last + 1, last, last + 1] {
        w.server.1.send(&NodeFrame::Entry(text_piece(&thread, seq, seq, false, "Said after it left."))).await;
        w.server.1.until("its piece, acknowledged", |frame| acked(frame, &thread, seq)).await;
        assert_eq!(w.lives_on(&thread), None, "piece {seq}");
    }
    calls_nothing_for(&mut w.server.1, &thread, "late").await;
    w.hub.transcripts.flush().await;
    assert_eq!(w.hub.transcripts.view(&thread).unwrap().last_seq, last, "nothing kept");
    assert!(!serde_json::to_string(&w.member.list(thread.as_str())).unwrap().contains("Said after it left."));

    // Its next turn runs on the studio, numbered on from what the hub has.
    w.say(&thread, "Second");
    serve(&w.hub, &mut w.studio.1, &[&thread]).await;
    assert_eq!(w.lives_on(&thread), Some(w.studio.0.clone()));
    w.hub.stop().await;
}

/// The server's word on a run it asked to start in `helper`: its leave
/// (true), or why not.
async fn leave_of(server: &mut StandIn, helper: &ThreadId) -> Result<(), String> {
    server
        .until("leave, or a refusal", |frame| match frame {
            HubFrame::HelperGranted(grant) if &grant.thread == helper => Some(Ok(())),
            HubFrame::HelperRefused(no) if &no.helper == helper => Some(Err(no.reason.clone())),
            _ => None,
        })
        .await
}

/// A helper's run the server's harness asked to start, waiting for its
/// project to go on as the thread over it leaves that project: once let in
/// it is refused, the server given neither leave nor its token, and its turn
/// ends failed. Nor is the server given leave to run the thread that left,
/// asked outright. Before the move the same helper runs there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_waiting_as_its_line_leaves_the_server_is_given_no_leave_there() {
    let mut w = World::start("amn-waiting-leave").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let parent = w.thread("Parent", &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&parent, "First");
    let start = w
        .server
        .1
        .until("its turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == parent => Some(turn.id.clone()),
            _ => None,
        })
        .await;
    w.server.1.applied(&start).await;
    w.server.1.send(&NodeFrame::Entry(mark_piece(&parent, 1, started()))).await;
    w.server.1.until("the start, acknowledged", |frame| acked(frame, &parent, 1)).await;

    // A helper there is already, given a task by the agent on the server.
    // (A new one is refused there while a place takes threads: the record
    // offers a helper of a thread at no place none.)
    let helper = w.thread("Looks it up", &shop, json!({ "parent": { "thread": parent, "as": "helper" } }));
    let ask = |thread: &ThreadId, at: i64| {
        NodeFrame::Helper(HelperFrame { thread: thread.clone(), parent: parent.clone(), title: "Looks it up".into(), harness: "a-harness".into(), model: None, at, role: None, in_vm: None })
    };
    w.server.1.send(&ask(&helper, 1)).await;
    assert_eq!(leave_of(&mut w.server.1, &helper).await, Ok(()), "its project's own runs there");
    assert_eq!(w.lives_on(&helper), Some(w.server.0.clone()));
    for (seq, mark) in [(1, started()), (2, ended(TurnOutcome::Completed))] {
        w.server.1.send(&NodeFrame::Entry(mark_piece(&helper, seq, mark))).await;
        w.server.1.until("its mark, acknowledged", |frame| acked(frame, &helper, seq)).await;
    }
    at_rest(&mut w.member, &[&helper]);
    let token = w.hub.tokens.for_thread(&helper, now_ms()).unwrap();

    // Asked again while its project is on hold: it waits. The thread over
    // it, done, is moved meanwhile.
    w.member.done("project.pause", json!({ "project": shop, "reason": "On hold" }));
    w.server.1.send(&ask(&helper, 2)).await;
    w.server.1.until("word that it waits", |frame| matches!(frame, HubFrame::HelperQueued(queued) if queued.helper == helper).then_some(())).await;
    w.server.1.send(&NodeFrame::Entry(mark_piece(&parent, 2, ended(TurnOutcome::Completed)))).await;
    w.server.1.until("the end, acknowledged", |frame| acked(frame, &parent, 2)).await;
    at_rest(&mut w.member, &[&parent]);
    w.member.done("thread.move", json!({ "thread": parent, "project": other }));
    w.hub.settle().await;

    w.member.done("project.resume", json!({ "project": shop }));
    let why = leave_of(&mut w.server.1, &helper).await.expect_err("no leave on the server");
    assert!(!why.contains(SERVER), "{why}");
    assert_eq!(w.lives_on(&helper), None, "nor is it noted there any more");
    assert_eq!(w.hub.tokens.thread_of(&token), None, "the token the server had is no thread's");
    let row = wait("the helper, its turn over", Duration::from_secs(20), || Some(w.member.thread(helper.as_str()).0).filter(|row| row["state"] != "running"));
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");

    // The thread that left, asked for outright.
    w.server.1.send(&ask(&parent, 3)).await;
    leave_of(&mut w.server.1, &parent).await.expect_err("no leave for one that left");
    assert_ne!(w.lives_on(&parent), Some(w.server.0.clone()));
    w.hub.stop().await;
}

/// A thread the server runs, of its own project's, asks for a run in one of
/// another project's, noted on no machine: refused before the record is asked,
/// so one at rest is queued no turn, and one whose turn waits for its own
/// machine keeps it. A helper not made yet is not taken for one of those.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_asks_for_no_run_in_a_thread_of_another_project() {
    let mut w = World::start("amn-other-project-run").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let parent = w.thread("Parent", &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&parent, "First");
    let start = w.server.1.until("its turn", |frame| if let HubFrame::StartTurn(turn) = frame { (turn.thread == parent).then(|| turn.id.clone()) } else { None }).await;
    w.server.1.applied(&start).await;
    w.server.1.send(&NodeFrame::Entry(mark_piece(&parent, 1, started()))).await;
    w.server.1.until("the start, acknowledged", |frame| acked(frame, &parent, 1)).await;

    let attic: NodeId = IdGen::new().id(3);
    w.member.done("node.pair", json!({ "id": attic, "name": "Attic", "public_key": pill_hub::keys::digest("the-key-the-attic-was-given") }));
    let idle = w.thread("At rest", &other, json!({}));
    let waiting = w.thread("Waits for the attic", &other, json!({ "target": format!("node:{attic}") }));
    w.say(&waiting, "Go on");
    w.hub.settle().await;
    let running = w.member.thread(waiting.as_str()).0;
    assert_eq!(running["state"], "running", "the premise: its turn waits for its machine: {running}");
    assert_eq!((w.lives_on(&idle), w.lives_on(&waiting)), (None, None), "the premise: noted on none");

    let ask = |thread: &ThreadId, at: i64| {
        NodeFrame::Helper(HelperFrame { thread: thread.clone(), parent: parent.clone(), title: "Looks it up".into(), harness: "a-harness".into(), model: None, at, role: None, in_vm: None })
    };
    for (at, thread) in [(1, &idle), (2, &waiting)] {
        let before = w.member.thread(thread.as_str()).0;
        w.server.1.send(&ask(thread, at)).await;
        assert_eq!(leave_of(&mut w.server.1, thread).await, Err(NOT_TAKEN_THERE.to_owned()));
        w.hub.settle().await;
        let after = w.member.thread(thread.as_str()).0;
        for field in ["rev", "state", "turn", "last_turn"] {
            assert_eq!(after[field], before[field], "{field} of {after}");
        }
        assert_eq!(w.lives_on(thread), None);
    }

    let new: ThreadId = IdGen::new().id(now_ms());
    w.server.1.send(&ask(&new, 3)).await;
    assert_ne!(leave_of(&mut w.server.1, &new).await, Err(NOT_TAKEN_THERE.to_owned()), "weighed by the record");
    w.hub.stop().await;
}

/// A piece of the server's being written as the thread left it notes it as
/// the thread's machine again. The record is what says whose the thread is:
/// the server's next piece is acknowledged and not kept, and what it calls
/// for the thread is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_noted_again_as_a_thread_leaves_it_writes_and_calls_nothing() {
    let mut w = World::start("amn-noted-again").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let thread = w.thread("Left", &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&thread, "First");
    serve(&w.hub, &mut w.server.1, &[&thread]).await;
    at_rest(&mut w.member, &[&thread]);
    w.member.done("thread.move", json!({ "thread": thread, "project": other }));
    w.hub.settle().await;
    w.hub.transcripts.set(&thread, Meta::Node(w.server.0.clone()));
    let last = w.hub.transcripts.view(&thread).unwrap().last_seq;
    assert!(last > 0 && w.lives_on(&thread) == Some(w.server.0.clone()), "the premise: noted there, with a conversation");

    w.server.1.send(&NodeFrame::Entry(text_piece(&thread, last + 1, last + 1, false, "Said after it left."))).await;
    w.server.1.until("its piece, acknowledged", |frame| acked(frame, &thread, last + 1)).await;
    calls_nothing_for(&mut w.server.1, &thread, "raced").await;
    w.hub.transcripts.flush().await;
    assert_eq!(w.hub.transcripts.view(&thread).unwrap().last_seq, last, "nothing kept");

    w.say(&thread, "Second");
    serve(&w.hub, &mut w.studio.1, &[&thread]).await;
    assert_eq!(w.lives_on(&thread), Some(w.studio.0.clone()));
    w.hub.stop().await;
}

/// The first piece of a thread that never ran makes its sender the thread's
/// machine: never a server of another project, which writes nothing in it
/// and calls nothing for it. One of its own project's it does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_takes_up_no_thread_of_another_project_that_never_ran() {
    let mut w = World::start("amn-never-ran").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let thread = w.thread("Never ran", &other, json!({}));
    w.server.1.send(&NodeFrame::Entry(text_piece(&thread, 1, 1, false, "Mine now."))).await;
    w.server.1.until("its piece, acknowledged", |frame| acked(frame, &thread, 1)).await;
    w.hub.transcripts.flush().await;
    assert_eq!(w.lives_on(&thread), None, "not the server's");
    assert_eq!(w.hub.transcripts.view(&thread).map_or(0, |view| view.last_seq), 0, "nothing kept");
    calls_nothing_for(&mut w.server.1, &thread, "never-ran").await;
    assert_eq!(w.lives_on(&thread), None);

    let ours = w.thread("Ours", &shop, json!({}));
    w.server.1.send(&NodeFrame::Entry(text_piece(&ours, 1, 1, false, "Hello."))).await;
    w.server.1.until("its piece, acknowledged", |frame| acked(frame, &ours, 1)).await;
    assert_eq!(w.lives_on(&ours), Some(w.server.0.clone()));
    w.hub.stop().await;
}

/// While the record cannot be read, a piece of the server's own project's
/// thread is neither kept nor acknowledged, so it is not lost: sent again
/// once the record is read, it is kept. A tool call meanwhile is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_piece_that_cannot_be_checked_is_not_acknowledged_and_is_kept_once_sent_again() {
    let mut w = World::start("amn-unread").await;
    let shop = w.shop.clone();
    let thread = w.thread("Ours", &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&thread, "First");
    serve(&w.hub, &mut w.server.1, &[&thread]).await;
    at_rest(&mut w.member, &[&thread]);
    let last = w.hub.transcripts.view(&thread).unwrap().last_seq;
    let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let body: String = raw.query_row("SELECT body FROM r_thread WHERE id = ?1", [thread.as_str()], |row| row.get(0)).unwrap();
    let write = |body: &str| assert_eq!(raw.execute("UPDATE r_thread SET body = ?1 WHERE id = ?2", [body, thread.as_str()]).unwrap(), 1);

    write("{}");
    let piece = NodeFrame::Entry(text_piece(&thread, last + 1, last + 1, false, "One more thing."));
    w.server.1.send(&piece).await;
    // Answered after the piece, on the same line: no word of it came first.
    let call = ToolCallFrame { call: "unread".into(), thread: thread.clone(), tool: "board_read".into(), arguments: json!({}), at: now_ms() };
    w.server.1.send(&NodeFrame::ToolCall(call)).await;
    let mut acknowledged = false;
    let refused = w
        .server
        .1
        .until("the call's answer", |frame| {
            acknowledged |= acked(frame, &thread, last + 1).is_some();
            match frame {
                HubFrame::ToolResult(result) if result.call == "unread" => Some(result.clone()),
                _ => None,
            }
        })
        .await;
    assert_eq!(refused.error.as_deref(), Some(NOT_THERE));
    // Never the id its answer goes under: the node's word of this refusal is
    // no word of an answer it was sent before.
    assert!(refused.id.starts_with(&format!("tool-result:{thread}:unread:transient:")), "{}", refused.id);
    while let Ok(frame) = w.server.1.next(QUIET).await {
        acknowledged |= acked(&frame, &thread, last + 1).is_some();
    }
    assert!(!acknowledged, "never said to be held");
    assert_eq!(w.hub.transcripts.view(&thread).unwrap().last_seq, last, "nor kept");

    write(&body);
    w.server.1.send(&piece).await;
    w.server.1.until("its piece, acknowledged", |frame| acked(frame, &thread, last + 1)).await;
    assert_eq!(w.hub.transcripts.view(&thread).unwrap().last_seq, last + 1);
    w.hub.stop().await;
}

/// A thread at rest whose server began a turn of it by itself while its
/// project is on hold: refused, and shown open there still. Gives the piece
/// it began at.
async fn with_a_refused_turn_open(w: &mut World, title: &str) -> (ThreadId, u64) {
    let shop = w.shop.clone();
    let thread = w.thread(title, &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&thread, "First");
    serve(&w.hub, &mut w.server.1, &[&thread]).await;
    at_rest(&mut w.member, &[&thread]);
    w.member.done("project.pause", json!({ "project": shop, "reason": "On hold" }));
    let at = w.hub.transcripts.view(&thread).unwrap().last_seq + 1;
    w.server.1.send(&NodeFrame::Entry(mark_piece(&thread, at, started()))).await;
    w.server.1.until("the refused turn, stopped", |frame| matches!(frame, HubFrame::Interrupt(order) if order.thread == thread).then_some(())).await;
    let view = w.hub.transcripts.view(&thread).unwrap();
    assert!(view.turn_open && view.started_seq == at, "the premise: open there, {view:?}");
    assert_ne!(w.member.thread(thread.as_str()).0["state"], "running", "the premise: no turn of the record's");
    (thread, at)
}

/// A thread leaves the server with a turn open there that the record
/// refused. Its end is taken from the server no more, so the turn is closed
/// as the thread leaves: its next one runs on the studio.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_turn_left_open_on_a_server_holds_back_no_turn_after_it() {
    let mut w = World::start("amn-open-turn").await;
    let other = w.other.clone();
    let (thread, at) = with_a_refused_turn_open(&mut w, "Began by itself").await;
    w.member.done("thread.move", json!({ "thread": thread, "project": other }));
    w.hub.settle().await;
    let view = w.hub.transcripts.view(&thread).unwrap();
    assert!(!view.turn_open && view.node.is_none(), "closed as it left: {view:?}");
    assert_eq!(view.outcome, Some(TurnOutcome::Interrupted));
    assert!(!view.error.unwrap_or_default().contains(SERVER));
    w.server.1.send(&NodeFrame::Entry(mark_piece(&thread, at + 1, ended(TurnOutcome::Interrupted)))).await;
    w.server.1.until("its end, acknowledged", |frame| acked(frame, &thread, at + 1)).await;

    w.say(&thread, "Second");
    let sent = serve(&w.hub, &mut w.studio.1, &[&thread]).await;
    assert_eq!(sent.turns, [(thread.clone(), "Second".to_owned())]);
    at_rest(&mut w.member, &[&thread]);
    assert_eq!(w.member.thread(thread.as_str()).0["last_turn"]["how"], "completed");
    w.hub.stop().await;
}

/// The start of a turn the server began, written only once its thread had
/// left: the record lets no turn in for it, so the thread is not run on no
/// machine, and it is closed. The next turn runs on the studio, whether
/// asked for after or as it is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_written_after_its_thread_left_the_server_runs_nothing() {
    let mut w = World::start("amn-late-start").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    for asked_first in [false, true] {
        let thread = w.thread(&format!("Left {asked_first}"), &shop, json!({ "target": format!("node:{}", w.server.0) }));
        w.say(&thread, "First");
        serve(&w.hub, &mut w.server.1, &[&thread]).await;
        at_rest(&mut w.member, &[&thread]);
        // Taken as the server still held the thread, and written only once it
        // had left. One taken after is not the server's at all.
        let at = w.hub.transcripts.view(&thread).unwrap().last_seq + 1;
        let late = mark_piece(&thread, at, started());
        assert_eq!(w.hub.transcripts.take(&w.server.0, &late), Taken::Next);
        w.member.done("thread.move", json!({ "thread": thread, "project": other }));
        w.hub.settle().await;
        assert_eq!(w.hub.transcripts.take(&w.server.0, &mark_piece(&thread, at + 1, started())), Taken::Foreign);
        w.hub.transcripts.write(&w.server.0, late).await;
        if !asked_first {
            wait("the late turn, closed", Duration::from_secs(20), || w.hub.transcripts.view(&thread).filter(|view| view.last_seq == at && !view.turn_open && view.node.is_none()));
            w.hub.settle().await;
            assert_ne!(w.member.thread(thread.as_str()).0["state"], "running", "no turn of the record's");
        }
        w.say(&thread, "Second");
        let sent = serve(&w.hub, &mut w.studio.1, &[&thread]).await;
        assert_eq!(sent.turns, [(thread.clone(), "Second".to_owned())], "asked first: {asked_first}");
        assert_eq!(w.lives_on(&thread), Some(w.studio.0.clone()));
    }
    w.hub.stop().await;
}

/// The hub stopped after it wrote such a start and before it closed it, a
/// turn of the thread's waiting for a machine: started again, it closes the
/// one open on no machine, and the turn that waited runs on the studio.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_left_open_on_no_machine_by_a_stop_holds_back_no_turn() {
    let mut w = World::start("amn-open-nowhere").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let thread = w.thread("Left", &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&thread, "First");
    serve(&w.hub, &mut w.server.1, &[&thread]).await;
    at_rest(&mut w.member, &[&thread]);
    let at = w.hub.transcripts.view(&thread).unwrap().last_seq + 1;
    let late = mark_piece(&thread, at, started());
    assert_eq!(w.hub.transcripts.take(&w.server.0, &late), Taken::Next);
    w.member.done("thread.move", json!({ "thread": thread, "project": other }));
    w.hub.settle().await;
    w.hub.transcripts.write(&w.server.0, late).await;
    wait("the late turn, closed", Duration::from_secs(20), || w.hub.transcripts.view(&thread).filter(|view| view.last_seq == at && !view.turn_open));

    let World { _scratch, hub, mut member, studio: (studio, on_studio), server: (_, on_server), .. } = w;
    drop((on_studio, on_server));
    tokio::time::sleep(QUIET).await;
    member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    hub.settle().await;
    assert_eq!(member.thread(thread.as_str()).0["state"], "running", "the premise: its turn waits for a machine");
    let config = Config::clone(&hub.config);
    hub.stop().await;
    // As the stop left it, had it come before the close.
    let raw = rusqlite::Connection::open(config.transcripts_path()).unwrap();
    let opened = raw.execute("UPDATE thread SET turn_open = 1 WHERE thread = ?1 AND coalesce(node, '') = ''", [thread.as_str()]).unwrap();
    assert_eq!(opened, 1, "the premise: noted on no machine");
    drop(raw);

    let hub = Hub::start(config, Arc::new(ManualClock::at(1_900_000_000_000))).await.unwrap();
    let (mut on_studio, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), studio.as_str(), STUDIO_KEY).await;
    let sent = serve(&hub, &mut on_studio, &[&thread]).await;
    assert_eq!(sent.turns, [(thread.clone(), "Second".to_owned())]);
    hub.stop().await;
}

/// Asks for an idle compaction of `thread` now, after its last turn.
fn compact_idle(w: &mut World, thread: &ThreadId) {
    let row = w.member.thread(thread.as_str()).0;
    let at = row["last_turn"]["at"].as_i64().unwrap_or_else(|| panic!("it ran: {row}"));
    w.hub.compact_standalone(thread, at, None);
}

/// The next turn `node` is sent of `thread`, taken.
async fn turn_taken(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    let turn = node
        .until("its turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn.id).await;
    turn
}

/// An idle compaction is a turn as any other: a server its thread left is
/// sent none, though the hub still notes the thread there, and is let go of.
/// So it is where no place of the workspace takes threads, when a thread
/// with no target may run at none and its placement refuses it nothing. One
/// of the server's own project is compacted there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_is_sent_to_no_server_its_thread_left() {
    let mut w = World::start("amn-idle-compaction").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let on_it = json!({ "harness": "claude-code", "target": format!("node:{}", w.server.0) });
    let (left, ours) = (w.thread("Left", &shop, on_it.clone()), w.thread("Ours", &shop, on_it));
    w.say(&left, "First");
    w.say(&ours, "First");
    serve(&w.hub, &mut w.server.1, &[&left, &ours]).await;
    at_rest(&mut w.member, &[&left, &ours]);
    w.member.done("thread.move", json!({ "thread": left, "project": other }));
    w.hub.settle().await;
    // As a piece being written as it left notes it.
    w.hub.transcripts.set(&left, Meta::Node(w.server.0.clone()));
    for place in w.hub.record.read(|store| store.all::<Place>()).await.unwrap() {
        w.member.done("place.remove", json!({ "place": place.id }));
    }
    w.hub.settle().await;

    compact_idle(&mut w, &left);
    compact_idle(&mut w, &ours);
    let sent = serve(&w.hub, &mut w.server.1, &[&ours]).await;
    assert!(sent.turns.iter().all(|(thread, _)| *thread == ours), "{sent:?}");
    assert_eq!(w.lives_on(&left), None, "let go of");
    assert_eq!(w.lives_on(&ours), Some(w.server.0.clone()));
    w.hub.stop().await;
}

/// An idle compaction handed to the server, begun there or not, as its
/// thread leaves: no end of it is heard, so it is let go of and the thread's
/// next turn runs on the studio at once. The server is not told to stop it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_left_on_a_server_holds_back_no_turn_after_it() {
    let mut w = World::start("amn-left-compaction").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    for begun in [false, true] {
        let thread = w.thread(&format!("Left {begun}"), &shop, json!({ "harness": "claude-code", "target": format!("node:{}", w.server.0) }));
        w.say(&thread, "First");
        serve(&w.hub, &mut w.server.1, &[&thread]).await;
        at_rest(&mut w.member, &[&thread]);
        compact_idle(&mut w, &thread);
        let compaction = turn_taken(&mut w.server.1, &thread).await;
        assert!(compaction.compact.is_some(), "the premise: {}", compaction.message.text);
        if begun {
            let at = w.hub.transcripts.view(&thread).unwrap().last_seq + 1;
            w.server.1.send(&NodeFrame::Entry(mark_piece(&thread, at, started()))).await;
            w.server.1.until("its start, acknowledged", |frame| acked(frame, &thread, at)).await;
        }
        w.hub.settle().await;
        assert_eq!(w.hub.transcripts.view(&thread).unwrap().turn_open, begun, "the premise");

        w.member.done("thread.move", json!({ "thread": thread, "project": other }));
        w.hub.settle().await;
        let view = w.hub.transcripts.view(&thread).unwrap();
        assert!(view.node.is_none() && !view.turn_open && view.sent.is_empty(), "begun: {begun}, {view:?}");
        w.say(&thread, "Second");
        let sent = serve(&w.hub, &mut w.studio.1, &[&thread]).await;
        assert_eq!(sent.turns, [(thread.clone(), "Second".to_owned())], "begun: {begun}");
        while let Ok(frame) = w.server.1.next(QUIET).await {
            assert!(!matches!(&frame, HubFrame::Interrupt(order) if order.thread == thread), "begun: {begun}, {frame:?}");
        }
    }
    w.hub.stop().await;
}

/// A thread the hub still notes on a server it left is rewound as one on no
/// machine, the server connected or away: it is asked for no files, told to
/// stop and put back nothing, and never named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rewind_asks_nothing_of_a_server_its_thread_left() {
    let mut w = World::start("amn-rewind").await;
    let (shop, other) = (w.shop.clone(), w.other.clone());
    let mut left = Vec::new();
    for title in ["Connected", "Away"] {
        let thread = w.thread(title, &shop, json!({ "target": format!("node:{}", w.server.0) }));
        w.say(&thread, "Write it");
        let server = &mut w.server.1;
        let made = server
            .until("its making", |frame| match frame {
                HubFrame::CreateThread(create) if create.thread == thread => Some(create.id.clone()),
                _ => None,
            })
            .await;
        server.applied(&made).await;
        let turn = turn_taken(server, &thread).await;
        let words = EntryBody::Message { from: turn.message.from.clone(), text: "Write it".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None };
        for piece in [
            EntryFrame { entry: Some(words), ..text_piece(&thread, 1, 1, false, "") },
            mark_piece(&thread, 2, started()),
            text_piece(&thread, 3, 3, false, "Done."),
            mark_piece(&thread, 4, ended(TurnOutcome::Completed)),
        ] {
            server.send(&NodeFrame::Entry(piece)).await;
        }
        server.until("its turn, acknowledged", |frame| acked(frame, &thread, 4)).await;
        at_rest(&mut w.member, &[&thread]);
        w.member.done("thread.move", json!({ "thread": thread, "project": other }));
        w.hub.settle().await;
        w.hub.transcripts.set(&thread, Meta::Node(w.server.0.clone()));
        left.push(thread);
    }

    let World { hub, mut member, server: (_, line), .. } = w;
    let mut line = Some(line);
    for thread in &left {
        let connected = line.is_some();
        let said = member.try_get("read", json!({ "name": "thread.rewind_preview", "args": { "thread": thread, "message_seq": 1 } })).unwrap_or_else(|refused| panic!("connected: {connected}, {refused}"));
        assert_eq!((said["restore_unavailable"].as_str(), said["turns_to_drop"].as_u64()), (Some("no_machine"), Some(1)), "connected: {connected}, {said}");
        let done = member.done("thread.rewind", json!({ "thread": thread, "message_seq": 1, "restore_files": true }));
        assert_eq!(done["output"]["text"], "Write it", "connected: {connected}, {done}");
        assert!(!said.to_string().contains(SERVER) && !done.to_string().contains(SERVER), "{said} {done}");
        if let Some(mut server) = line.take() {
            while let Ok(frame) = server.next(QUIET).await {
                assert!(!matches!(frame, HubFrame::ReadRewind(_) | HubFrame::Rewind(_)), "asked of it: {frame:?}");
            }
            server.close().await;
        }
    }
    hub.stop().await;
}

/// While the record cannot say whether the thread's server takes its work, a
/// rewind is refused: never taken as on no machine, its files left as they
/// are. Read again, the server is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rewind_the_record_cannot_check_is_refused() {
    let mut w = World::start("amn-rewind-unread").await;
    let shop = w.shop.clone();
    let thread = w.thread("Ours", &shop, json!({ "target": format!("node:{}", w.server.0) }));
    w.say(&thread, "Write it");
    let server = &mut w.server.1;
    let made = server
        .until("its making", |frame| match frame {
            HubFrame::CreateThread(create) if create.thread == thread => Some(create.id.clone()),
            _ => None,
        })
        .await;
    server.applied(&made).await;
    let turn = turn_taken(server, &thread).await;
    let words = EntryBody::Message { from: turn.message.from.clone(), text: "Write it".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None };
    for piece in [EntryFrame { entry: Some(words), ..text_piece(&thread, 1, 1, false, "") }, mark_piece(&thread, 2, started()), mark_piece(&thread, 3, ended(TurnOutcome::Completed))] {
        server.send(&NodeFrame::Entry(piece)).await;
    }
    server.until("its turn, acknowledged", |frame| acked(frame, &thread, 3)).await;
    at_rest(&mut w.member, &[&thread]);

    // The server's row alone unreadable: the thread's own still is.
    let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let body: String = raw.query_row("SELECT body FROM r_node WHERE id = ?1", [w.server.0.as_str()], |row| row.get(0)).unwrap();
    let write = |body: &str| assert_eq!(raw.execute("UPDATE r_node SET body = ?1 WHERE id = ?2", [body, w.server.0.as_str()]).unwrap(), 1);
    let args = json!({ "thread": thread, "message_seq": 1, "restore_files": true });
    write("{}");
    let refused = w.member.cmd("thread.rewind", args.clone());
    write(&body);
    let refused = refused.expect_err("nothing said of its files").to_string();
    assert!(!refused.contains(SERVER), "{refused}");
    let row = w.member.thread(thread.as_str()).0;
    assert!(row["versions"].as_array().is_none_or(|versions| versions.len() <= 1), "not rewound: {row}");

    let mut member = w.member;
    let asking = tokio::task::spawn_blocking(move || member.cmd("thread.rewind", args));
    let asked = w.server.1.until("the rewind", |frame| match frame {
        HubFrame::Rewind(order) if order.thread == thread => Some(order.restore_files),
        _ => None,
    });
    assert!(asked.await, "its files are asked for");
    asking.abort();
    w.hub.stop().await;
}

/// The server says it runs system jobs, as any node does: it is sent none,
/// pinned or not, alone or beside a machine, and is not named in why. A
/// read-only consult goes to it only for a thread of its project; and one
/// that joined after the job's rows were read is passed over too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_is_sent_no_system_job_and_only_its_own_threads_read_only_consult() {
    let mut w = World::start("amn-asks").await;
    let (shop, other, server, studio) = (w.shop.clone(), w.other.clone(), w.server.0.clone(), w.studio.0.clone());
    let ours = w.thread("Ours", &shop, json!({ "target": format!("node:{server}") }));
    let theirs = w.thread("Theirs", &other, json!({}));
    let mut on_server = runs_asks(&w.hub, &server, SERVER_KEY).await;
    let unnamed = |why: &str| assert!(!why.contains(SERVER) && !why.contains(server.as_str()), "{why}");

    // The studio runs no system jobs yet: only the server could.
    let pinned = |thread: Option<&ThreadId>| AskExtra { pin_node: Some(server.clone()), read_only_thread: thread.cloned(), ..AskExtra::default() };
    for (what, kind, extra) in [
        ("Memory", JobKind::Memory, AskExtra::default()),
        ("naming", JobKind::Naming, AskExtra::default()),
        ("a consult", JobKind::Consult, AskExtra::default()),
        ("a consult pinned there", JobKind::Consult, pinned(None)),
        ("a read-only consult of another project's thread", JobKind::Consult, pinned(Some(&theirs))),
    ] {
        let why = tokio::time::timeout(Duration::from_secs(20), ask(&w.hub, kind, extra)).await.unwrap_or_else(|_| panic!("{what}: sent somewhere")).unwrap().unwrap_err();
        unnamed(&why);
    }
    // Its row not among those read: known by what was noted as it joined.
    let mut before = w.hub.asker.snapshot().await.unwrap();
    before.rows.nodes.retain(|node| node.id != server);
    let job = AskJob { kind: JobKind::Memory, choice: Choice::named("claude-code", "test-model-x", None), system: "s", prompt: "p", required: &[] };
    let why = tokio::time::timeout(Duration::from_secs(20), w.hub.asker.ask_on(job, AskExtra::default(), before)).await.expect("sent nowhere").unwrap_err();
    unnamed(&why);
    asked_nothing(&mut on_server).await;

    // Its own thread's folder is read there.
    let pending = ask(&w.hub, JobKind::Consult, pinned(Some(&ours)));
    let job = asked(&mut on_server).await;
    assert_eq!(job.read_only_thread.as_ref(), Some(&ours));
    answers(&mut on_server, &job).await;
    assert_eq!(pending.await.unwrap().unwrap().node, server);

    // Beside a machine that runs them, the machine takes them all.
    let mut on_studio = runs_asks(&w.hub, &studio, STUDIO_KEY).await;
    for kind in [JobKind::Memory, JobKind::Consult] {
        let pending = ask(&w.hub, kind, AskExtra::default());
        let job = asked(&mut on_studio).await;
        answers(&mut on_studio, &job).await;
        assert_eq!(pending.await.unwrap().unwrap().node, studio);
    }
    asked_nothing(&mut on_server).await;
    w.hub.stop().await;
}

/// A thread running on its project's server asks a read-only consult: it
/// runs there, on the thread's folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_on_its_projects_server_consults_read_only_there() {
    let mut w = World::start("amn-consult").await;
    let (shop, server) = (w.shop.clone(), w.server.0.clone());
    w.member.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    w.member.done("model.add", json!({ "name": "test-model-x", "names": { "harnesses": [{ "harness": "claude-code", "name": "test-model-x" }] }, "accounts": ["Plain"] }));
    w.server.1 = runs_asks(&w.hub, &server, SERVER_KEY).await;
    let ours = w.thread("Ours", &shop, json!({ "target": format!("node:{server}") }));
    w.say(&ours, "Deploy");
    serve(&w.hub, &mut w.server.1, &[&ours]).await;
    at_rest(&mut w.member, &[&ours]);
    let arguments = json!({ "question": "Where is the lock taken?", "model": "test-model-x", "harness": "claude-code", "read_only": true });
    w.server.1.send(&NodeFrame::ToolCall(ToolCallFrame { call: "call-1".into(), thread: ours.clone(), tool: "consult_model".into(), arguments, at: now_ms() })).await;
    let job = w
        .server
        .1
        .until("the consult's job", |frame| match frame {
            HubFrame::AskHarness(ask) => Some(Ok(ask.clone())),
            HubFrame::ToolResult(result) if result.call == "call-1" => Some(Err(result.error.clone())),
            _ => None,
        })
        .await
        .expect("run, not refused");
    assert_eq!(job.read_only_thread.as_ref(), Some(&ours));
    w.hub.stop().await;
}

const FROM_A_SERVER: &str = "this thread runs on an Agent-Managed server: no other machine's desktop is driven from there";

/// `node` dials again, saying `features`.
async fn dials(hub: &Hub, node: &NodeId, key: &str, features: &[&str]) -> StandIn {
    let stand = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node.as_str(), key, None, false, features).await {
        Greeted::Welcomed(stand, _) => stand,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected_when(hub, node, "its features", |nodes| features.iter().all(|feature| nodes.says(node, feature))).await;
    stand
}

/// Begins a turn of `thread` on `node`, and leaves it open.
async fn begins(node: &mut StandIn, thread: &ThreadId) {
    let turn = node
        .until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, 1, started()))).await;
    node.until("its start, acknowledged", |frame| acked(frame, thread, 1)).await;
}

fn desktop_call(thread: &ThreadId, id: &str, target: Option<&str>, op: CuaRpcOp) -> NodeFrame {
    NodeFrame::CuaRpcReq(CuaRpcReq { req_id: id.into(), thread: thread.clone(), target: target.map(str::to_owned), turn_mark: None, op })
}

fn click() -> CuaRpcOp {
    CuaRpcOp::Call { name: "click".into(), arguments: json!({ "x": 10, "y": 20 }) }
}

/// A server changed to call for a desktop the hub never told it of, in the
/// open turn of its own project's thread, which reaches that machine: every
/// call and list of tools is refused, in the same words whichever machine it
/// names, or none; no login is typed there for that thread; and the machine
/// is sent nothing. A thread of that project on a machine drives it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_drives_no_machines_desktop_though_its_threads_turn_is_open() {
    const LAPTOP_KEY: &str = "the-key-the-laptop-was-given-here";
    let mut w = World::start("amn-desktop").await;
    let (shop, server, studio) = (w.shop.clone(), w.server.0.clone(), w.studio.0.clone());
    let mut on_studio = dials(&w.hub, &studio, STUDIO_KEY, &["durable_steer", CUA_FEATURE, REMOTE_CUA_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_LOGIN_ANYWHERE_FEATURE]).await;
    on_studio.send(&NodeFrame::Cua(ComputerUseStatus { available: true, running: true, generation: 1, ..Default::default() })).await;
    let laptop: NodeId = IdGen::new().id(4);
    w.member.done("node.pair", json!({ "id": laptop, "name": "Laptop", "public_key": pill_hub::keys::digest(LAPTOP_KEY) }));
    let mut on_laptop = dials(&w.hub, &laptop, LAPTOP_KEY, &["durable_steer", REMOTE_CUA_FEATURE]).await;
    // The laptop is told of the studio; the server of no machine.
    let told = |frame: &HubFrame| match frame {
        HubFrame::CuaTargets(told) => Some(told.targets.iter().map(|target| target.node.clone()).collect::<Vec<_>>()),
        _ => None,
    };
    on_laptop.until("the studio's desktop", |frame| told(frame).filter(|targets| targets == std::slice::from_ref(&studio))).await;
    let mut on_server = dials(&w.hub, &server, SERVER_KEY, &["durable_steer", REMOTE_CUA_FEATURE]).await;
    assert_eq!(on_server.until("the machines it may drive", told).await, Vec::<NodeId>::new());

    let ours = w.thread("Ours", &shop, json!({ "target": format!("node:{server}") }));
    w.say(&ours, "Deploy");
    begins(&mut on_server, &ours).await;
    for (id, target, op) in [
        ("by-id", Some(studio.as_str()), click()),
        ("by-name", Some("Studio"), click()),
        ("the-one", None, click()),
        ("not-there", Some("No such machine"), click()),
        ("itself", Some(server.as_str()), click()),
        ("tools", Some(studio.as_str()), CuaRpcOp::ListTools),
    ] {
        on_server.send(&desktop_call(&ours, id, target, op)).await;
        let reply = on_server
            .until("the call's answer", |frame| match frame {
                HubFrame::CuaRpcReply(reply) if reply.req_id == id => Some(reply.clone()),
                _ => None,
            })
            .await;
        assert_eq!((reply.ok, reply.error.as_deref()), (false, Some(FROM_A_SERVER)), "{id}");
    }

    // Nor is a login its project may use typed on the studio's desktop.
    w.member.done("secret.save", json!({ "name": "MAC_LOGIN", "kind": "password", "value": json!({ "username": "me", "password": "hunter2-correct", "urls": [] }).to_string() }));
    w.member.done("secret.set_policy", json!({ "secret": "MAC_LOGIN", "projects": { shop.as_str(): { "mode": "blanket" } } }));
    let fill = json!({ "login": "MAC_LOGIN", "field": "password", "node": studio, "focused": true });
    let typed = tokio::time::timeout(QUIET * 10, w.hub.way.send(Actor::Thread { thread: ours.clone() }, None, "secret.login_fill", fill, vec![])).await.expect("refused at once");
    let refused = typed.expect_err("typed nowhere").to_string();
    assert!(refused.contains(FROM_A_SERVER), "{refused}");

    // The same call from the project's thread on a machine is passed on, and
    // is the first the studio was sent.
    let beside = w.thread("Beside", &shop, json!({ "target": format!("node:{laptop}") }));
    w.say(&beside, "Deploy");
    begins(&mut on_laptop, &beside).await;
    on_laptop.send(&desktop_call(&beside, "passed-on", Some(studio.as_str()), click())).await;
    let first = on_studio
        .until("a desktop order", |frame| match frame {
            HubFrame::CuaRpcReq(req) => Some(Ok(req.thread.clone())),
            HubFrame::VaultLoginFill(_) => Some(Err("a login")),
            _ => None,
        })
        .await;
    assert_eq!(first, Ok(beside));
    w.hub.stop().await;
}
