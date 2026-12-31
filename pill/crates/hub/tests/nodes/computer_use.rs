//! A node's first-party computer use, with a stand-in node: what it says
//! of its driver reaches Places, the member's settings reach it in its
//! settings, the member's restart, release and stop reach it as orders,
//! and a thread's live pictures of the desktop go only to the screens that
//! have that thread open, and only from the node that runs it.
//!
//! Run with `cargo test -p pill-hub --test nodes computer_use::`.

use crate::common;

use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{ClientFrame, FeedFrame};
use pill_proto::cua::{ComputerUseSettings, ComputerUseStatus, CuaControl, CuaPipFrameEvent};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn};
use pill_proto::ThreadId;
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(20);

type Line = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

/// As little of a client as a test needs.
struct FeedClient {
    line: Line,
}

impl FeedClient {
    async fn dial(address: &str, token: &str) -> FeedClient {
        FeedClient::dial_with(address, token, &[]).await
    }

    async fn dial_with(address: &str, token: &str, features: &[&str]) -> FeedClient {
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut client = FeedClient { line };
        client.say(json!({ "t": "hello", "token": token, "features": features })).await;
        client
    }

    async fn say(&mut self, frame: Value) {
        let frame: ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        self.line.send(Message::Binary(encode(&frame, Packing::default()).to_vec())).await.expect("the frame is sent");
    }

    async fn next(&mut self) -> Option<FeedFrame> {
        loop {
            match tokio::time::timeout(QUICK, self.line.next()).await.expect("a frame in time")? {
                Ok(Message::Binary(bytes)) => return Some(decode(&bytes, 64 << 20).expect("a frame of the feed's")),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => continue,
            }
        }
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&FeedFrame) -> Option<T>) -> T {
        loop {
            let frame = self.next().await.unwrap_or_else(|| panic!("the line closed while waiting for {what}"));
            if let Some(found) = wanted(&frame) {
                return found;
            }
        }
    }

    /// Puts a thread on screen and waits for its live tail. Its pieces may
    /// also come unasked, before the hub has taken the open (a warm
    /// thread's, not `live`): only a `live` answer says it is open.
    async fn open(&mut self, thread: &ThreadId) {
        self.say(json!({ "t": "open", "thread": thread, "have": 0 })).await;
        let id = thread.clone();
        self.until("the thread's pieces", |frame| matches!(frame, FeedFrame::Pieces(p) if p.thread == id && p.live).then_some(())).await;
    }
}

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn machine<'a>(places: &'a Value, id: &str) -> &'a Value {
    places["machines"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap_or_else(|| panic!("no machine {id} in {places}"))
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
        active_app: Some("Safari".into()),
        last_action_label: None,
        cursor: None,
        target_kind: None,
    })
}

fn status(generation: u64) -> ComputerUseStatus {
    ComputerUseStatus { available: true, running: true, generation, driver_version: Some("0.9.1".into()), ..Default::default() }
}

