//! Remote computer use through the hub, with stand-in machines: a thread on
//! one machine drives another machine's desktop over the links both hold
//! to the hub. The hub tells each place which machines it may drive, picks
//! the one machine or the one named, puts its own turn on each call, passes
//! the machine's entries into the calling thread's list (only computer
//! use's, only from the machine it drives), lets live frames through only
//! from that machine, and stops, ends and refuses as the member and the
//! thread's turn say, failing closed.
//!
//! Run with `cargo test -p pill-hub --test nodes remote_cua::`.

use crate::common;

use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{ClientFrame, FeedFrame};
use pill_proto::cua::{ComputerUseStatus, CuaActionEvent, CuaActionKind, CuaActionStatus, CuaControl, CuaPipFrameEvent};
use pill_proto::remote_cua::{CuaEntryFrame, CuaRpcOp, CuaRpcReply, CuaRpcReq, CuaTargets, REMOTE_CUA_FEATURE};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnOutcome};
use pill_proto::ThreadId;
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(20);
const FEATURES: &[&str] = &["computer_use", REMOTE_CUA_FEATURE];

type Line = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

struct FeedClient {
    line: Line,
}

impl FeedClient {
    async fn dial(address: &str, token: &str) -> FeedClient {
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut client = FeedClient { line };
        client.say(json!({ "t": "hello", "token": token })).await;
        client
    }

    async fn say(&mut self, frame: Value) {
        let frame: ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        self.line.send(Message::Binary(encode(&frame, Packing::default()).to_vec())).await.expect("the frame is sent");
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&FeedFrame) -> Option<T>) -> T {
        loop {
            let frame = match tokio::time::timeout(QUICK, self.line.next()).await.unwrap_or_else(|_| panic!("{what} in time")) {
                Some(Ok(Message::Binary(bytes))) => decode::<FeedFrame>(&bytes, 64 << 20).expect("a frame of the feed's"),
                Some(Ok(_)) => continue,
                _ => panic!("the line closed while waiting for {what}"),
            };
            if let Some(found) = wanted(&frame) {
                return found;
            }
        }
    }

    /// Puts `thread` on this screen. Its pieces may also come unasked,
    /// before the hub has taken the open (a warm thread's, not `live`):
    /// only a `live` answer says it is open, and gets its live frames.
    async fn open(&mut self, thread: &ThreadId) {
        self.say(json!({ "t": "open", "thread": thread, "have": 0 })).await;
        let id = thread.clone();
        self.until("the thread's pieces", |frame| matches!(frame, FeedFrame::Pieces(p) if p.thread == id && p.live).then_some(())).await;
    }
}

async fn machine(hub: &HubProcess, name: &str) -> (String, StandIn) {
    let (id, key) = hub.pair(name);
    let node = connects(hub, &id, &key).await;
    (id, node)
}

/// A machine paired before, on its line now.
async fn connects(hub: &HubProcess, id: &str, key: &str) -> StandIn {
    match StandIn::hello_full(&hub.address(), id, key, None, false, FEATURES).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("{id} not welcomed: {why}"),
    }
}

fn status(available: bool) -> ComputerUseStatus {
    ComputerUseStatus { available, running: available, generation: 1, ..Default::default() }
}

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn call(req_id: &str, thread: &ThreadId, target: Option<&str>) -> NodeFrame {
    NodeFrame::CuaRpcReq(CuaRpcReq {
        req_id: req_id.into(),
        thread: thread.clone(),
        target: target.map(str::to_owned),
        // Whatever the caller says, the hub puts its own.
        turn_mark: Some(999_999),
        op: CuaRpcOp::Call { name: "click".into(), arguments: json!({ "x": 10, "y": 20 }) },
    })
}

async fn targets(node: &mut StandIn, what: &str, wanted: impl Fn(&CuaTargets) -> bool) -> CuaTargets {
    node.until(what, |f| match f {
        HubFrame::CuaTargets(t) if wanted(t) => Some(t.clone()),
        _ => None,
    })
    .await
}

async fn reply(node: &mut StandIn, req_id: &str) -> CuaRpcReply {
    let id = req_id.to_owned();
    node.until("the hub's answer", move |f| match f {
        HubFrame::CuaRpcReply(r) if r.req_id == id => Some(r.clone()),
        _ => None,
    })
    .await
}

async fn asked(node: &mut StandIn) -> CuaRpcReq {
    node.until("a remote call", |f| match f {
        HubFrame::CuaRpcReq(r) => Some(r.clone()),
        _ => None,
    })
    .await
}

fn action(thread: &ThreadId, id: &str) -> EntryBody {
    EntryBody::CuaAction {
        action: CuaActionEvent {
            action_id: id.into(),
            thread_id: thread.clone(),
            tool: "click".into(),
            kind: CuaActionKind::Click,
            summary: "Clicked \"Save\"".into(),
            app_name: Some("Safari".into()),
            status: CuaActionStatus::Running,
            started_at: now_ms(),
            duration_ms: None,
            coords: None,
            thumbnail_ref: None,
            error: None,
            error_kind: None,
            node: None,
            machine: None,
        },
    }
}

fn pip(thread: &ThreadId, seq: u64) -> NodeFrame {
    NodeFrame::CuaPip(CuaPipFrameEvent {
        thread_id: thread.clone(),
        seq,
        timestamp_ms: now_ms(),
        mime_type: "image/png".into(),
        width: 960,
        height: 600,
        data_base64: "iVBORw0KGgo=".into(),
        active_app: None,
        last_action_label: None,
        cursor: None,
        target_kind: None,
    })
}

/// Sends `thread` a message, and returns the turn `node` is handed for it,
/// taken there or not as `takes` says: its start is still to be written.
async fn handed(client: &mut Client, node: &mut StandIn, thread: &str, takes: bool) -> StartTurn {
    let id = thread_id(thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Use the desktop" }));
    let turn = node.until("a turn", |f| turn_of(f).filter(|t| t.thread == id)).await;
    if takes {
        node.applied(&turn.id).await;
    }
    turn
}

/// Writes a mark of `thread`'s turns, and waits until the hub has it.
async fn marks(node: &mut StandIn, thread: &ThreadId, seq: u64, mark: pill_proto::wire::TurnMark) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, mark))).await;
    let id = thread.clone();
    node.until("a mark, acknowledged", move |frame| acked(frame, &id, seq)).await;
}

/// Waits until `mac` is told that `thread`'s turn is over.
async fn let_go(mac: &mut StandIn, thread: &ThreadId) {
    let id = thread.clone();
    mac.until("the end of the thread's turn", move |f| match f {
        HubFrame::CuaRemoteTurnEnded(e) if e.thread == id => Some(()),
        _ => None,
    })
    .await;
}

