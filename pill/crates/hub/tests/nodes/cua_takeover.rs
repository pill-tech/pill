//! A person driving the desktop a thread holds, through the hub, with
//! stand-in machines: the owner's Take over and Hand back reach the machine
//! the thread drives, its own or another; their input goes from the screen
//! that took it over and no other, in order; a screen that is gone hands the
//! desktop back; and no agent and no other member does any of it.
//!
//! Run with `cargo test -p pill-hub --test nodes cua_takeover::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::nodes::cua_takeover::{NOT_DRIVING, NOT_IN_CONTROL, OWNER_ONLY};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::client::{ClientFrame, FeedFrame, Wanted};
use pill_proto::cua::{ComputerUseStatus, CuaControl, CuaController, CuaHumanInput, CuaInputOrder, CuaLeaseSummary, CUA_TAKEOVER_FEATURE};
use pill_proto::remote_cua::{CuaRpcOp, CuaRpcReq, REMOTE_CUA_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{Actor, IdGen, Member, MemberId, MemberRole, Rejected, Revision, ThreadId};
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(20);
const TAKES_IT: &[&str] = &["computer_use", REMOTE_CUA_FEATURE, CUA_TAKEOVER_FEATURE];
const OLDER: &[&str] = &["computer_use", REMOTE_CUA_FEATURE];

/// One of the owner's screens, on its line.
struct AScreen {
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
    asked: u64,
}

impl AScreen {
    async fn dial(address: &str, token: &str) -> AScreen {
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut screen = AScreen { line, asked: 0 };
        screen.say(json!({ "t": "hello", "token": token })).await;
        screen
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

    async fn hands(&mut self, args: Value) -> Result<(), String> {
        self.asked += 1;
        let id = format!("hands-{:p}-{}", &self.line, self.asked);
        self.say(json!({ "t": "cmd", "id": id, "name": "thread.cua_takeover", "args": args })).await;
        self.until("the answer to a take over", move |frame| match frame {
            FeedFrame::Done(done) if done.id == id => Some(Ok(())),
            FeedFrame::Refused(refused) if refused.id == id => Some(Err(refused.reason.clone())),
            _ => None,
        })
        .await
    }

    async fn does(&mut self, thread: &ThreadId, seq: u64, event: Value) -> Result<(), String> {
        self.asked += 1;
        let req = self.asked;
        self.say(json!({ "t": "get", "req": req, "what": "cua_input", "thread": thread, "seq": seq, "event": event })).await;
        self.until("the answer to an input", move |frame| match frame {
            FeedFrame::TerminalAck(ack) if ack.req == req => Some(Ok(())),
            FeedFrame::Failed(failed) if failed.req == req => Some(Err(failed.reason.clone())),
            _ => None,
        })
        .await
    }
}

async fn machine(hub: &HubProcess, id: &str, key: &str, features: &[&str]) -> StandIn {
    match StandIn::hello_full(&hub.address(), id, key, None, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("{id} not welcomed: {why}"),
    }
}

/// The machine says `thread` holds its desktop, and who drives it.
async fn says(node: &mut StandIn, thread: &ThreadId, controller: CuaController) {
    let lease = CuaLeaseSummary { holder: Some(thread.clone()), since: Some(1), controller, human_since: (controller == CuaController::Human).then_some(2), ..Default::default() };
    node.send(&NodeFrame::Cua(ComputerUseStatus { available: true, running: true, generation: 1, takeover_supported: true, lease, ..Default::default() })).await;
}

async fn told(node: &mut StandIn, thread: &ThreadId) -> CuaController {
    let of = thread.clone();
    node.until("who drives", move |frame| match frame {
        HubFrame::Cua(order) => match &order.control {
            CuaControl::Takeover { thread, controller } if *thread == of => Some(*controller),
            _ => None,
        },
        _ => None,
    })
    .await
}

async fn given(node: &mut StandIn) -> CuaInputOrder {
    node.until("a person's input", |frame| match frame {
        HubFrame::CuaInput(order) => Some(order.clone()),
        _ => None,
    })
    .await
}

/// A thread of `node`'s with a turn running.
async fn running(client: &mut Client, node: &mut StandIn, node_id: &str) -> ThreadId {
    let id = thread_id(&client.created("thread.create", json!({ "title": "Drives a desktop", "harness": "a-harness", "target": format!("node:{node_id}") })));
    client.done("thread.send", json!({ "thread": id, "text": "Use the desktop" }));
    let wanted = id.clone();
    let turn = node
        .until("a turn", move |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == wanted => Some(turn.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    let of = id.clone();
    node.until("its first piece, acknowledged", move |frame| acked(frame, &of, 1)).await;
    id
}

/// Input is refused until the machine has said that a person drives.
async fn in_hand(screen: &mut AScreen, thread: &ThreadId, seq: u64) {
    let until = tokio::time::Instant::now() + QUICK;
    while let Err(why) = screen.does(thread, seq, json!({ "kind": "press_key", "key": "tab" })).await {
        assert_eq!(why, NOT_IN_CONTROL);
        assert!(tokio::time::Instant::now() < until, "the hub hears who drives");
        // Sent again under its number: a refusal takes none.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_drives_the_desktop_a_thread_holds_from_the_screen_that_took_it() {
    let scratch = Scratch::new("cua-takeover");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let ((studio_id, studio_key), (mac_id, mac_key), (old_id, old_key)) = (hub.pair("Studio"), hub.pair("MacBook Pro"), hub.pair("Old Mac"));
    let mut studio = machine(&hub, &studio_id, &studio_key, TAKES_IT).await;
    let mut mac = machine(&hub, &mac_id, &mac_key, TAKES_IT).await;
    let mut old = machine(&hub, &old_id, &old_key, OLDER).await;
    let here = running(&mut client, &mut studio, &studio_id).await;
    let older = running(&mut client, &mut old, &old_id).await;

    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let (mut phone, mut desk) = (AScreen::dial(&address, &token).await, AScreen::dial(&address, &token).await);

    // Nothing is held yet; handing that back is no fault.
    assert!(phone.hands(json!({ "thread": here, "mode": "human" })).await.unwrap_err().contains("isn't using a computer"));
    phone.hands(json!({ "thread": here, "mode": "agent" })).await.unwrap();
    // What another machine says of the thread counts for nothing.
    says(&mut mac, &here, CuaController::Agent).await;
    says(&mut studio, &here, CuaController::Agent).await;
    says(&mut old, &older, CuaController::Agent).await;
    let until = tokio::time::Instant::now() + QUICK;
    while phone.hands(json!({ "thread": here, "mode": "human" })).await.is_err() {
        assert!(tokio::time::Instant::now() < until);
    }
    assert_eq!(told(&mut studio, &here).await, CuaController::Human);
    assert!(phone.hands(json!({ "thread": here, "mode": "human", "node": mac_id })).await.is_err(), "it never drove that one");
    assert!(phone.hands(json!({ "thread": older, "mode": "human" })).await.unwrap_err().contains("update it"), "a machine from before");
    says(&mut studio, &here, CuaController::Human).await;
    in_hand(&mut phone, &here, 1).await;
    assert_eq!(given(&mut studio).await.event, CuaHumanInput::PressKey { key: "tab".into(), modifiers: vec![] });

    // In order, each once, and only what a machine is given.
    phone.does(&here, 101, json!({ "kind": "click", "x": 0.5, "y": 0.25 })).await.unwrap();
    phone.does(&here, 102, json!({ "kind": "type_text", "text": "hunter2" })).await.unwrap();
    assert!(phone.does(&here, 102, json!({ "kind": "type_text", "text": "hunter2" })).await.is_err(), "sent again");
    for bad in [json!({ "kind": "click", "x": 1.5, "y": 0.0 }), json!({ "kind": "type_text", "text": "x".repeat(4097) }), json!({ "kind": "press_key", "key": "a b" })] {
        let why = phone.does(&here, 103, bad.clone()).await.unwrap_err();
        assert!(!why.contains("xxx"), "{why}");
    }
    phone.does(&here, 104, json!({ "kind": "focus_target" })).await.unwrap();
    let got = [given(&mut studio).await, given(&mut studio).await, given(&mut studio).await];
    assert_eq!(got.each_ref().map(|order| (order.thread.clone(), order.seq)), [(here.clone(), 101), (here.clone(), 102), (here.clone(), 104)]);
    assert_eq!(got[1].event, CuaHumanInput::TypeText { text: "hunter2".into() });

    // Another of the owner's screens drives nothing until it takes it too.
    assert_eq!(desk.does(&here, 1, json!({ "kind": "focus_target" })).await.unwrap_err(), NOT_DRIVING);
    desk.hands(json!({ "thread": here, "mode": "human", "node": studio_id })).await.unwrap();
    assert_eq!(told(&mut studio, &here).await, CuaController::Human);
    desk.does(&here, 1, json!({ "kind": "focus_target" })).await.unwrap();
    given(&mut studio).await;

    // Either hands it back for both.
    desk.hands(json!({ "thread": here, "mode": "agent" })).await.unwrap();
    assert_eq!(told(&mut studio, &here).await, CuaController::Agent);
    assert_eq!(phone.does(&here, 105, json!({ "kind": "focus_target" })).await.unwrap_err(), NOT_DRIVING);
    says(&mut studio, &here, CuaController::Agent).await;

    // A thread here that drives the MacBook from here: that one's is taken.
    studio
        .send(&NodeFrame::CuaRpcReq(CuaRpcReq { req_id: "r1".into(), thread: here.clone(), target: Some("MacBook Pro".into()), turn_mark: None, op: CuaRpcOp::Call { name: "computer".into(), arguments: json!({}) } }))
        .await;
    mac.until("the call", |frame| matches!(frame, HubFrame::CuaRpcReq(_)).then_some(())).await;
    phone.hands(json!({ "thread": here, "mode": "human" })).await.unwrap();
    assert_eq!(told(&mut mac, &here).await, CuaController::Human);
    says(&mut mac, &here, CuaController::Human).await;
    in_hand(&mut phone, &here, 200).await;
    given(&mut mac).await;

    // The screen is gone: the desktop goes back to the agent, not at once.
    let gone = tokio::time::Instant::now();
    drop(phone);
    assert_eq!(told(&mut mac, &here).await, CuaController::Agent);
    assert!(gone.elapsed() >= Duration::from_secs(14), "it had a while to come back: {:?}", gone.elapsed());
}

/// An owner who is one no more while they drive is out at once, never after the
/// while a lost line has; so it is on a machine that takes a takeover and
/// speaks no remote computer use.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_whose_access_goes_while_they_drive_is_out_at_once() {
    let scratch = Scratch::new("cua-takeover-barred");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("Studio");
    let mut studio = machine(&hub, &id, &key, &["computer_use", CUA_TAKEOVER_FEATURE]).await;
    let here = running(&mut client, &mut studio, &id).await;
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let mut phone = AScreen::dial(&address, &token).await;
    says(&mut studio, &here, CuaController::Agent).await;
    let until = tokio::time::Instant::now() + QUICK;
    while phone.hands(json!({ "thread": here, "mode": "human" })).await.is_err() {
        assert!(tokio::time::Instant::now() < until);
    }
    assert_eq!(told(&mut studio, &here).await, CuaController::Human);
    says(&mut studio, &here, CuaController::Human).await;
    in_hand(&mut phone, &here, 1).await;
    given(&mut studio).await;

    // No command makes one a member only yet: written in.
    {
        let db = rusqlite::Connection::open(Config::at(&scratch.dir.join("hub")).record_path()).unwrap();
        db.busy_timeout(QUICK).unwrap();
        let changed = db.execute("UPDATE r_member SET body = json_set(body, '$.role', 'member') WHERE id = ?1", [&hub.owner]).unwrap();
        assert_eq!(changed, 1);
    }
    let barred = tokio::time::Instant::now();
    assert_eq!(told(&mut studio, &here).await, CuaController::Agent);
    assert!(barred.elapsed() < Duration::from_secs(8), "with no while to come back: {:?}", barred.elapsed());
    assert_eq!(phone.does(&here, 2, json!({ "kind": "focus_target" })).await.unwrap_err(), NOT_DRIVING);
}

/// Whoever is not the owner is refused before any machine is asked: an agent
/// (which would let itself back in), another member, one whose access was
/// taken away. So is the owner with no screen to hold it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_agent_and_no_other_member_takes_a_desktop_or_hands_it_back() {
    let scratch = Scratch::new("cua-takeover-gate");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let config = Config::at(&data);
    let owner: MemberId = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let mut ids = IdGen::new();
    let (bea, cy): (MemberId, MemberId) = (ids.id(2), ids.id(3));
    {
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        for (id, role, revoked) in [(&bea, MemberRole::Member, false), (&cy, MemberRole::Owner, true)] {
            let row = Member { id: id.clone(), name: "Another".into(), role, revoked, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
            db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, ?3)", rusqlite::params![row.id.as_str(), serde_json::to_string(&row).unwrap(), revoked as i64]).unwrap();
        }
    }
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let needs = hub.needs();
    let me = Actor::Member { member: owner.clone() };
    hub.way.send(me.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), Vec::new()).await.unwrap();
    let made = hub.way.send(me.clone(), None, "thread.create", json!({ "title": "Drives a desktop", "harness": "a-harness" }), Vec::new()).await.unwrap();
    let made = serde_json::to_value(made.output).unwrap();
    let thread: ThreadId = made["row"]["id"].as_str().unwrap().parse().unwrap();
    let args = |mode: &str| json!({ "thread": thread, "mode": mode });

    for mode in ["human", "agent"] {
        let by_agent = hub.way.send(Actor::Thread { thread: thread.clone() }, None, "thread.cua_takeover", args(mode), Vec::new()).await;
        assert!(matches!(&by_agent, Err(Rejected::MembersOnly { .. })), "{mode}: {by_agent:?}");
        for who in [&bea, &cy] {
            let refused = needs.commands.send_unrecorded_on(1, who.clone(), format!("{who}-{mode}"), "thread.cua_takeover".into(), args(mode), Vec::new()).await.expect("the hub's own");
            assert!(refused.as_ref().is_err_and(|why| why.to_string().contains(OWNER_ONLY)), "{mode}: {refused:?}");
        }
    }
    let nowhere = hub.way.send(me.clone(), None, "thread.cua_takeover", args("human"), Vec::new()).await.unwrap_err();
    assert!(nowhere.to_string().contains("from the app"), "{nowhere}");
    let gone = hub.way.send(me, None, "thread.cua_takeover", json!({ "thread": "thr_01JD0000000000000000000009", "mode": "human" }), Vec::new()).await;
    assert!(matches!(gone, Err(Rejected::NotFound { .. })), "{gone:?}");

    // Input is a line's that took the desktop over, whoever's line it is.
    let wanted = Wanted::CuaInput { thread: thread.clone(), node: None, seq: 1, event: CuaHumanInput::TypeText { text: "x".into() } };
    for who in [&bea, &cy, &owner] {
        assert_eq!(needs.rows.ask_now(1, who, 1, &wanted).expect("taken at once").unwrap_err(), NOT_DRIVING);
        assert_eq!(needs.rows.ask_on(1, who.clone(), 1, wanted.clone()).await.unwrap_err(), NOT_DRIVING);
    }
}