async fn order(node: &mut StandIn) -> CuaControl {
    tokio::time::timeout(QUICK, node.until("a computer-use order", |f| match f {
        HubFrame::Cua(order) => Some(order.control.clone()),
        _ => None,
    }))
    .await
    .expect("the order in time")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nodes_computer_use_is_set_ordered_and_its_live_pictures_reach_only_the_threads_screens() {
    let scratch = Scratch::new("computer-use");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let mut mac = match StandIn::hello_full(&hub.address(), &mac_id, &mac_key, None, false, &["computer_use"]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };

    // Its settings carry its computer use: on, by default.
    let sent = tokio::time::timeout(QUICK, mac.until("its settings", |f| match f {
        HubFrame::Settings(s) => s.computer_use,
        _ => None,
    }))
    .await
    .expect("its settings in time");
    assert_eq!(sent, ComputerUseSettings::default());

    // What it says of its driver reaches Places.
    mac.send(&NodeFrame::Cua(status(1))).await;
    let places = wait("its computer use in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["computer_use"]["status"]["generation"] == 1).then_some(places)
    });
    let cua = &machine(&places, &mac_id)["computer_use"];
    assert_eq!((cua["settings"]["enabled"].as_bool(), cua["status"]["available"].as_bool()), (Some(true), Some(true)), "{cua}");

    // The member's settings reach it at once.
    client.done("node.cua_configure", json!({ "node": mac_id, "pip_fps": 4, "cursor_highlight": false }));
    let sent = tokio::time::timeout(QUICK, mac.until("the new settings", |f| match f {
        HubFrame::Settings(s) => s.computer_use.filter(|c| c.pip_fps == 4),
        _ => None,
    }))
    .await
    .expect("the new settings in time");
    assert_eq!(sent, ComputerUseSettings { pip_fps: 4, cursor_highlight: false, ..ComputerUseSettings::default() });
    let refused = client.cmd("node.cua_configure", json!({ "node": mac_id, "pip_fps": 9 })).unwrap_err();
    assert!(refused.to_string().contains("pip_fps"), "{refused}");

    // Two threads run on it.
    let a = client.created("thread.create", json!({ "title": "Drives Safari", "harness": "a-harness" }));
    let b = client.created("thread.create", json!({ "title": "Drives Notes", "harness": "a-harness" }));
    let (a_id, b_id) = (thread_id(&a), thread_id(&b));
    for (thread, id) in [(&a, &a_id), (&b, &b_id)] {
        client.done("thread.send", json!({ "thread": thread, "text": "Use the desktop" }));
        let turn = tokio::time::timeout(QUICK, mac.until("a turn", turn_of)).await.expect("a turn in time");
        assert_eq!(&turn.thread, id);
        mac.applied(&turn.id).await;
        mac.send(&NodeFrame::Entry(mark_piece(id, 1, started()))).await;
        let id = id.clone();
        mac.until("its first piece, acknowledged", |frame| acked(frame, &id, 1)).await;
    }

    // The member's restart, release and stop reach it as orders.
    let restarted = client.done("node.cua_restart", json!({ "node": mac_id }));
    assert_eq!(restarted["output"]["kind"], "cua_asked", "{restarted}");
    assert_eq!(restarted["output"]["queued_offline"], false, "it is here: nothing waits");
    assert_eq!(order(&mut mac).await, CuaControl::Restart);
    client.done("node.cua_release_lease", json!({ "node": mac_id }));
    assert_eq!(order(&mut mac).await, CuaControl::ReleaseLease);
    client.done("thread.cua_stop", json!({ "thread": a }));
    assert_eq!(order(&mut mac).await, CuaControl::StopThread { thread: a_id.clone() });

    // A fresh look is asked of it, and a permission it reported with a
    // button is opened or asked for, on its machine.
    client.done("node.cua_refresh", json!({ "node": mac_id }));
    assert_eq!(order(&mut mac).await, CuaControl::Refresh);
    let mut asking = status(2);
    asking.permissions = pill_proto::cua::CuaPermissions {
        items: vec![
            pill_proto::cua::CuaPermission { required: true, can_open_settings: true, can_request: true, ..pill_proto::cua::CuaPermission::new("screen_recording", pill_proto::cua::CuaPermissionState::Denied) },
            pill_proto::cua::CuaPermission { asked: Some(false), can_request: true, ..pill_proto::cua::CuaPermission::new("automation", pill_proto::cua::CuaPermissionState::Denied) },
        ],
        source: Some("native".into()),
        checked_at: Some(3),
        extra: serde_json::Value::Null,
    };
    mac.send(&NodeFrame::Cua(asking)).await;
    wait("its permissions in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["computer_use"]["status"]["generation"] == 2).then_some(())
    });
    client.done("node.cua_permission_open", json!({ "node": mac_id, "permission": "screen_recording" }));
    assert_eq!(order(&mut mac).await, CuaControl::OpenPermissionSettings { permission: "screen_recording".into() });
    client.done("node.cua_permission_request", json!({ "node": mac_id, "permission": "automation" }));
    assert_eq!(order(&mut mac).await, CuaControl::RequestPermission { permission: "automation".into() });
    let refused = client.cmd("node.cua_permission_open", json!({ "node": mac_id, "permission": "automation" })).unwrap_err();
    assert!(refused.to_string().contains("no settings pane"), "{refused}");

    // A node that does not speak computer use is never sent an order: the
    // member is told why.
    let (old_id, old_key) = hub.pair("Old laptop");
    let (old, _) = StandIn::welcomed(&hub.address(), &old_id, &old_key).await;
    let places = wait("the old one in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        machine(&places, &old_id)["computer_use"]["status"]["available"].as_bool().is_some().then_some(places)
    });
    assert_eq!(machine(&places, &old_id)["computer_use"]["status"]["available"], false);
    let refused = client.cmd("node.cua_restart", json!({ "node": old_id })).unwrap_err();
    assert!(refused.to_string().contains("without computer use"), "{refused}");

    // Two screens: one has thread A open, the other thread B.
    // Paired before the phone is: the command line lets no machine in after.
    let (other_id, other_key) = hub.pair("Mac mini");
    let paired = hub.cli(&["device", "A phone"]);
    let token = paired["token"].as_str().unwrap().to_owned();
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let mut on_a = FeedClient::dial(&address, &token).await;
    let mut on_b = FeedClient::dial(&address, &token).await;
    on_a.open(&a_id).await;
    on_b.open(&b_id).await;

    // A live picture from a node that does not run the thread is dropped.
    let mut other = match StandIn::hello_full(&hub.address(), &other_id, &other_key, None, false, &["computer_use"]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    other.send(&pip(&a_id, 99)).await;
    // Taken in order on its line: once what it says next is in Places, the
    // picture before it was looked at.
    other.send(&NodeFrame::Cua(status(7))).await;
    wait("the other's word in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &other_id)["computer_use"]["status"]["generation"] == 7).then_some(())
    });

    // Thread A's picture reaches the screen with A open; B's the one with B.
    mac.send(&pip(&a_id, 1)).await;
    mac.send(&pip(&b_id, 1)).await;
    let mut seen_on_a = Vec::new();
    let got = on_a
        .until("A's live picture", |frame| match frame {
            FeedFrame::CuaPip(p) => {
                seen_on_a.push((p.thread_id.clone(), p.seq));
                (p.thread_id == a_id).then(|| p.clone())
            }
            _ => None,
        })
        .await;
    assert_eq!((got.seq, got.width, got.active_app.as_deref()), (1, 960, Some("Safari")));
    assert_eq!(seen_on_a, [(a_id.clone(), 1)], "nothing of B's, nor the other node's");
    let mut seen_on_b = Vec::new();
    on_b.until("B's live picture", |frame| match frame {
        FeedFrame::CuaPip(p) => {
            seen_on_b.push((p.thread_id.clone(), p.seq));
            (p.thread_id == b_id).then_some(())
        }
        _ => None,
    })
    .await;
    assert_eq!(seen_on_b, [(b_id.clone(), 1)], "never thread A's");

    // On a slow link, a screen from before it could ask for a held picture is
    // sent each; one that asks for them to be held back is told what they
    // show, and has the newest at once when it asks for the thread's.
    let slow = |defer: bool, shown: &[&ThreadId]| json!({ "t": "pace", "low_bandwidth": true, "defer_live_screens": defer, "live_screen_threads": shown });
    let features = ["slow_link_tuning", "cua_frame_deferral"];
    let mut older = FeedClient::dial_with(&address, &token, &features[..1]).await;
    let mut deferring = FeedClient::dial_with(&address, &token, &features).await;
    older.say(json!({ "t": "pace", "low_bandwidth": true })).await;
    deferring.say(slow(true, &[])).await;
    older.open(&a_id).await;
    deferring.open(&a_id).await;
    let driven = |generation: u64, by: Option<&ThreadId>| {
        let mut driven = status(generation);
        driven.lease.holder = by.cloned();
        NodeFrame::Cua(driven)
    };
    mac.send(&driven(3, Some(&a_id))).await;
    mac.send(&pip(&a_id, 2)).await;
    let live = |frame: &FeedFrame| match frame {
        FeedFrame::CuaPip(p) => Some(("picture", p.seq, p.active_app.clone())),
        FeedFrame::LiveScreenHeld(h) if h.ended => Some(("ended", h.seq, h.active_app.clone())),
        FeedFrame::LiveScreenHeld(h) => Some(("words", h.seq, h.active_app.clone())),
        _ => None,
    };
    let app = Some("Safari".to_string());
    assert_eq!(older.until("an older screen's picture", live).await, ("picture", 2, app.clone()));
    assert_eq!(deferring.until("what a held picture shows", live).await, ("words", 2, app.clone()));
    deferring.say(slow(true, &[&a_id])).await;
    assert_eq!(deferring.until("the picture asked for", live).await, ("picture", 2, app.clone()));
    mac.send(&pip(&a_id, 3)).await;
    assert_eq!(deferring.until("the next", live).await, ("picture", 3, app.clone()));
    // An older screen is sent every one, whoever drives.
    assert_eq!(older.until("an older screen's next", live).await, ("picture", 3, app.clone()));

    // Held back again as the thread lets the desktop go: the picture goes,
    // the screen is told so, and asking for it gets nothing of it. Nor is one
    // taken before that and here after it kept.
    deferring.say(slow(true, &[])).await;
    deferring.say(json!({ "t": "ping", "n": 1 })).await;
    deferring.until("its word read", |frame| matches!(frame, FeedFrame::Pong(p) if p.n == 1).then_some(())).await;
    mac.send(&pip(&a_id, 4)).await;
    assert_eq!(deferring.until("held back again", live).await, ("words", 4, app.clone()));
    assert_eq!(older.until("an older screen's, held back elsewhere", live).await, ("picture", 4, app.clone()));
    mac.send(&driven(4, Some(&b_id))).await;
    assert_eq!(deferring.until("the desktop let go", live).await, ("ended", 0, None));
    mac.send(&pip(&a_id, 5)).await;
    // Its words are taken back when they were not sent yet, so they may not
    // come; that it is no more always does.
    let mut late = deferring.until("one that came late", live).await;
    if late == ("words", 5, app.clone()) {
        late = deferring.until("and is let go too", live).await;
    }
    assert_eq!(late, ("ended", 0, None));
    assert_eq!(older.until("an older screen's, taken before the desktop was let go", live).await, ("picture", 5, app.clone()));
    deferring.say(slow(true, &[&a_id])).await;
    deferring.say(json!({ "t": "ping", "n": 2 })).await;
    let shown = deferring.until("nothing of it", |frame| if matches!(frame, FeedFrame::Pong(p) if p.n == 2) { Some(None) } else { live(frame).map(Some) }).await;
    assert_eq!(shown, None);

    // Nothing of it is kept: the thread's list has no picture in it.
    let list = client.list(&a);
    assert!(list.iter().all(|piece| !serde_json::to_string(piece).unwrap().contains("iVBORw0KGgo")), "{list:?}");

    // Away, a stop waits for it and the answer says so; it gets it when it
    // is back.
    mac.close().await;
    let queued = wait("the stop kept for it", QUICK, || {
        let answer = client.done("node.cua_release_lease", json!({ "node": mac_id }));
        (answer["output"]["queued_offline"] == true).then_some(answer)
    });
    assert_eq!(queued["output"]["kind"], "cua_asked", "{queued}");
    // A restart and a stop wait for it too, and say so.
    for (name, args) in [("node.cua_restart", json!({ "node": mac_id })), ("thread.cua_stop", json!({ "thread": a }))] {
        let answer = client.done(name, args);
        assert_eq!((answer["output"]["kind"].as_str(), answer["output"]["queued_offline"].as_bool()), (Some("cua_asked"), Some(true)), "{name}: {answer}");
    }
    // A fresh look, a settings pane and the system's question are never
    // kept for a node that is away: refused, so nothing is written or said
    // to wait.
    for (name, args) in [
        ("node.cua_refresh", json!({ "node": mac_id })),
        ("node.cua_permission_open", json!({ "node": mac_id, "permission": "screen_recording" })),
        ("node.cua_permission_request", json!({ "node": mac_id, "permission": "automation" })),
    ] {
        let refused = client.cmd(name, args).unwrap_err();
        assert!(refused.to_string().contains("MacBook Pro is away: nothing was sent"), "{name}: {refused}");
    }
    let mut back = match StandIn::hello_full(&hub.address(), &mac_id, &mac_key, None, false, &["computer_use"]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed again: {why}"),
    };
    // Given to it when it is back, in the order asked, and nothing else.
    assert_eq!(order(&mut back).await, CuaControl::ReleaseLease, "given to it when it is back");
    assert_eq!(order(&mut back).await, CuaControl::Restart);
    assert_eq!(order(&mut back).await, CuaControl::StopThread { thread: a_id.clone() });
    back.send(&NodeFrame::Cua(status(9))).await;
    wait("its word in places again", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["computer_use"]["status"]["generation"] == 9).then_some(())
    });
    // Back, it is asked again at once.
    let refreshed = client.done("node.cua_refresh", json!({ "node": mac_id }));
    assert_eq!(refreshed["output"]["queued_offline"], false, "{refreshed}");
    assert_eq!(order(&mut back).await, CuaControl::Refresh, "no order of the away time came before it");

    old.close().await;
    other.close().await;
    back.close().await;
}