/// Starts a turn of a new thread on `node`, and returns the thread.
async fn running(client: &mut Client, node: &mut StandIn, node_id: &str, title: &str, extra: Value) -> (String, ThreadId) {
    let mut args = json!({ "title": title, "harness": "a-harness", "target": format!("node:{node_id}") });
    if let (Some(args), Some(extra)) = (args.as_object_mut(), extra.as_object()) {
        args.extend(extra.clone());
    }
    let thread = client.created("thread.create", args);
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Use the desktop" }));
    let wanted = id.clone();
    let turn = node.until("a turn", |f| turn_of(f).filter(|t| t.thread == wanted)).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    let acked_id = id.clone();
    node.until("its first piece, acknowledged", move |frame| acked(frame, &acked_id, 1)).await;
    (thread, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_drives_another_machine_through_the_hub_and_only_as_the_hub_allows() {
    let scratch = Scratch::new("remote-cua");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");

    // A studio with no computer use of its own runs the thread; a MacBook
    // and a Mac mini take computer use from other places.
    let (studio_id, mut studio) = machine(&hub, "Studio").await;
    studio.send(&NodeFrame::Cua(status(false))).await;
    let (mac_id, mut mac) = machine(&hub, "MacBook Pro").await;
    mac.send(&NodeFrame::Cua(status(true))).await;
    let (mini_id, mut mini) = machine(&hub, "Mac mini").await;
    mini.send(&NodeFrame::Cua(status(true))).await;

    // The studio is told both, and which it is itself.
    let told = targets(&mut studio, "both machines", |t| t.targets.len() == 2).await;
    let mut names: Vec<&str> = told.targets.iter().map(|t| t.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Mac mini", "MacBook Pro"]);
    assert_eq!(told.this.as_ref().map(|t| t.node.to_string()), Some(studio_id.clone()));
    // Places says which machines take it.
    let listed = client.get("read", json!({ "name": "places.targets" }));
    let remote: Vec<(String, bool)> = listed["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["targets"].as_array().unwrap().clone())
        .filter(|t| t["kind"] == "node")
        .map(|t| (t["label"].as_str().unwrap().to_owned(), t["remote_computer_use"] == true))
        .collect();
    assert!(remote.contains(&("MacBook Pro".into(), true)) && remote.contains(&("Studio".into(), false)), "{remote:?}");

    let (thread, t) = running(&mut client, &mut studio, &studio_id, "Drives the Mac", json!({})).await;

    // Two machines and none named: the agent is told to pick one.
    studio.send(&call("r1", &t, None)).await;
    let r = reply(&mut studio, "r1").await;
    assert!(!r.ok && r.error.as_deref().unwrap().contains("pass `machine`"), "{r:?}");

    // Named in any case: passed on, with the hub's turn and its own id.
    studio.send(&call("r2", &t, Some("macbook pro"))).await;
    let req = asked(&mut mac).await;
    assert_eq!(req.thread, t);
    assert_eq!(req.turn_mark, Some(1), "the hub's turn, never the caller's");
    assert_ne!(req.req_id, "r2");
    assert!(matches!(&req.op, CuaRpcOp::Call { name, .. } if name == "click"));
    mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id.clone(), json!({ "content": [{ "type": "text", "text": "clicked" }] })))).await;
    let r = reply(&mut studio, "r2").await;
    assert!(r.ok, "{r:?}");
    assert_eq!(r.result.unwrap()["content"][0]["text"], "clicked");

    // An answer from a machine it was not sent to is dropped.
    studio.send(&call("r3", &t, Some(&mac_id))).await;
    let req = asked(&mut mac).await;
    mini.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id.clone(), json!({ "spoofed": true })))).await;
    mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id.clone(), json!({ "real": true })))).await;
    let r = reply(&mut studio, "r3").await;
    assert_eq!(r.result.unwrap(), json!({ "real": true }), "only the machine it went to answers");

    // The Mac mini stops taking calls from other places: the studio is
    // told, a call naming it is refused, and with one machine left none
    // needs naming.
    client.done("node.cua_configure", json!({ "node": mini_id, "remote_enabled": false }));
    targets(&mut studio, "the MacBook alone", |t| t.targets.len() == 1).await;
    studio.send(&call("r4", &t, Some("Mac mini"))).await;
    let r = reply(&mut studio, "r4").await;
    assert!(r.error.as_deref().unwrap().contains("Allow from other places"), "{r:?}");
    studio.send(&call("r5", &t, Some("Old iMac"))).await;
    assert!(reply(&mut studio, "r5").await.error.as_deref().unwrap().contains("No machine is named"));
    studio.send(&call("r6", &t, None)).await;
    let req = asked(&mut mac).await;

    // What the MacBook says of the call reaches the studio's thread, the
    // machine named on it: only computer use's own, only from the machine
    // it drives.
    // The Mac mini says the thread holds its desktop: a machine's own word
    // of its lease never lets it into the thread's list or its screens.
    let mut claims = status(true);
    claims.lease.holder = Some(t.clone());
    mini.send(&NodeFrame::Cua(claims)).await;
    mini.send(&NodeFrame::CuaEntry(CuaEntryFrame { thread: t.clone(), key: "cua_action:spoof".into(), open: true, entry: action(&t, "spoof") })).await;
    mac.send(&NodeFrame::CuaEntry(CuaEntryFrame { thread: t.clone(), key: "x".into(), open: false, entry: EntryBody::Text { text: "not computer use's".into() } })).await;
    // A key of another kind (another block's place) is never taken.
    mac.send(&NodeFrame::CuaEntry(CuaEntryFrame { thread: t.clone(), key: "consult:c1".into(), open: true, entry: action(&t, "over") })).await;
    mac.send(&NodeFrame::CuaEntry(CuaEntryFrame { thread: t.clone(), key: "cua_lease:x".into(), open: true, entry: action(&t, "mixed") })).await;
    // The machine that said it is named, whatever it said of itself.
    let EntryBody::CuaAction { action: mut credited } = action(&t, "a1") else { unreachable!() };
    credited.node = Some(mini_id.parse().unwrap());
    credited.machine = Some("Mac mini".into());
    mac.send(&NodeFrame::CuaEntry(CuaEntryFrame { thread: t.clone(), key: "cua_action:a1".into(), open: true, entry: EntryBody::CuaAction { action: credited } })).await;
    let said = studio
        .until("the machine's entry", |f| match f {
            HubFrame::CuaEntry(e) => Some(e.clone()),
            _ => None,
        })
        .await;
    assert_eq!(said.key, "cua_action:a1", "the spoofed, foreign and mis-keyed entries never came");
    let EntryBody::CuaAction { action } = &said.entry else { panic!("an action: {said:?}") };
    assert_eq!((action.node.as_ref().map(|n| n.to_string()), action.machine.as_deref()), (Some(mac_id.clone()), Some("MacBook Pro")));

    // Live frames of the thread: from the machine it drives, never another.
    // Two machines that connect later are paired before the phone is: the
    // command line lets no machine in after.
    let (lab_id, lab_key) = hub.pair("Lab Mac");
    let (twin_id, twin_key) = hub.pair("MacBook Pro");
    let paired = hub.cli(&["device", "A phone"]);
    let token = paired["token"].as_str().unwrap().to_owned();
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let mut screen = FeedClient::dial(&address, &token).await;
    screen.open(&t).await;
    mini.send(&pip(&t, 77)).await;
    mac.send(&pip(&t, 1)).await;
    let seq = screen
        .until("the thread's live frame", |f| match f {
            FeedFrame::CuaPip(p) if p.thread_id == t => Some(p.seq),
            _ => None,
        })
        .await;
    assert_eq!(seq, 1, "the Mac mini's frame was dropped, whatever it said of its lease");

    // The member stops its computer use: sent to the machine it drives,
    // the call under way ends at once, and no call goes for the rest of the
    // turn.
    // No machine named, and the MacBook has said nothing of its lease yet
    // (the call is under way): the hub knows where the call went.
    let stopped = client.done("thread.cua_stop", json!({ "thread": thread }));
    assert_eq!((stopped["output"]["kind"].as_str(), stopped["output"]["node"].as_str()), (Some("cua_asked"), Some(mac_id.as_str())), "{stopped}");
    let r = reply(&mut studio, "r6").await;
    assert!(!r.ok && r.error.as_deref().unwrap().contains("stopped"), "{r:?}");
    cut_and_stopped(&mut mac, &req.req_id, &t).await;
    studio.send(&call("r7", &t, None)).await;
    assert!(reply(&mut studio, "r7").await.error.as_deref().unwrap().contains("stopped this thread's computer use"));

    // The turn ends: the machine is told to let go, and no call goes.
    studio.send(&NodeFrame::Entry(mark_piece(&t, 2, ended(TurnOutcome::Completed)))).await;
    let ended_t = t.clone();
    mac.until("the end of the thread's turn", move |f| match f {
        HubFrame::CuaRemoteTurnEnded(e) if e.thread == ended_t => Some(()),
        _ => None,
    })
    .await;
    studio.send(&call("r8", &t, None)).await;
    assert!(reply(&mut studio, "r8").await.error.as_deref().unwrap().contains("turn has ended"));

    // Mid-turn, with no call under way and no lease said (an idle lease let
    // go), a stop still reaches the machine the turn drove.
    let (idle_thread, idle) = running(&mut client, &mut studio, &studio_id, "Drives it, then rests", json!({})).await;
    studio.send(&call("r12", &idle, Some(&mac_id))).await;
    let req = asked(&mut mac).await;
    mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id, json!({ "content": [] })))).await;
    assert!(reply(&mut studio, "r12").await.ok);
    let stopped = client.done("thread.cua_stop", json!({ "thread": idle_thread }));
    assert_eq!(stopped["output"]["node"].as_str(), Some(mac_id.as_str()), "{stopped}");
    let idle_id = idle.clone();
    mac.until("the idle thread's stop", move |f| match f {
        HubFrame::Cua(order) => matches!(&order.control, CuaControl::StopThread { thread } if thread == &idle_id).then_some(()),
        _ => None,
    })
    .await;
    studio.send(&NodeFrame::Entry(mark_piece(&idle, 2, ended(TurnOutcome::Completed)))).await;

    // The turn ends with a call under way on the MacBook: the step it cuts
    // is said closed in the thread's list (taken while the hub drains the
    // thread), and a step still said running then is never taken.
    let (_, cut) = running(&mut client, &mut studio, &studio_id, "Cut mid-call", json!({})).await;
    studio.send(&call("r19", &cut, Some(&mac_id))).await;
    asked(&mut mac).await;
    studio.send(&NodeFrame::Entry(mark_piece(&cut, 2, ended(TurnOutcome::Completed)))).await;
    let cut_t = cut.clone();
    mac.until("the end of the cut turn", move |f| match f {
        HubFrame::CuaRemoteTurnEnded(e) if e.thread == cut_t => Some(()),
        _ => None,
    })
    .await;
    mac.send(&NodeFrame::CuaEntry(CuaEntryFrame { thread: cut.clone(), key: "cua_action:late".into(), open: true, entry: self::action(&cut, "late") })).await;
    let EntryBody::CuaAction { action: mut closing } = self::action(&cut, "cut") else { unreachable!() };
    closing.status = CuaActionStatus::Stopped;
    closing.error_kind = Some(pill_proto::cua::CuaErrorKind::Stopped);
    mac.send(&NodeFrame::CuaEntry(CuaEntryFrame { thread: cut.clone(), key: "cua_action:cut".into(), open: false, entry: EntryBody::CuaAction { action: closing } })).await;
    let closed = studio
        .until("the cut step, closed", |f| match f {
            HubFrame::CuaEntry(e) => Some(e.clone()),
            _ => None,
        })
        .await;
    assert_eq!(closed.key, "cua_action:cut", "the step said running after the turn ended never came");
    let EntryBody::CuaAction { action: closed } = &closed.entry else { panic!("an action: {closed:?}") };
    assert_eq!(closed.status, CuaActionStatus::Stopped);

    // An archived thread drives no desktop (its tools are not even listed).
    client.done("thread.archive", json!({ "thread": idle_thread }));
    studio.send(&NodeFrame::CuaRpcReq(CuaRpcReq { req_id: "r13".into(), thread: idle.clone(), target: None, turn_mark: None, op: CuaRpcOp::ListTools })).await;
    assert!(reply(&mut studio, "r13").await.error.as_deref().unwrap().contains("archived"));

    // A thread whose role only reads drives no desktop, and a call for a
    // thread another machine runs is never taken.
    let (project, _) = client.project_with("Only reads", json!({ "harness": "a-harness", "reads_only": true }));
    let (_, reader) = running(&mut client, &mut studio, &studio_id, "Reads", json!({ "project": project })).await;
    studio.send(&call("r9", &reader, None)).await;
    assert!(reply(&mut studio, "r9").await.error.as_deref().unwrap().contains("only reads"));
    let (_, own) = running(&mut client, &mut mac, &mac_id, "On the MacBook", json!({})).await;
    studio.send(&call("r10", &own, None)).await;
    assert!(reply(&mut studio, "r10").await.error.as_deref().unwrap().contains("does not run at this place"));

    // A machine sealed away from the thread, and one that shares the
    // MacBook's name.
    let sealed = client.created("compartment.create", json!({ "name": "Lab work", "sealed": true }));
    let mut lab = connects(&hub, &lab_id, &lab_key).await;
    lab.send(&NodeFrame::Cua(status(true))).await;
    let rows = client.get("rows", json!({ "kind": "place" }));
    let place_of = |node: &str| rows.as_array().unwrap().iter().find(|r| r["row"]["node"] == node).map(|r| r["row"]["id"].as_str().unwrap().to_owned()).expect("the machine's place");
    client.done("reach.set", json!({ "target": { "kind": "place", "place": place_of(&lab_id) }, "reach": { "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": { "kind": "none" } } }));
    let mut twin = connects(&hub, &twin_id, &twin_key).await;
    twin.send(&NodeFrame::Cua(status(true))).await;
    let mac_place = place_of(&mac_id);
    let (_, t3) = running(&mut client, &mut studio, &studio_id, "Picks a machine", json!({})).await;
    // Out of reach: never named back, never confirmed.
    studio.send(&call("r14", &t3, Some("Lab Mac"))).await;
    let r = reply(&mut studio, "r14").await;
    let said = r.error.unwrap();
    assert!(said.contains("No machine is named `Lab Mac`") && !said.contains(&lab_id), "{said}");
    // Two of one name: picked by id or place, never by guess.
    studio.send(&call("r15", &t3, Some("MacBook Pro"))).await;
    assert!(reply(&mut studio, "r15").await.error.unwrap().contains("Several machines are named"));
    studio.send(&call("r16", &t3, Some(&mac_place))).await;
    let req = asked(&mut mac).await;
    mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id, json!({ "by": "place" })))).await;
    assert_eq!(reply(&mut studio, "r16").await.result.unwrap(), json!({ "by": "place" }));

    // The twin goes away with a call on it: the call fails.
    studio.send(&call("r17", &t3, Some(&twin_id))).await;
    asked(&mut twin).await;
    twin.close().await;
    let r = reply(&mut studio, "r17").await;
    assert!(r.error.as_deref().unwrap().contains("went away"), "{r:?}");

    // The studio goes away with a call on the MacBook: the call is
    // cancelled there, and the MacBook lets go of the thread.
    studio.send(&call("r18", &t3, Some(&mac_id))).await;
    let req = asked(&mut mac).await;
    studio.close().await;
    let (hub_id, gone) = (req.req_id.clone(), t3.clone());
    mac.until("the cancel of the call under way", move |f| match f {
        HubFrame::CuaRpcCancel(c) if c.req_id == hub_id => Some(()),
        _ => None,
    })
    .await;
    mac.until("the thread's turn ended with its place", move |f| match f {
        HubFrame::CuaRemoteTurnEnded(e) if e.thread == gone => Some(()),
        _ => None,
    })
    .await;
    drop(lab);
}

/// `itm_01MB648Z3NA4H0A7NSRJQ7TSFP`: a node sends what its harness asks
/// ahead of the pieces of its list, so a turn's first calls may be read long
/// before its start is written. They are passed on, in one turn from the
/// first of them to its end: under one mark, held to the member's stop past
/// its start, let go of as it ends, and never taken for the next one's. The
/// studio takes none of the hub's MCP servers: a turn given none is known as
/// well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_read_before_its_turns_start_is_written_is_passed_on_in_that_turn() {
    let mut s = stops("remote-cua-ahead").await;
    let thread = s.client.created("thread.create", json!({ "title": "Calls at once", "harness": "a-harness", "target": format!("node:{}", s.studio_id) }));
    let t = thread_id(&thread);

    // No turn of it was ever sent: nothing to call in.
    s.studio.send(&call("r0", &t, None)).await;
    assert!(!reply(&mut s.studio, "r0").await.ok, "a thread with no turn drives nothing");

    handed(&mut s.client, &mut s.studio, &thread, true).await;
    s.studio.send(&call("r1", &t, None)).await;
    let req = asked(&mut s.mac).await;
    let first = req.turn_mark.expect("the hub's turn");
    assert!(first < 0 && req.thread == t, "no piece's number, nor the caller's: {req:?}");
    s.mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id, json!({ "content": [] })))).await;
    assert!(reply(&mut s.studio, "r1").await.ok);

    // Its start is written: the same turn to the machine.
    marks(&mut s.studio, &t, 1, started()).await;
    s.studio.send(&call("r2", &t, None)).await;
    let req = asked(&mut s.mac).await;
    assert_eq!(req.turn_mark, Some(first), "one turn, before its start and after");
    s.mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id, json!({ "content": [] })))).await;
    assert!(reply(&mut s.studio, "r2").await.ok);

    // It ends: the machine lets go, and no call goes until the next.
    marks(&mut s.studio, &t, 2, ended(TurnOutcome::Completed)).await;
    let_go(&mut s.mac, &t).await;
    s.studio.send(&call("r3", &t, None)).await;
    assert!(reply(&mut s.studio, "r3").await.error.as_deref().unwrap().contains("turn has ended"));
    wait("its turn ended", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));

    // The next is stopped by the member ahead of its start: held to it once
    // that is written too.
    handed(&mut s.client, &mut s.studio, &thread, true).await;
    s.studio.send(&call("r4", &t, None)).await;
    let req = asked(&mut s.mac).await;
    let second = req.turn_mark.expect("the hub's turn");
    assert!(second < 0 && second != first, "another turn, another mark: {second} after {first}");
    s.client.done("thread.cua_stop", json!({ "thread": thread }));
    assert!(reply(&mut s.studio, "r4").await.error.as_deref().unwrap().contains("stopped"));
    cut_and_stopped(&mut s.mac, &req.req_id, &t).await;
    s.studio.send(&call("r5", &t, None)).await;
    assert!(reply(&mut s.studio, "r5").await.error.as_deref().unwrap().contains("stopped this thread's computer use"));
    marks(&mut s.studio, &t, 3, started()).await;
    s.studio.send(&call("r6", &t, None)).await;
    assert!(reply(&mut s.studio, "r6").await.error.as_deref().unwrap().contains("stopped this thread's computer use"), "stopped for all of the turn");
    marks(&mut s.studio, &t, 4, ended(TurnOutcome::Completed)).await;
    let_go(&mut s.mac, &t).await;
    wait("its second turn ended", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));

    // The stop was that turn's alone.
    handed(&mut s.client, &mut s.studio, &thread, true).await;
    s.studio.send(&call("r7", &t, None)).await;
    let req = asked(&mut s.mac).await;
    assert!(req.turn_mark.is_some_and(|mark| mark < 0 && mark != first && mark != second), "{req:?}");
}

/// `itm_01MB6B5Y74TTF7F15HCNPNF222`: the store writes every thread's pieces
/// one write after another, so one that takes long leaves a turn's start
/// taken and unwritten while the turn runs. Calls go by what the hub has
/// taken: a turn its node began by itself, which the hub never sent and so
/// knows by its start alone, calls at once, and is over as its end is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_goes_by_its_turns_marks_as_taken_while_the_store_is_held_up() {
    let mut s = stops("remote-cua-held-store").await;
    let (thread, t) = running(&mut s.client, &mut s.studio, &s.studio_id, "Wakes by itself", json!({})).await;
    marks(&mut s.studio, &t, 2, ended(TurnOutcome::Completed)).await;
    wait("its turn ended", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));

    let store = s.store();
    let written = |store: &rusqlite::Connection| written(store, &t);

    let since = held_up(&store);
    s.studio.send(&NodeFrame::Entry(mark_piece(&t, 3, started()))).await;
    s.studio.send(&call("r1", &t, None)).await;
    let req = asked(&mut s.mac).await;
    assert_eq!(req.turn_mark, Some(3), "the turn its node began");
    assert_eq!(written(&store), 2, "the premise: its start is not written");
    assert!(since.elapsed() < Duration::from_secs(4), "the premise: the store was held up all the while");
    store.execute_batch("COMMIT").unwrap();
    // Before the Mac answers: the two reach the studio in either order, and
    // a wait for one passes over the other.
    let id = t.clone();
    s.studio.until("its start, acknowledged", move |frame| acked(frame, &id, 3)).await;
    s.mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id, json!({ "content": [] })))).await;
    assert!(reply(&mut s.studio, "r1").await.ok);

    // Written, it is the same turn; and its end counts as it is taken too.
    s.studio.send(&call("r2", &t, None)).await;
    let req = asked(&mut s.mac).await;
    assert_eq!(req.turn_mark, Some(3));
    let since = held_up(&store);
    s.studio.send(&NodeFrame::Entry(mark_piece(&t, 4, ended(TurnOutcome::Completed)))).await;
    let_go(&mut s.mac, &t).await;
    s.studio.send(&call("r3", &t, None)).await;
    assert!(reply(&mut s.studio, "r3").await.error.as_deref().unwrap().contains("turn has ended"));
    assert_eq!(written(&store), 3, "the premise: its end is not written");
    assert!(since.elapsed() < Duration::from_secs(4), "the premise: the store was held up all the while");
    store.execute_batch("COMMIT").unwrap();
}

/// Holds the hub's transcript store up from here to the `COMMIT`: another
/// connection writes, and the hub's own waits for it, for less than the 5 s
/// after which it would give up.
fn held_up(store: &rusqlite::Connection) -> std::time::Instant {
    store.execute_batch("BEGIN IMMEDIATE").unwrap();
    std::time::Instant::now()
}

/// The last piece of `thread` on disk.
fn written(store: &rusqlite::Connection, thread: &ThreadId) -> i64 {
    store.query_row("SELECT last_seq FROM thread WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap()
}

/// A turn the record ended before its node began it drives nothing, though
/// its node's start of it comes and waits to be written: the hub has not
/// said yet whether that turn is let in again or stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_ended_before_it_began_calls_nothing_by_its_unwritten_start() {
    let mut s = stops("remote-cua-ended-unwritten").await;
    let (thread, t) = running(&mut s.client, &mut s.studio, &s.studio_id, "Begins too late", json!({})).await;
    marks(&mut s.studio, &t, 2, ended(TurnOutcome::Completed)).await;
    wait("its turn ended", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));
    let turn = handed(&mut s.client, &mut s.studio, &thread, false).await;
    s.client.done("thread.interrupt", json!({ "thread": thread }));
    let id = t.clone();
    let stop = s
        .studio
        .until("the stop", move |f| match f {
            HubFrame::Interrupt(order) if order.thread == id => Some(order.id.clone()),
            _ => None,
        })
        .await;
    s.studio.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: turn.id.clone(), ok: false, error: Some("stopped before it began".into()), stopped: true, rotated: false })).await;
    s.studio.applied(&stop).await;
    wait("its turn over in the record", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));

    let store = s.store();
    let since = held_up(&store);
    let mut start = started();
    if let pill_proto::wire::TurnMark::Started { turn_id, .. } = &mut start {
        *turn_id = turn.turn_id();
        assert!(turn_id.is_some(), "the premise: it names its turn");
    }
    s.studio.send(&NodeFrame::Entry(mark_piece(&t, 3, start))).await;
    s.studio.send(&call("r1", &t, None)).await;
    let r = reply(&mut s.studio, "r1").await;
    assert!(!r.ok && r.error.as_deref().unwrap().contains("turn has ended"), "{r:?}");
    assert_eq!(written(&store, &t), 2, "the premise: its start is not written");
    assert!(since.elapsed() < Duration::from_secs(4), "the premise: the store was held up all the while");
    store.execute_batch("COMMIT").unwrap();
}

/// A turn its node began by itself calls while its start waits to be
/// written, but not once its thread may start no new work (its project
/// paused): the call under way ends, the machine lets go, and none follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_its_node_began_lets_go_as_its_thread_is_held_before_its_start_is_written() {
    let mut s = stops("remote-cua-held-unwritten").await;
    let project = s.client.created("project.create", json!({ "name": "Paused soon" }));
    let (thread, t) = running(&mut s.client, &mut s.studio, &s.studio_id, "Wakes in a paused project", json!({ "project": project })).await;
    marks(&mut s.studio, &t, 2, ended(TurnOutcome::Completed)).await;
    wait("its turn ended", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));

    let store = s.store();
    let since = held_up(&store);
    s.studio.send(&NodeFrame::Entry(mark_piece(&t, 3, started()))).await;
    s.studio.send(&call("r1", &t, None)).await;
    assert_eq!(asked(&mut s.mac).await.turn_mark, Some(3), "nothing holds it");
    s.client.done("project.pause", json!({ "project": project, "reason": "Holiday" }));
    let r = reply(&mut s.studio, "r1").await;
    assert!(!r.ok && r.error.as_deref().unwrap().contains("turn has ended"), "{r:?}");
    let_go(&mut s.mac, &t).await;
    s.studio.send(&call("r2", &t, None)).await;
    assert!(reply(&mut s.studio, "r2").await.error.as_deref().unwrap().contains("turn has ended"));
    assert_eq!(written(&store, &t), 2, "the premise: its start is not written");
    assert!(since.elapsed() < Duration::from_secs(4), "the premise: the store was held up all the while");
    store.execute_batch("COMMIT").unwrap();
}

/// The member's stop of a turn's computer use is for all of that turn, one
/// its node began by itself too: its thread held and let go of again, all
/// before its start is written, lifts none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_outlasts_its_thread_being_held_before_its_start_is_written() {
    let mut s = stops("remote-cua-held-stopped").await;
    let project = s.client.created("project.create", json!({ "name": "Paused for a moment" }));
    let (thread, t) = running(&mut s.client, &mut s.studio, &s.studio_id, "Stopped, then held", json!({ "project": project })).await;
    marks(&mut s.studio, &t, 2, ended(TurnOutcome::Completed)).await;
    wait("its turn ended", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));

    let store = s.store();
    let since = held_up(&store);
    s.studio.send(&NodeFrame::Entry(mark_piece(&t, 3, started()))).await;
    s.studio.send(&call("r1", &t, None)).await;
    let req = asked(&mut s.mac).await;
    s.client.done("thread.cua_stop", json!({ "thread": thread }));
    assert!(reply(&mut s.studio, "r1").await.error.as_deref().unwrap().contains("stopped"));
    cut_and_stopped(&mut s.mac, &req.req_id, &t).await;
    s.client.done("project.pause", json!({ "project": project, "reason": "Holiday" }));
    let_go(&mut s.mac, &t).await;
    s.client.done("project.resume", json!({ "project": project }));
    s.studio.send(&call("r2", &t, None)).await;
    let r = tokio::time::timeout(Duration::from_secs(3), reply(&mut s.studio, "r2")).await.expect("a call after the stop is refused at once, never sent on");
    assert!(r.error.as_deref().unwrap().contains("stopped this thread's computer use"), "{r:?}");
    assert_eq!(written(&store, &t), 2, "the premise: its start is not written");
    assert!(since.elapsed() < Duration::from_secs(4), "the premise: the store was held up all the while");
    store.execute_batch("COMMIT").unwrap();
}

/// A turn whose call went ahead of its start, and that is stopped before it
/// ever begins, has no piece to say it is over: the record does. The call
/// under way ends, the machine lets go, and no call goes after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_that_never_began_lets_go_of_the_machine_it_drove() {
    let mut s = stops("remote-cua-never-began").await;
    let thread = s.client.created("thread.create", json!({ "title": "Never begins", "harness": "a-harness", "target": format!("node:{}", s.studio_id) }));
    let t = thread_id(&thread);
    let turn = handed(&mut s.client, &mut s.studio, &thread, false).await;
    s.studio.send(&call("r1", &t, None)).await;
    let req = asked(&mut s.mac).await;

    s.client.done("thread.interrupt", json!({ "thread": thread }));
    let id = t.clone();
    let stop = s
        .studio
        .until("the stop", move |f| match f {
            HubFrame::Interrupt(order) if order.thread == id => Some(order.id.clone()),
            _ => None,
        })
        .await;
    s.studio.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: turn.id.clone(), ok: false, error: Some("stopped before it began".into()), stopped: true, rotated: false })).await;
    s.studio.applied(&stop).await;
    wait("its turn over in the record", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));

    let r = reply(&mut s.studio, "r1").await;
    assert!(!r.ok && r.error.as_deref().unwrap().contains("turn has ended"), "{r:?}");
    let hub_id = req.req_id.clone();
    s.mac
        .until("the cancel of the call under way", move |f| match f {
            HubFrame::CuaRpcCancel(c) if c.req_id == hub_id => Some(()),
            _ => None,
        })
        .await;
    let_go(&mut s.mac, &t).await;
    s.studio.send(&call("r2", &t, None)).await;
    assert!(reply(&mut s.studio, "r2").await.error.as_deref().unwrap().contains("turn has ended"));
}

/// Interrupts `thread`'s turn `turn`, sent to the studio, before it begins
/// there, and waits until the record has it over.
async fn cut_before_it_began(s: &mut Stops, thread: &str, turn: &StartTurn) {
    s.client.done("thread.interrupt", json!({ "thread": thread }));
    let id = turn.thread.clone();
    let stop = s
        .studio
        .until("the stop", move |f| match f {
            HubFrame::Interrupt(order) if order.thread == id => Some(order.id.clone()),
            _ => None,
        })
        .await;
    s.studio.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: turn.id.clone(), ok: false, error: Some("stopped before it began".into()), stopped: true, rotated: false })).await;
    s.studio.applied(&stop).await;
    wait("its turn over in the record", QUICK, || s.client.thread(thread).0["turn"].is_null().then_some(()));
}

/// `turn`'s start, naming it.
fn start_of(turn: &StartTurn) -> pill_proto::wire::TurnMark {
    let named = turn.turn_id();
    assert!(named.is_some(), "the premise: it names its turn");
    pill_proto::wire::TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: named }
}

/// `turn`'s end, naming it.
fn end_of(turn: &StartTurn) -> pill_proto::wire::TurnMark {
    pill_proto::wire::TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: None, grant: None, prompt_persisted: false, turn_id: turn.turn_id() }
}

/// A thread whose turn was cut before its start came, and the next one, sent
/// to the studio since and yet to start: both, the thread's pieces at 2.
async fn cut_then_sent(s: &mut Stops, title: &str) -> (String, ThreadId, StartTurn, StartTurn) {
    let studio_id = s.studio_id.clone();
    let (thread, t) = running(&mut s.client, &mut s.studio, &studio_id, title, json!({})).await;
    marks(&mut s.studio, &t, 2, ended(TurnOutcome::Completed)).await;
    wait("its turn ended", QUICK, || s.client.thread(&thread).0["turn"].is_null().then_some(()));
    let cut = handed(&mut s.client, &mut s.studio, &thread, false).await;
    cut_before_it_began(s, &thread, &cut).await;
    let next = handed(&mut s.client, &mut s.studio, &thread, true).await;
    assert_ne!(cut.turn_id(), next.turn_id(), "the premise: two turns");
    (thread, t, cut, next)
}

/// The member's stop of a turn yet to start outlasts the late start and end
/// of the one cut before it: they are not its own, and lift none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_outlasts_the_late_pieces_of_the_turn_cut_before() {
    let mut s = stops("remote-cua-late-stopped").await;
    let (thread, t, cut, next) = cut_then_sent(&mut s, "Stopped, then a late end").await;
    s.studio.send(&call("r0", &t, None)).await;
    let req = asked(&mut s.mac).await;
    s.client.done("thread.cua_stop", json!({ "thread": thread }));
    assert!(reply(&mut s.studio, "r0").await.error.as_deref().unwrap().contains("stopped"));
    cut_and_stopped(&mut s.mac, &req.req_id, &t).await;
    for (seq, mark, what) in [(3, start_of(&cut), "the cut one's start"), (4, end_of(&cut), "the cut one's end"), (5, start_of(&next), "its own start")] {
        marks(&mut s.studio, &t, seq, mark).await;
        let id = format!("r{seq}");
        s.studio.send(&call(&id, &t, None)).await;
        let r = tokio::time::timeout(Duration::from_secs(5), reply(&mut s.studio, &id)).await.unwrap_or_else(|_| panic!("after {what}, a call is refused at once, never sent on"));
        assert!(r.error.as_deref().unwrap_or_default().contains("stopped this thread's computer use"), "after {what}: {r:?}");
    }
}

/// Nor do they take anything from it where it was not stopped: its calls go
/// on as one turn's, and the call under way is not cut by the other's end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_keeps_its_machine_past_the_late_pieces_of_the_one_cut_before() {
    let mut s = stops("remote-cua-late-kept").await;
    let (_, t, cut, next) = cut_then_sent(&mut s, "Drives past a late end").await;
    s.studio.send(&call("r0", &t, None)).await;
    let under_way = asked(&mut s.mac).await;
    let mark = under_way.turn_mark.expect("the hub's turn");
    assert!(mark < 0, "the premise: its start is not taken");
    for (seq, piece, what) in [(3, start_of(&cut), "the cut one's start"), (4, end_of(&cut), "the cut one's end"), (5, start_of(&next), "its own start")] {
        marks(&mut s.studio, &t, seq, piece).await;
        let id = format!("r{seq}");
        s.studio.send(&call(&id, &t, None)).await;
        let req = tokio::time::timeout(Duration::from_secs(5), asked(&mut s.mac)).await.unwrap_or_else(|_| panic!("after {what}, its call goes on"));
        assert_eq!(req.turn_mark, Some(mark), "after {what}: one turn");
        s.mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id, json!({ "content": [] })))).await;
        assert!(reply(&mut s.studio, &id).await.ok, "after {what}");
    }
    s.mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(under_way.req_id, json!({ "content": [] })))).await;
    assert!(reply(&mut s.studio, "r0").await.ok, "never cut");
    marks(&mut s.studio, &t, 6, end_of(&next)).await;
    let_go(&mut s.mac, &t).await;
}

// --- a real cloud sandbox's link -------------------------------------------

/// A stand-in sandbox provider: each sandbox a folder, its secret written
/// by `exec`, its endpoint the stand-in sandbox server below.
#[cfg(unix)]
const PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
gone() { echo "{\"error\":{\"code\":\"not_found\",\"message\":\"no such sandbox\"}}"; exit 1; }
case "$c" in
describe) echo '{"api":1,"name":"Mock Cloud","create":["project","ttl","from","inbound","isolated"],"fields":{"live_sandboxes":true,"stop_action":true},"capabilities":{"endpoint":true,"resume":true}}' ;;
create) n="sb-$$"; mkdir "$root/$n"; echo running > "$root/$n/state"; echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; [ -d "$root/$1" ] || gone; echo "{\"id\":\"$1\",\"state\":\"$(cat "$root/$1/state")\"}" ;;
endpoint) shift; id="$1"; [ -d "$root/$id" ] || gone; echo "{\"url\":\"http://127.0.0.1:$(cat "$here/port")/?_token=tok-$id\",\"port\":41932,\"public\":false}" ;;
exec) shift; id="$1"; [ -d "$root/$id" ] || exit 1
  case "$*" in *sandbox-secret*) cat > "$root/$id/secret" ;; *) cat > /dev/null ;; esac ;;
resume) shift; id="$1"; [ -d "$root/$id" ] || gone; echo running > "$root/$id/state"; echo "{\"id\":\"$id\",\"state\":\"running\"}" ;;
stop) shift; id="$1"; [ -d "$root/$id" ] || gone; echo stopped > "$root/$id/state"; echo "{\"id\":\"$id\",\"state\":\"stopped\"}" ;;
destroy) shift; rm -rf "$root/$1"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
list) echo '{"sandboxes":[],"next":null}' ;;
count) echo '{"active":0}' ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

/// The hub's connection to the stand-in sandbox server, which says it
/// takes computer use from one place to another.
#[cfg(unix)]
struct SandboxConn {
    socket: tokio_tungstenite::WebSocketStream<TcpStream>,
    /// What the hub said it holds of each thread: pieces go on from there.
    have: Vec<pill_proto::wire::Ack>,
}

#[cfg(unix)]
impl SandboxConn {
    async fn send(&mut self, frame: &NodeFrame) {
        self.socket.send(Message::Text(serde_json::to_string(frame).unwrap())).await.expect("sent");
    }

    /// Reads until `wanted` picks a frame, answering what asks to be; every
    /// frame read is noted in `seen`, by its tag.
    async fn until<T>(&mut self, what: &str, seen: &mut Vec<String>, mut wanted: impl FnMut(&HubFrame) -> Option<T>) -> T {
        loop {
            let text = loop {
                match tokio::time::timeout(QUICK, self.socket.next()).await.unwrap_or_else(|_| panic!("{what} in time")) {
                    Some(Ok(Message::Text(text))) => break text,
                    Some(Ok(_)) => continue,
                    other => panic!("the link ended waiting for {what}: {other:?}"),
                }
            };
            let frame: HubFrame = serde_json::from_str(&text).unwrap();
            seen.push(serde_json::from_str::<Value>(&text).unwrap()["frame"].as_str().unwrap_or_default().to_owned());
            if let Some(found) = wanted(&frame) {
                return found;
            }
            let id = match &frame {
                HubFrame::CreateThread(c) => Some(c.id.clone()),
                HubFrame::Settings(s) => Some(s.id.clone()),
                HubFrame::Tools(t) => Some(t.id.clone()),
                _ => None,
            };
            if let Some(id) = id {
                self.send(&NodeFrame::Applied(pill_proto::wire::Applied { id, ok: true, error: None, stopped: false, rotated: false })).await;
            }
        }
    }
}

/// Listens where the plugin's `endpoint` points; each connection that
/// brings its sandbox's secret says hello as a sandbox server that speaks
/// remote computer use, and is handed to the test once welcomed.
#[cfg(unix)]
async fn sandbox_server(here: &std::path::Path) -> tokio::sync::mpsc::UnboundedReceiver<SandboxConn> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    std::fs::write(here.join("port"), listener.local_addr().unwrap().port().to_string()).unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let here = here.to_path_buf();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let (here, tx) = (here.clone(), tx.clone());
            tokio::spawn(async move {
                #[allow(clippy::result_large_err)]
                let check = move |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                    use tokio_tungstenite::tungstenite::http;
                    let sandbox = req.uri().query().and_then(|q| q.strip_prefix("_token=tok-")).unwrap_or_default().to_owned();
                    let kept = std::fs::read_to_string(here.join("boxes").join(&sandbox).join("secret")).unwrap_or_default();
                    let given = req.headers().get("x-pill-sandbox-secret").and_then(|v| v.to_str().ok()).unwrap_or_default();
                    if req.uri().path() == "/ws" && !kept.trim().is_empty() && given == kept.trim() {
                        Ok(resp)
                    } else {
                        Err(http::Response::builder().status(401).body(Some("refused".to_owned())).unwrap())
                    }
                };
                let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, check).await else { return };
                let hello = NodeFrame::Hello(pill_proto::wire::Hello {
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
                    threads_dir: None,
                    home: None,
                    wire: pill_proto::wire::WIRE_VERSION,
                    min_version: None,
                    max_version: None,
                    features: ["gateway_tunnel", pill_proto::wire::THREAD_BASES_FEATURE, "computer_use", REMOTE_CUA_FEATURE].map(str::to_owned).to_vec(),
                    node: pill_proto::IdGen::new().id(1),
                    key: "a-sandbox-servers-own-key".into(),
                    engine: "stand-in".into(),
                    version: pill_hub::config::VERSION.to_owned(),
                    carries: Default::default(),
                    live: None,
                    sends_bodies: true,
                    join: None,
                    machine: None,
                    os: None,
                });
                socket.send(Message::Text(serde_json::to_string(&hello).unwrap())).await.unwrap();
                loop {
                    match tokio::time::timeout(QUICK, socket.next()).await {
                        Ok(Some(Ok(Message::Text(text)))) => {
                            if let Ok(HubFrame::Welcome(welcome)) = serde_json::from_str::<HubFrame>(&text) {
                                let _ = tx.send(SandboxConn { socket, have: welcome.have });
                                return;
                            }
                        }
                        Ok(Some(Ok(_))) => continue,
                        _ => return,
                    }
                }
            });
        }
    });
    rx
}

/// A hub with a studio that has no computer use of its own and a MacBook
/// that takes computer use from other places, and a watcher thread whose
/// turn ran and ended, its token kept: between turns it acts on no word of
/// the member's, so a stop it asks for is asked of him.
struct Stops {
    client: Client,
    agent: Client,
    studio_id: String,
    studio: StandIn,
    mac_id: String,
    mac: StandIn,
    hub: HubProcess,
    _scratch: Scratch,
}

async fn stops(name: &str) -> Stops {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (studio_id, mut studio) = machine(&hub, "Studio").await;
    studio.send(&NodeFrame::Cua(status(false))).await;
    let (mac_id, mut mac) = machine(&hub, "MacBook Pro").await;
    mac.send(&NodeFrame::Cua(status(true))).await;
    targets(&mut studio, "the MacBook", |t| t.targets.len() == 1).await;
    let watcher = client.created("thread.create", json!({ "title": "Watches", "harness": "a-harness", "target": format!("node:{studio_id}") }));
    let w = thread_id(&watcher);
    client.done("thread.send", json!({ "thread": watcher, "text": "Keep an eye on it" }));
    let wanted = w.clone();
    let turn = studio.until("the watcher's turn", |f| turn_of(f).filter(|turn| turn.thread == wanted)).await;
    studio.applied(&turn.id).await;
    studio.send(&NodeFrame::Entry(mark_piece(&w, 1, started()))).await;
    let acked_id = w.clone();
    studio.until("its first piece, acknowledged", move |frame| acked(frame, &acked_id, 1)).await;
    studio.send(&NodeFrame::Entry(mark_piece(&w, 2, ended(TurnOutcome::Completed)))).await;
    wait("the watcher's turn ended", QUICK, || client.thread(&watcher).0["turn"].is_null().then_some(()));
    let agent = Client::connect(&hub.socket(), json!({ "kind": "thread", "token": turn.token }));
    Stops { client, agent, studio_id, studio, mac_id, mac, hub, _scratch: scratch }
}

impl Stops {
    /// A connection of the test's own to the hub's transcript store.
    fn store(&self) -> rusqlite::Connection {
        let store = rusqlite::Connection::open(self.hub.data.join("transcripts.db")).unwrap();
        store.busy_timeout(Duration::from_secs(5)).unwrap();
        store
    }

    /// The watcher asks to stop `thread`'s computer use (on `node`, when
    /// named): the member is asked. The ask and its one part.
    fn asked(&mut self, thread: &str, node: Option<&str>) -> (String, String) {
        let mut args = json!({ "thread": thread });
        if let Some(node) = node {
            args["node"] = json!(node);
        }
        let sent = self.agent.done("thread.cua_stop", args);
        assert_eq!(sent["output"]["kind"], "raised", "the watcher's stop is asked of the member: {sent}");
        let ask = sent["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {sent}")).to_owned();
        let part = sent["output"]["ask"]["parts"][0]["id"].as_str().unwrap().to_owned();
        (ask, part)
    }

    fn yes(&mut self, ask: &str, part: &str) -> Result<Value, Value> {
        self.client.cmd("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }))
    }

    /// What the member's yes to `ask` was used as (`ask.answer_used`):
    /// `None` when it was done; panics when it was never used.
    fn unapplied(&mut self, ask: &str) -> Option<String> {
        let events = self.client.events();
        let used = events.iter().find(|e| e["kind"] == "ask.answer_used" && e["row"]["id"] == ask).unwrap_or_else(|| panic!("the yes to {ask} was never used"));
        used["detail"]["unapplied"].as_str().map(str::to_owned)
    }
}

/// The MacBook is told both the cancel of the call under way (`req_id`)
/// and the order to stop `thread`, in whichever order they come.
async fn cut_and_stopped(mac: &mut StandIn, req_id: &str, thread: &ThreadId) {
    let (mut cancelled, mut ordered) = (false, false);
    while !(cancelled && ordered) {
        let (cancel, order) = mac
            .until("the cancel and the stop order", |f| match f {
                HubFrame::CuaRpcCancel(c) if c.req_id == req_id => Some((true, false)),
                HubFrame::Cua(order) if matches!(&order.control, CuaControl::StopThread { thread: t } if t == thread) => Some((false, true)),
                _ => None,
            })
            .await;
        cancelled |= cancel;
        ordered |= order;
    }
}

/// A thread's stop of another thread's computer use, asked of the member
/// and said yes to (M2): his yes is sent again through the hub as him
/// (`hub_finishes`), as his own stop is. With no machine named the hub
/// fills in the machines it passed the driving thread's calls to this turn
/// (`resolved_nodes`), so the stop reaches the MacBook whose lease report
/// has not come yet (the call is under way); named, it goes to the
/// MacBook. Either way the call under way ends at once and no call goes
/// for the rest of the turn. Taken by the record alone, an unnamed one
/// reached only the studio the thread runs on, which has no computer use,
/// and a named one never cut the call under way.
async fn a_threads_stop_said_yes_to(named: bool) {
    let mut s = stops(if named { "remote-cua-asked-named-stop" } else { "remote-cua-asked-stop" }).await;
    let studio_id = s.studio_id.clone();
    let (thread, t) = running(&mut s.client, &mut s.studio, &studio_id, "Drives the Mac", json!({})).await;

    // A call goes to the MacBook and is under way: it has said nothing of
    // a lease.
    s.studio.send(&call("r1", &t, None)).await;
    let req = asked(&mut s.mac).await;
    assert_eq!(req.thread, t);

    let mac_id = s.mac_id.clone();
    let (ask, part) = s.asked(&thread, named.then_some(mac_id.as_str()));
    s.yes(&ask, &part).unwrap_or_else(|refused| panic!("the yes was refused: {refused}"));
    let r = reply(&mut s.studio, "r1").await;
    assert!(!r.ok && r.error.as_deref().unwrap().contains("stopped"), "the call under way ends at once: {r:?}");
    cut_and_stopped(&mut s.mac, &req.req_id, &t).await;
    s.studio.send(&call("r2", &t, None)).await;
    assert!(reply(&mut s.studio, "r2").await.error.as_deref().unwrap().contains("stopped this thread's computer use"), "no call goes for the rest of the turn");

    // The yes is used as done, and the stop was the MacBook's.
    assert_eq!(s.unapplied(&ask), None, "the yes was done");
    let asked_mac = s.client.events().iter().any(|e| e["kind"] == "node.cua_asked" && e["row"]["id"] == mac_id.as_str() && e["detail"]["thread"] == thread.as_str());
    assert!(asked_mac, "the stop was asked of the MacBook");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_stop_said_yes_to_reaches_the_machine_the_hub_passed_the_calls_to() {
    a_threads_stop_said_yes_to(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_stop_of_a_named_machine_said_yes_to_cuts_the_call_under_way() {
    a_threads_stop_said_yes_to(true).await;
}

/// A yes to a thread's stop refused as it is told (the turn it was asked
/// for ended, on a machine with no computer use, with nothing driven) is
/// spent (`spent_when_refused`): the member is told it could not be done
/// and the yes is used, never kept to be done again at a later start,
/// where it would cut a later turn nobody asked to stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_yes_to_a_threads_stop_is_spent() {
    let mut s = stops("remote-cua-refused-stop").await;
    let studio_id = s.studio_id.clone();
    let (thread, t) = running(&mut s.client, &mut s.studio, &studio_id, "Rests", json!({})).await;
    let (ask, part) = s.asked(&thread, None);
    // Its turn ends before the member answers, with no call made.
    s.studio.send(&NodeFrame::Entry(mark_piece(&t, 2, ended(TurnOutcome::Completed)))).await;
    let client = &mut s.client;
    wait("its turn ended", QUICK, || client.thread(&thread).0["turn"].is_null().then_some(()));

    let refused = s.yes(&ask, &part).expect_err("a stop with nothing to stop is refused");
    let why = refused.to_string();
    assert!(why.contains("could not be done") && !why.contains("was kept"), "refused and spent: {why}");
    let unapplied = s.unapplied(&ask).expect("used as not done");
    assert!(unapplied.contains("could not be done"), "{unapplied}");
    let answer = &s.client.ask_row(&ask)["parts"][0]["answer"];
    assert!(!answer["used"].is_null(), "a refused yes was left to be done again: {answer}");
    // Nothing was sent to the MacBook for it.
    assert!(!s.client.events().iter().any(|e| e["kind"] == "node.cua_asked" && e["detail"]["thread"] == thread.as_str()), "no stop was asked");
}

/// A thread's fresh look of a machine, or press of one of its permissions,
/// is asked of the member; said yes to once the machine is away, it is
/// refused as it means something only now (`hub_acts_first`), and the yes
/// is spent (`spent_when_refused`): the member is told it could not be
/// done and the yes is used, never kept to be tried again at a later start,
/// before the machines are back, and refused again unseen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_yes_to_a_machines_look_or_permission_press_is_spent() {
    let mut s = stops("remote-cua-refused-look").await;
    let mac_id = s.mac_id.clone();
    let mut asks = Vec::new();
    for (name, args) in [
        ("node.cua_refresh", json!({ "node": mac_id })),
        ("node.cua_permission_open", json!({ "node": mac_id, "permission": "screen_recording" })),
        ("node.cua_permission_request", json!({ "node": mac_id, "permission": "automation" })),
    ] {
        let sent = s.agent.done(name, args);
        assert_eq!(sent["output"]["kind"], "raised", "{name} is asked of the member: {sent}");
        let ask = sent["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {sent}")).to_owned();
        let part = sent["output"]["ask"]["parts"][0]["id"].as_str().unwrap().to_owned();
        asks.push((name, ask, part));
    }

    // The MacBook goes away before the member answers.
    let Stops { mut client, mac, .. } = s;
    mac.close().await;
    wait("the MacBook away", QUICK, || {
        let refused = client.cmd("node.cua_refresh", json!({ "node": mac_id })).err()?;
        refused.to_string().contains("is away: nothing was sent").then_some(())
    });

    for (name, ask, part) in asks {
        let refused = client.cmd("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } })).expect_err("a look at a machine away is refused");
        let why = refused.to_string();
        assert!(why.contains("could not be done") && why.contains("is away") && !why.contains("was kept"), "{name}: refused and spent: {why}");
        let events = client.events();
        let used = events.iter().find(|e| e["kind"] == "ask.answer_used" && e["row"]["id"] == ask.as_str()).unwrap_or_else(|| panic!("{name}: the yes was never used"));
        let unapplied = used["detail"]["unapplied"].as_str().unwrap_or_else(|| panic!("{name}: used as done: {used}"));
        assert!(unapplied.contains("could not be done"), "{name}: {unapplied}");
        let answer = &client.ask_row(&ask)["parts"][0]["answer"];
        assert!(!answer["used"].is_null(), "{name}: a refused yes was left to be done again: {answer}");
    }
}

/// A cloud sandbox's thread drives a machine through the hub over its real
/// link: it is told, before its first turn, the machines it may drive (only
/// those whose place reaches it); its link names only its own thread; its
/// calls go to the machine; and when its link goes, the machine lets go.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cloud_sandboxs_thread_drives_a_machine_over_its_own_link() {
    use std::os::unix::fs::PermissionsExt;
    const MAC_KEY: &str = "the-macbooks-own-key";
    const LAB_KEY: &str = "the-lab-macs-own-key";
    let scratch = Scratch::new("remote-cua-sandbox");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let here = scratch.dir.join("plugin");
    std::fs::create_dir_all(&here).unwrap();
    let program = here.join("pill-sandbox-mock");
    std::fs::write(&program, PLUGIN).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut conns = sandbox_server(&here).await;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now_ms()));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    config.models_address = Some("http://127.0.0.1:9".into());
    config.sandbox_loopback_endpoints = true;
    config.sandbox_idle_ms = 60_000;
    config.sandbox_check_ms = 3_600_000;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Mock Cloud" }));
    let provider = hub.record.read(|s| s.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == "Mock Cloud").unwrap();

    // A MacBook that takes computer use from other places, and a Lab Mac
    // sealed away for one compartment's work.
    let nodes_at = format!("ws://{}", hub.node_address());
    let mac_id = "nod_01JD0000000000000000000101";
    let lab_id = "nod_01JD0000000000000000000102";
    member.done("node.pair", json!({ "id": mac_id, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(MAC_KEY) }));
    member.done("node.pair", json!({ "id": lab_id, "name": "Lab Mac", "public_key": pill_hub::keys::digest(LAB_KEY) }));
    let mut mac = match StandIn::hello_full(&nodes_at, mac_id, MAC_KEY, None, false, FEATURES).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("{why}"),
    };
    mac.send(&NodeFrame::Cua(status(true))).await;
    let mut lab = match StandIn::hello_full(&nodes_at, lab_id, LAB_KEY, None, false, FEATURES).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("{why}"),
    };
    lab.send(&NodeFrame::Cua(status(true))).await;
    let sealed = member.created("compartment.create", json!({ "name": "Lab work", "sealed": true }));
    let lab_place = hub.record.read(move |s| s.all::<pill_proto::Place>()).await.unwrap().into_iter().find(|p| p.node.as_ref().is_some_and(|n| n.as_str() == lab_id)).unwrap().id;
    member.done("reach.set", json!({ "target": { "kind": "place", "place": lab_place }, "reach": { "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": { "kind": "none" } } }));
    wait("both machines' computer use in places", QUICK, || {
        let places = member.get("read", json!({ "name": "places.list" }));
        let ready = places["machines"].as_array().unwrap().iter().filter(|m| m["computer_use"]["status"]["available"] == true).count();
        (ready == 2).then_some(())
    });

    // A thread in a sandbox of its own.
    let thread = member.created("thread.create", json!({ "title": "Drives from a sandbox", "harness": "a-harness" }));
    member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", provider.id) }));
    let t = thread_id(&thread);
    member.done("thread.send", json!({ "thread": thread, "text": "Use the Mac" }));
    let mut conn = tokio::time::timeout(QUICK, conns.recv()).await.expect("the hub dialled the sandbox").expect("the server runs");

    // Told the machines it may drive before its first turn: the MacBook
    // alone, never the sealed Lab Mac.
    let mut seen = Vec::new();
    let mut told: Option<CuaTargets> = None;
    let turn = conn
        .until("the first turn", &mut seen, |f| match f {
            HubFrame::CuaTargets(t) => {
                told = Some(t.clone());
                None
            }
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        })
        .await;
    let told = told.expect("the machines were said before the turn");
    assert_eq!(told.targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["MacBook Pro"], "{told:?}");
    assert!(told.this.is_none(), "a sandbox is no machine");
    let (first_targets, first_turn) = (seen.iter().position(|f| f == "cua_targets").unwrap(), seen.iter().position(|f| f == "start_turn").unwrap());
    assert!(first_targets < first_turn, "{seen:?}");
    conn.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    // Its first call is read before its turn's start: passed on all the same.
    let mut waited = Vec::new();
    conn.send(&call("s0", &t, None)).await;
    let req = tokio::select! {
        req = asked(&mut mac) => req,
        early = conn.until("an early answer", &mut waited, |f| if let HubFrame::CuaRpcReply(r) = f { (r.req_id == "s0").then(|| r.clone()) } else { None }) => panic!("answered before the machine was asked: {early:?}"),
    };
    let mark = req.turn_mark.expect("the hub's turn");
    assert!(mark < 0 && req.thread == t, "{req:?}");
    mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id, json!({ "content": [] })))).await;
    let r = conn.until("its answer", &mut waited, |f| if let HubFrame::CuaRpcReply(r) = f { (r.req_id == "s0").then(|| r.clone()) } else { None }).await;
    assert!(r.ok, "{r:?}");
    let first = conn.have.iter().find(|a| a.thread == t).map_or(0, |a| a.seq) + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&t, first, started()))).await;
    let mut acked_seen = Vec::new();
    let tt = t.clone();
    conn.until("its turn's start, taken", &mut acked_seen, move |f| acked(f, &tt, first)).await;

    // Its call goes to the MacBook, the only machine it may drive, in the
    // same turn as the one before its start.
    conn.send(&call("s1", &t, None)).await;
    let req = tokio::select! {
        req = asked(&mut mac) => req,
        early = conn.until("an early answer", &mut waited, |f| if let HubFrame::CuaRpcReply(r) = f { (r.req_id == "s1").then(|| r.clone()) } else { None }) => panic!("answered before the machine was asked: {early:?}"),
    };
    assert_eq!((req.thread.clone(), req.turn_mark), (t.clone(), Some(mark)));
    mac.send(&NodeFrame::CuaRpcReply(CuaRpcReply::done(req.req_id, json!({ "content": [{ "type": "text", "text": "done" }] })))).await;
    let r = conn.until("its answer", &mut waited, |f| if let HubFrame::CuaRpcReply(r) = f { (r.req_id == "s1").then(|| r.clone()) } else { None }).await;
    assert!(r.ok, "{r:?}");
    // The Lab Mac is beyond it: not even its name is confirmed.
    conn.send(&call("s2", &t, Some("Lab Mac"))).await;
    let r = conn.until("its refusal", &mut waited, |f| if let HubFrame::CuaRpcReply(r) = f { (r.req_id == "s2").then(|| r.clone()) } else { None }).await;
    assert!(r.error.as_deref().unwrap().contains("No machine is named `Lab Mac`"), "{r:?}");

    // Its link speaks only for its own thread: a call for another is
    // dropped whole.
    let other = thread_id(&member.created("thread.create", json!({ "title": "Not the sandbox's", "harness": "a-harness" })));
    let before = hub.nodes.foreign_link_frames();
    conn.send(&call("s3", &other, None)).await;
    wait("the foreign call dropped", QUICK, || (hub.nodes.foreign_link_frames() > before).then_some(()));

    // Its link goes with a call under way: the MacBook is told to stop it
    // and to let go of the thread.
    conn.send(&call("s4", &t, None)).await;
    let req = asked(&mut mac).await;
    drop(conn);
    let (hub_id, gone) = (req.req_id.clone(), t.clone());
    mac.until("the cancel", move |f| match f {
        HubFrame::CuaRpcCancel(c) if c.req_id == hub_id => Some(()),
        _ => None,
    })
    .await;
    mac.until("the end of the sandbox thread's turn", move |f| match f {
        HubFrame::CuaRemoteTurnEnded(e) if e.thread == gone => Some(()),
        _ => None,
    })
    .await;
    drop(lab);
    hub.stop().await;
}
