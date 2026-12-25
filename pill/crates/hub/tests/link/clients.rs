//! What the hub gives the feed to clients.
//!
//! The feed is a crate of its own and is tested there. Here: the four
//! things it is given, answered from a real hub's record and transcripts,
//! and the feed started by the hub with a client on its line.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::client::{ByeWhy, ClientFrame, FeedFrame};
use pill_proto::transcript::{ActionState, EntryBody};
use pill_proto::wire::{ActionDetail, EntryFrame, HubFrame, NodeFrame, StartTurn, TurnOutcome};
use pill_proto::{Actor, AnyRow, Change, Command, Envelope, IdGen, NodeId, ProjectId, Rejected, Revision, SyncCollection};
use pill_sync::codec::{decode, encode, Packing};
use pill_sync::needs::Since;
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(10);

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn has(rows: &[AnyRow], kind: &str, id: &str) -> bool {
    rows.iter().any(|row| {
        let row = row.row_ref();
        row.kind.as_str() == kind && row.id == id
    })
}

async fn heard(pieces: &mut mpsc::Receiver<Arc<EntryFrame>>) -> Arc<EntryFrame> {
    tokio::time::timeout(QUICK, pieces.recv()).await.expect("a piece in time").expect("the listener was let go")
}

fn numbers(pieces: &[EntryFrame]) -> Vec<u64> {
    pieces.iter().map(|piece| piece.seq).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_feed_is_given_comes_from_the_record_and_the_transcripts() {
    demo_seats();
    let scratch = Scratch::new("needs");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    // Two writes are never closer than this, so a piece can be seen to
    // reach a listener before it is written.
    config.group_ms = 600;
    // A listener holds this many pieces it has not taken, and no more.
    config.clients_room = 4;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let needs = hub.needs();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "A project" }));
    let thread = client.created("thread.create", json!({ "title": "Watched", "harness": "a-harness", "project": project }));
    let id = thread_id(&thread);

    // --- rows: each call one read of one state of the record ---------------
    let whole = needs.rows.whole(SyncCollection::ALL.to_vec()).await.unwrap();
    assert_eq!(whole.rev, hub.record.revision(), "every row is as of the revision given with them");
    assert!(has(&whole.rows, "thread", &thread) && has(&whole.rows, "project", &project) && has(&whole.rows, "member", owner.as_str()));
    let threads = needs.rows.whole(vec![SyncCollection::Threads]).await.unwrap();
    assert!(has(&threads.rows, "thread", &thread) && !has(&threads.rows, "project", &project), "only the collections named");

    // The revision is followed, and what changed after one is told.
    let mut follow = needs.rows.follow();
    assert_eq!(*follow.borrow_and_update(), whole.rev);
    let filed = client.done("item.file", json!({ "project": project, "title": "One thing still owed" }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    tokio::time::timeout(QUICK, follow.changed()).await.expect("the revision moved").unwrap();
    assert!(*follow.borrow() > whole.rev);
    let after_filing = match needs.rows.since(SyncCollection::ALL.to_vec(), whole.rev).await.unwrap() {
        Since::Changes { rev, changes } => {
            assert_eq!(rev, hub.record.revision());
            assert!(changes.iter().any(|change| matches!(change, Change::Put { row } if row.row_ref().id == item)), "{changes:?}");
            assert!(!changes.iter().any(|change| change.row_ref().id == thread), "a row that did not change is not sent again");
            rev
        }
        Since::TooFar => panic!("the record keeps its marks"),
    };
    // A row that leaves what a client holds is told as gone; a project's
    // closed items are read when asked for.
    client.done("item.drop", json!({ "item": item, "note": "It was not owed after all." }));
    match needs.rows.since(vec![SyncCollection::Open], after_filing).await.unwrap() {
        Since::Changes { changes, .. } => {
            assert!(changes.iter().any(|change| matches!(change, Change::Gone { row, .. } if row.id == item)), "{changes:?}");
        }
        Since::TooFar => panic!("the record keeps its marks"),
    }
    let closed = needs.rows.closed_items(ProjectId::parse(&project).unwrap(), Revision::ZERO).await.unwrap();
    assert!(has(&closed.rows, "item", &item) && closed.rev == hub.record.revision(), "{closed:?}");
    assert!(needs.rows.closed_items(ProjectId::parse(&project).unwrap(), closed.rev).await.unwrap().rows.is_empty(), "nothing changed after that");

    // --- devices: a token is its device's member's, while both have access ---
    assert!(needs.devices.who("no device was paired with this".into()).await.unwrap().is_none());
    let token = "a-token-made-for-this-device";
    let device = client.created("device.pair", json!({ "name": "A phone", "public_key": pill_hub::keys::digest(token) }));
    let who = needs.devices.who(token.into()).await.unwrap().expect("a paired device's token");
    assert_eq!((&who.member, who.device.as_deref()), (&owner, Some(device.as_str())));
    let twice = client.cmd("device.pair", json!({ "name": "Another", "public_key": pill_hub::keys::digest(token) }));
    assert!(twice.is_err(), "one token is one device's");
    client.done("device.revoke", json!({ "device": device }));
    assert!(needs.devices.who(token.into()).await.unwrap().is_none(), "a device without its access is nobody's");

    // --- commands: through the one way in, so a message reaches a node -------
    let send: Command = serde_json::from_value(json!({ "name": "thread.send", "args": { "thread": thread, "text": "From a client" } })).unwrap();
    let member = Actor::Member { member: owner.clone() };
    let applied = needs.commands.apply(Envelope::new("from-a-client-1", member.clone(), send.clone())).await.expect("a member's command");
    // Committed before it returns. The runner may already have answered the
    // queued message with a command of its own, so the record can be past it.
    assert!(!applied.replayed && applied.revision <= hub.record.revision());
    // The same id again is the first answer, and nothing is done twice.
    let again = needs.commands.apply(Envelope::new("from-a-client-1", member.clone(), send.clone())).await.unwrap();
    assert!(again.replayed && again.revision == applied.revision);
    // What only the hub may say is not said through here.
    let as_hub = needs.commands.apply(Envelope::new("from-a-client-2", Actor::Hub, send)).await.unwrap_err();
    assert!(matches!(as_hub, Rejected::HubOnly { .. }), "{as_hub:?}");
    let hubs: Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": thread } })).unwrap();
    let hub_only = needs.commands.apply(Envelope::new("from-a-client-3", member, hubs)).await.unwrap_err();
    assert!(matches!(hub_only, Rejected::HubOnly { .. }), "{hub_only:?}");
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    let turn = node.until("the turn", turn_of).await;
    assert_eq!(turn.message.text, "From a client", "the message went to the thread's node");
    node.applied(&turn.id).await;

    // --- pieces: as they arrive, before the write, and by range --------------
    let mut listening = needs.pieces.live(&id);
    assert_eq!(listening.last, 0, "nothing of the thread has been taken yet");
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    assert_eq!(heard(&mut listening.pieces).await.seq, 1);
    node.until("the first piece, acknowledged", |frame| acked(frame, &id, 1)).await;
    // The first piece is written. The next cannot be for a while, and its
    // listener has it at once.
    let sent = Instant::now();
    node.send(&NodeFrame::Entry(text_piece(&id, 2, 1, false, "Heard at once.\n"))).await;
    let second = heard(&mut listening.pieces).await;
    let reached = sent.elapsed();
    assert_eq!((second.seq, &second.entry), (2, &Some(EntryBody::Text { text: "Heard at once.\n".into() })));
    assert_eq!(hub.transcripts.view(&id).unwrap().last_seq, 1, "the piece is not written yet");
    // A read holds it all the same: it waits for the write.
    assert_eq!(numbers(&needs.pieces.after(id.clone(), 0, 100).await.unwrap()), [1, 2]);
    let written = sent.elapsed();
    assert!(reached < written, "{reached:?} {written:?}");
    eprintln!("a piece reached its listener {reached:?} after its node sent it; a read that waited for the write had it after {written:?}");

    // What an action was given and returned is kept beside its piece, and
    // goes neither to a listener nor into a read: it is asked for.
    let action = EntryFrame {
        entry: Some(EntryBody::Action { label: "Ran a command".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
        detail: Some(ActionDetail {
            tool: "exec".into(),
            input: Some(json!({ "command": "ls" })),
            output: Some("a\nb\n".into()),
            exit_code: Some(0),
            ..ActionDetail::default()
        }),
        ..text_piece(&id, 3, 2, false, "")
    };
    node.send(&NodeFrame::Entry(action)).await;
    let third = heard(&mut listening.pieces).await;
    assert!(third.detail.is_none() && matches!(third.entry, Some(EntryBody::Action { .. })), "{third:?}");
    let kept = needs.pieces.detail(id.clone(), 3).await.unwrap().expect("what the action was given and returned");
    assert_eq!((kept.tool.as_str(), kept.output.as_deref(), kept.exit_code), ("exec", Some("a\nb\n"), Some(0)));
    assert!(needs.pieces.detail(id.clone(), 2).await.unwrap().is_none(), "a piece of text has none");
    assert!(needs.pieces.detail(id.clone(), 99).await.unwrap().is_none() && needs.pieces.detail(id.clone(), 0).await.unwrap().is_none());
    let read = needs.pieces.after(id.clone(), 2, 10).await.unwrap();
    assert!(numbers(&read) == [3] && read[0].detail.is_none());
    // By range: above a number, lowest first; below one, the nearest.
    assert_eq!(numbers(&needs.pieces.after(id.clone(), 1, 1).await.unwrap()), [2]);
    assert_eq!(numbers(&needs.pieces.before(id.clone(), u64::MAX, 2).await.unwrap()), [2, 3]);
    assert_eq!(numbers(&needs.pieces.before(id.clone(), 3, 10).await.unwrap()), [1, 2]);
    assert!(needs.pieces.before(id.clone(), 1, 10).await.unwrap().is_empty());
    let nobody = thread_id(&client.created("thread.create", json!({ "title": "Says nothing", "harness": "a-harness" })));
    assert!(needs.pieces.after(nobody.clone(), 0, 10).await.unwrap().is_empty());
    assert_eq!(needs.pieces.live(&nobody).last, 0);

    // A listener that takes nothing is let go once it has no room. The
    // node is not held up for it: every piece is written and acknowledged.
    for seq in 4..=9 {
        node.send(&NodeFrame::Entry(text_piece(&id, seq, 3, seq != 9, "word "))).await;
    }
    node.until("the last of them, acknowledged", |frame| acked(frame, &id, 9)).await;
    let mut got = Vec::new();
    while let Some(piece) = tokio::time::timeout(QUICK, listening.pieces.recv()).await.expect("the listener's end in time") {
        got.push(piece.seq);
    }
    assert_eq!(got, [4, 5, 6, 7], "what there was room for, and then its end");
    let tally = hub.transcripts.tally();
    assert_eq!((tally.let_go, tally.listeners), (1, 0), "the one that was full is let go, and nobody listens now: {tally:?}");
    // It listens again, is told the last piece the hub has, and reads what
    // passed in between.
    let again = needs.pieces.live(&id);
    assert_eq!(again.last, 9);
    assert_eq!(numbers(&needs.pieces.after(id.clone(), 7, 100).await.unwrap()), [8, 9]);
    // Two listen. One goes away; the other hears the next piece.
    let mut other = needs.pieces.live(&id);
    drop(again);
    node.send(&NodeFrame::Entry(mark_piece(&id, 10, ended(TurnOutcome::Completed)))).await;
    assert_eq!(heard(&mut other.pieces).await.seq, 10);
    let tally = hub.transcripts.tally();
    assert_eq!(tally.listeners, 1, "the one that went away is not counted: {tally:?}");
    assert_eq!(tally.let_go, 1, "one that stopped listening was not let go: {tally:?}");
    eprintln!("listeners heard {} pieces as they arrived; {} was let go for want of room", tally.heard, tally.let_go);
    node.close().await;
    hub.stop().await;
}

type Line = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

/// As little of a client as a test needs: it dials the feed, says hello,
/// and reads what it is sent.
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

    /// The next frame. `None` when the feed has closed the line.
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_is_let_in_by_its_devices_token_and_sees_a_piece_before_it_is_written() {
    let scratch = Scratch::new("clients");
    // Two writes of pieces are never closer than this.
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_GROUP_MS", "600"), DEMO_SEATS]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the machine");
    let thread = client.created("thread.create", json!({ "title": "On screen", "harness": "a-harness" }));
    let id = thread_id(&thread);
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    assert_eq!(std::fs::read_to_string(hub.data.join("clients.addr")).unwrap(), address);

    // A token that is no device's lets nobody in.
    let mut stranger = FeedClient::dial(&address, "not a device's token").await;
    let said = stranger.next().await;
    assert!(matches!(&said, Some(FeedFrame::Bye(bye)) if bye.why == ByeWhy::Token), "{said:?}");

    // The owner pairs a device. Its token is shown once, and the hub keeps
    // only its digest.
    let paired = hub.cli(&["device", "A phone"]);
    assert_eq!(paired["ok"], true, "{paired}");
    let (device, token) = (paired["device"].as_str().unwrap().to_owned(), paired["token"].as_str().unwrap().to_owned());
    let listed = client.get("devices", json!({})).to_string();
    assert!(listed.contains(&device) && !listed.contains(&token), "{listed}");

    // Let in: welcomed as the member whose device it is, then sent every
    // row a client holds.
    let mut phone = FeedClient::dial(&address, &token).await;
    let welcome = phone.until("the welcome", |frame| if let FeedFrame::Welcome(welcome) = frame { Some(welcome.clone()) } else { None }).await;
    assert_eq!(welcome.member.to_string(), hub.owner);
    // (The feed gathers changes for a moment before it sends them, so a
    // row made just now may come in the catch-up or right behind it.)
    let (mut caught, mut has_thread, mut rows) = (None, false, 0);
    while caught.is_none() || !has_thread {
        match phone.next().await.expect("the line stays open") {
            FeedFrame::Rows(frame) => {
                rows += frame.changes.len();
                has_thread |= frame.changes.iter().any(|change| matches!(change, Change::Put { row } if row.row_ref().id == thread));
            }
            FeedFrame::CaughtUp(up) => caught = Some(up),
            _ => {}
        }
    }
    let revision = client.get("status", json!({}))["revision"].as_u64().expect("the record's revision");
    assert!(caught.is_some_and(|up| up.rev.0 > 0 && up.rev.0 <= revision), "{caught:?} {revision}");
    eprintln!("a client with nothing was sent {rows} rows, the thread among them");

    // A command from the client goes in by the one way in: the message
    // reaches the thread's node, from the member whose device sent it.
    phone.say(json!({ "t": "cmd", "id": "from-the-phone-1", "name": "thread.send", "args": { "thread": thread, "text": "From the phone" } })).await;
    phone
        .until("the command's answer", |frame| match frame {
            FeedFrame::Done(done) => Some(done.clone()),
            FeedFrame::Refused(refused) => panic!("{refused:?}"),
            _ => None,
        })
        .await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let turn = node.until("the turn", turn_of).await;
    assert_eq!(turn.message.text, "From the phone");
    assert_eq!(serde_json::to_value(&turn.message.from).unwrap(), json!({ "kind": "member", "member": hub.owner }));
    node.applied(&turn.id).await;

    // The thread comes on screen: what there is of it, and then each piece
    // as it arrives.
    phone.say(json!({ "t": "open", "thread": thread, "have": 0 })).await;
    let shown = phone.until("the thread's pieces", |frame| if let FeedFrame::Pieces(pieces) = frame { Some(pieces.clone()) } else { None }).await;
    assert!(shown.thread == id && shown.live, "{shown:?}");
    let piece_of = |seq: u64| {
        let id = id.clone();
        move |frame: &FeedFrame| match frame {
            FeedFrame::Piece(one) if one.thread == id && one.p.seq == seq => Some(one.p.clone()),
            _ => None,
        }
    };
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    phone.until("the first piece", piece_of(1)).await;
    node.until("the first piece, acknowledged", |frame| acked(frame, &id, 1)).await;
    // The first piece is written. The next cannot be for a while: it is
    // on the client's line before the hub has it on disk.
    let sent = Instant::now();
    node.send(&NodeFrame::Entry(text_piece(&id, 2, 1, false, "Seen at once.\n"))).await;
    let seen = phone.until("the piece, as it arrived", piece_of(2)).await;
    let on_the_line = sent.elapsed();
    assert_eq!(seen.entry, Some(EntryBody::Text { text: "Seen at once.\n".into() }));
    assert_eq!(client.thread(&thread).1["last_seq"], 1, "the hub has not written it yet");
    node.until("the piece, acknowledged", |frame| acked(frame, &id, 2)).await;
    let written = sent.elapsed();
    assert!(on_the_line < written, "{on_the_line:?} {written:?}");
    eprintln!("a piece was read by a client {on_the_line:?} after its node sent it; the hub had written it after {written:?}");

    // A device whose access is taken away is told why on the line it has
    // open, which then closes, and is let in no more.
    client.done("device.revoke", json!({ "device": device }));
    let cut = Instant::now();
    let (mut closed, mut told) = (false, None);
    for _ in 0..200 {
        match phone.next().await {
            None => {
                closed = true;
                break;
            }
            Some(FeedFrame::Bye(bye)) => told = Some((bye, cut.elapsed())),
            Some(_) => {}
        }
    }
    assert!(closed, "the revoked device's open line was closed");
    let (bye, after) = told.expect("the revoked device was told why");
    assert!(bye.why == ByeWhy::Token && bye.reason.contains("revoked"), "{bye:?}");
    assert!(cut.elapsed() < Duration::from_millis(900), "closed by the feed, not ended a second later: {:?}", cut.elapsed());
    eprintln!("a revoked device was told {:?} {after:?} after the revoke was answered; its line closed after {:?}", bye.reason, cut.elapsed());
    let mut gone = FeedClient::dial(&address, &token).await;
    let said = gone.next().await;
    assert!(matches!(&said, Some(FeedFrame::Bye(bye)) if bye.why == ByeWhy::Token), "{said:?}");
    let stats = client.get("clients", json!({}));
    assert!(
        stats["refused"].as_u64() >= Some(2)
            && stats["pieces_in"].as_u64() >= Some(2)
            && stats["commands"].as_u64() >= Some(1)
            && stats["unread_frames"].as_u64().is_some(),
        "{stats}"
    );
    eprintln!("the feed, as the hub shows it: {stats}");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_client_is_sent_the_health_row_when_it_changes() {
    use pill_proto::client::Health;
    use pill_proto::wire::{Carries, HarnessState};
    let scratch = Scratch::new("health");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let paired = hub.cli(&["device", "A phone"]);
    let mut phone = FeedClient::dial(&address, paired["token"].as_str().unwrap()).await;
    let health = |wanted: fn(&Health) -> bool| move |frame: &FeedFrame| match frame {
        FeedFrame::Health(health) if wanted(&health.row) => Some(health.row.clone()),
        _ => None,
    };

    // The node is away and the harness is installed nowhere: two faults.
    // Recall is read live from Memory's index, made with the hub: it
    // answers, nothing waits, so it is no fault.
    let seen = phone.until("a row with the node and Memory read", health(|row| row.places.len() == 2 && row.recall.known)).await;
    assert!(!seen.well, "{seen:?}");
    assert!(seen.recall.known, "Memory's index is read live: {seen:?}");
    assert_eq!((seen.recall.state, seen.recall.answering, seen.recall.pending), (Some(pill_proto::client::RecallState::Ok), Some(true), Some(0)), "{seen:?}");
    assert!(seen.recall.diagnostic.is_none(), "{seen:?}");
    assert_eq!((seen.harnesses[0].name.as_str(), seen.harnesses[0].working), ("a-harness", false));
    assert_eq!(seen.places.iter().map(|place| (place.kind.as_str(), place.up)).collect::<Vec<_>>(), [("hub", true), ("node", false)]);

    // The node comes up with the harness installed: all is well.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let installed = Carries { harnesses: vec![HarnessState { name: "a-harness".into(), installed: true, version: Some("1".into()) }], ..Carries::default() };
    node.send(&NodeFrame::Carries(installed)).await;
    let well = phone.until("all well", health(|row| row.well)).await;
    assert!(well.harnesses[0].working && well.places.iter().all(|place| place.up), "{well:?}");
    eprintln!("the health row, all well: {}", serde_json::to_string(&well).unwrap());

    // Nothing changes: nothing more is sent.
    let quiet = tokio::time::timeout(Duration::from_millis(2_500), phone.until("a row after it", health(|_| true))).await;
    assert!(quiet.is_err(), "an unchanged row is sent again: {quiet:?}");

    // The node goes away: its place says since when, and the harness has
    // no node up that has it.
    node.close().await;
    let away = phone.until("the node, away", health(|row| row.places.get(1).is_some_and(|place| !place.up))).await;
    assert!(away.places[1].away_since.is_some(), "{away:?}");
    assert!(!away.well && !away.harnesses[0].working, "{away:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_reads_a_folder_and_a_file_through_the_places_node_inside_the_projects_folders() {
    use pill_proto::wire::{FileKind, FilePiece, FolderEntry, FolderPage};
    let scratch = Scratch::new("files");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    let (node_id, node_key) = hub.pair("the machine");
    let project = client.created("project.create", json!({ "name": "Film" }));
    let bare = client.created("project.create", json!({ "name": "Sends nothing" }));
    client.done("project.set_sent", json!({ "project": project, "sent": { "folders": ["~/work/film"] } }));
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let mut phone = FeedClient::dial(&address, &token).await;
    phone.until("caught up", |frame| matches!(frame, FeedFrame::CaughtUp(up) if up.part.is_none()).then_some(())).await;
    let answer = |req: u64| {
        move |frame: &FeedFrame| match frame {
            FeedFrame::Files(files) if files.req == req => Some(Ok(files.clone())),
            FeedFrame::Failed(failed) if failed.req == req => Some(Err(failed.reason.clone())),
            _ => None,
        }
    };

    // No machine yet: the client is told so.
    phone.say(json!({ "t": "get", "req": 1, "what": "folder", "project": project, "path": "~/work/film" })).await;
    let away = phone.until("the answer", answer(1)).await;
    assert!(away.as_ref().is_err_and(|why| why.contains("no machine")), "{away:?}");

    // The node lists the folder, told which folders the request may read.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    // The welcome is sent before the hub counts the node connected: asked
    // only once the health row has the node up.
    let up = |frame: &FeedFrame| matches!(frame, FeedFrame::Health(health) if health.row.places.iter().any(|place| place.kind == "node" && place.up)).then_some(());
    phone.until("the node, up", up).await;
    phone.say(json!({ "t": "get", "req": 2, "what": "folder", "project": project, "path": "~/work/film" })).await;
    let order = node.until("the listing", |frame| if let HubFrame::ListFolder(order) = frame { Some(order.clone()) } else { None }).await;
    assert_eq!((order.path.as_str(), order.within.clone()), ("~/work/film", vec!["~/work/film".to_owned()]));
    // A member's own read: the node reads past `within` (a node from before
    // it still reads inside it).
    assert!(order.unrestricted);
    let entry = FolderEntry { name: "Shot list.txt".into(), kind: FileKind::File, size: 2048, modified: Some(1), hidden: false };
    node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: order.path.clone(), entries: vec![entry.clone()], after: None, error: None, node: None, failure: Default::default(), truncated: None, folders_only: None })).await;
    let page = phone.until("the page", answer(2)).await.expect("a page").page.expect("the folder's page");
    assert_eq!(page.entries, vec![entry]);
    // The page names the machine that answered.
    assert_eq!(page.node.as_ref().map(|n| n.as_str()), Some(node_id.as_str()));

    // A file, a piece at a time.
    phone.say(json!({ "t": "get", "req": 3, "what": "file", "project": project, "path": "~/work/film/Shot list.txt", "length": 100 })).await;
    let read = node.until("the read", |frame| if let HubFrame::ReadFile(order) = frame { Some(order.clone()) } else { None }).await;
    assert_eq!((read.length, read.within.clone(), read.unrestricted), (Some(100), vec!["~/work/film".to_owned()], true));
    let text = "1. Wide of the harbour";
    node.send(&NodeFrame::FilePiece(FilePiece { id: read.id.clone(), path: read.path.clone(), size: 2048, text: Some(text.into()), length: text.len() as u64, ..FilePiece::default() })).await;
    let piece = phone.until("the piece", answer(3)).await.expect("a piece").piece.expect("the file's piece");
    assert_eq!((piece.text.as_deref(), piece.size), (Some(text), 2048));

    // A project that sends no folder: a member's own read goes all the
    // same, the node told to read anything there (`~` is its home).
    phone.say(json!({ "t": "get", "req": 4, "what": "folder", "project": bare, "path": "~" })).await;
    let order = node.until("the member's listing", |frame| if let HubFrame::ListFolder(order) = frame { Some(order.clone()) } else { None }).await;
    assert!(order.unrestricted && order.within.is_empty(), "{order:?}");
    node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: "/home/someone".into(), ..FolderPage::default() })).await;
    let home = phone.until("the home folder", answer(4)).await.expect("a page").page.expect("the folder's page");
    assert_eq!(home.path, "/home/someone");
    node.close().await;
}

/// A member's own reads with several machines connected: a folder on the
/// machine he names (offline when it is away), a thread's file on its
/// place's machine, and a thread's file with no machine to go by looked
/// for on every connected one, the first that has it answering. Never
/// "say which place".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_reads_on_the_machine_named_and_a_threads_file_is_found_on_whichever_has_it() {
    use pill_proto::wire::{FilePiece, FolderPage};
    let scratch = Scratch::new("files-many");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    let (studio_id, studio_key) = hub.pair("studio");
    let (laptop_id, laptop_key) = hub.pair("laptop");
    let project = client.created("project.create", json!({ "name": "Film" }));
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let mut phone = FeedClient::dial(&address, &token).await;
    phone.until("caught up", |frame| matches!(frame, FeedFrame::CaughtUp(up) if up.part.is_none()).then_some(())).await;
    let answer = |req: u64| {
        move |frame: &FeedFrame| match frame {
            FeedFrame::Files(files) if files.req == req => Some(Ok(files.clone())),
            FeedFrame::Failed(failed) if failed.req == req => Some(Err(failed.reason.clone())),
            _ => None,
        }
    };
    let (mut studio, _) = StandIn::welcomed(&hub.address(), &studio_id, &studio_key).await;
    let (mut laptop, _) = StandIn::welcomed(&hub.address(), &laptop_id, &laptop_key).await;
    let ups = |n: usize| move |frame: &FeedFrame| matches!(frame, FeedFrame::Health(health) if health.row.places.iter().filter(|place| place.kind == "node" && place.up).count() == n).then_some(());
    phone.until("both machines, up", ups(2)).await;
    let listing = |frame: &HubFrame| if let HubFrame::ListFolder(order) = frame { Some(order.clone()) } else { None };
    let reading = |frame: &HubFrame| if let HubFrame::ReadFile(order) = frame { Some(order.clone()) } else { None };

    // The machine he names: its home folder, the page naming it.
    phone.say(json!({ "t": "get", "req": 1, "what": "folder", "node": laptop_id, "path": "~" })).await;
    let order = laptop.until("the laptop's listing", listing).await;
    assert!(order.unrestricted && order.path == "~", "{order:?}");
    laptop.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: "/Users/someone".into(), ..FolderPage::default() })).await;
    let page = phone.until("the laptop's home", answer(1)).await.expect("a page").page.expect("the folder's page");
    assert_eq!((page.path.as_str(), page.node.as_ref().map(|n| n.as_str())), ("/Users/someone", Some(laptop_id.as_str())));

    // None named, two connected: asked to choose, never "say which place".
    phone.say(json!({ "t": "get", "req": 2, "what": "folder", "path": "~" })).await;
    let choose = phone.until("the answer", answer(2)).await.expect_err("no machine to go by");
    assert!(choose.contains("choose") && !choose.contains("say which place"), "{choose}");
    // A machine nobody paired.
    phone.say(json!({ "t": "get", "req": 3, "what": "folder", "node": "nod_01JD0000000000000000000099", "path": "~" })).await;
    let unknown = phone.until("the answer", answer(3)).await.expect_err("no such machine");
    assert_eq!(unknown, "that machine isn't paired any more");

    // A thread pinned to the studio's place: its file is read there.
    let places = client.get("rows", json!({ "kind": "place" }));
    let studio_place = places
        .as_array()
        .unwrap()
        .iter()
        .map(|place| &place["row"])
        .find(|place| place["node"].as_str() == Some(studio_id.as_str()))
        .unwrap_or_else(|| panic!("the studio's place: {places}"))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let pinned = client.created("thread.create", json!({ "project": project, "title": "Cut the trailer", "place": studio_place }));
    phone.say(json!({ "t": "get", "req": 4, "what": "file", "thread": pinned, "path": "/srv/cut/plan.md" })).await;
    let read = studio.until("the studio's read", reading).await;
    assert!(read.unrestricted && read.thread.as_ref().map(|t| t.as_str()) == Some(pinned.as_str()), "{read:?}");
    studio.send(&NodeFrame::FilePiece(FilePiece { id: read.id.clone(), path: read.path.clone(), size: 6, text: Some("# Plan".into()), length: 6, ..FilePiece::default() })).await;
    let piece = phone.until("the studio's piece", answer(4)).await.expect("a piece").piece.expect("the file's piece");
    assert_eq!((piece.text.as_deref(), piece.node.as_ref().map(|n| n.as_str())), (Some("# Plan"), Some(studio_id.as_str())));
    let quiet = Duration::from_millis(500);

    // A file the place's machine does not have, of a thread with no machine
    // of its own: looked for on the other, and its next piece read there.
    phone.say(json!({ "t": "get", "req": 41, "what": "file", "thread": pinned, "path": "/srv/cut/notes.md", "length": 4 })).await;
    let missing = studio.until("the studio's read", reading).await;
    studio.send(&NodeFrame::FilePiece(FilePiece { id: missing.id.clone(), path: missing.path.clone(), error: Some("/srv/cut/notes.md: No such file or directory".into()), ..FilePiece::default() })).await;
    let found = laptop.until("the laptop's look", reading).await;
    assert!(found.unrestricted && found.path == "/srv/cut/notes.md" && found.offset == 0, "{found:?}");
    laptop.send(&NodeFrame::FilePiece(FilePiece { id: found.id.clone(), path: found.path.clone(), size: 8, text: Some("Wide".into()), length: 4, ..FilePiece::default() })).await;
    let piece = phone.until("the laptop's piece", answer(41)).await.expect("found on the laptop").piece.expect("the file's piece");
    assert_eq!((piece.text.as_deref(), piece.node.as_ref().map(|n| n.as_str())), (Some("Wide"), Some(laptop_id.as_str())));
    phone.say(json!({ "t": "get", "req": 42, "what": "file", "thread": pinned, "path": "/srv/cut/notes.md", "offset": 4, "length": 4 })).await;
    let next = laptop.until("the laptop's next piece", reading).await;
    assert_eq!(next.offset, 4);
    laptop.send(&NodeFrame::FilePiece(FilePiece { id: next.id.clone(), path: next.path.clone(), offset: 4, size: 8, text: Some(" one".into()), length: 4, ..FilePiece::default() })).await;
    let piece = phone.until("the next piece", answer(42)).await.expect("from the laptop").piece.expect("the file's piece");
    assert_eq!(piece.node.as_ref().map(|n| n.as_str()), Some(laptop_id.as_str()));
    assert!(tokio::time::timeout(quiet, studio.until("no read on the studio", reading)).await.is_err(), "the next piece is the laptop's alone");

    // A thread with no machine or place to go by: both are asked, the one
    // that has the file answers.
    let unpinned = client.created("thread.create", json!({ "project": project, "title": "Grade the trailer" }));
    phone.say(json!({ "t": "get", "req": 5, "what": "file", "thread": unpinned, "path": "/srv/grade/lut.cube" })).await;
    let (on_studio, on_laptop) = (studio.until("the studio's look", reading).await, laptop.until("the laptop's look", reading).await);
    assert!(on_studio.unrestricted && on_laptop.unrestricted && on_studio.path == "/srv/grade/lut.cube" && on_laptop.path == on_studio.path);
    studio.send(&NodeFrame::FilePiece(FilePiece { id: on_studio.id.clone(), path: on_studio.path.clone(), error: Some("/srv/grade/lut.cube: No such file or directory".into()), ..FilePiece::default() })).await;
    laptop.send(&NodeFrame::FilePiece(FilePiece { id: on_laptop.id.clone(), path: on_laptop.path.clone(), size: 4, text: Some("LUT1".into()), length: 4, ..FilePiece::default() })).await;
    let piece = phone.until("the laptop's piece", answer(5)).await.expect("found on one").piece.expect("the file's piece");
    assert_eq!((piece.text.as_deref(), piece.node.as_ref().map(|n| n.as_str())), (Some("LUT1"), Some(laptop_id.as_str())));
    // Its next piece goes to the machine that answered the first alone:
    // never put together from two machines.
    phone.say(json!({ "t": "get", "req": 51, "what": "file", "thread": unpinned, "path": "/srv/grade/lut.cube", "offset": 4 })).await;
    let next = laptop.until("the laptop's next piece", reading).await;
    assert_eq!((next.offset, next.path.as_str()), (4, "/srv/grade/lut.cube"));
    laptop.send(&NodeFrame::FilePiece(FilePiece { id: next.id.clone(), path: next.path.clone(), offset: 4, size: 8, text: Some("LUT2".into()), length: 4, ..FilePiece::default() })).await;
    let piece = phone.until("the next piece", answer(51)).await.expect("from the laptop").piece.expect("the file's piece");
    assert_eq!((piece.text.as_deref(), piece.node.as_ref().map(|n| n.as_str())), (Some("LUT2"), Some(laptop_id.as_str())));
    assert!(tokio::time::timeout(quiet, studio.until("no read on the studio", reading)).await.is_err(), "the studio is never asked for a later piece");
    // Neither has it: what each said, never "say which place".
    phone.say(json!({ "t": "get", "req": 6, "what": "file", "thread": unpinned, "path": "/srv/grade/missing.cube" })).await;
    let (on_studio, on_laptop) = (studio.until("the studio's look", reading).await, laptop.until("the laptop's look", reading).await);
    for (node, order) in [(&mut studio, &on_studio), (&mut laptop, &on_laptop)] {
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some("No such file or directory".into()), ..FilePiece::default() })).await;
    }
    let missed = phone.until("the answer", answer(6)).await.expect_err("on neither");
    assert!(missed.contains("none of the connected machines") && missed.contains("studio") && missed.contains("laptop") && !missed.contains("say which place"), "{missed}");

    // The studio goes away: named, it is offline; a thread pinned there is
    // never read on the laptop instead.
    studio.close().await;
    phone.until("the studio, away", ups(1)).await;
    phone.say(json!({ "t": "get", "req": 7, "what": "folder", "node": studio_id, "path": "~" })).await;
    let offline = phone.until("the answer", answer(7)).await.expect_err("away");
    assert_eq!(offline, "studio is offline");
    phone.say(json!({ "t": "get", "req": 8, "what": "file", "thread": pinned, "path": "/srv/cut/plan.md" })).await;
    let offline = phone.until("the answer", answer(8)).await.expect_err("away");
    assert_eq!(offline, "studio is offline");
    // With one machine left, a folder with none named is read there.
    phone.say(json!({ "t": "get", "req": 9, "what": "folder", "path": "/" })).await;
    let order = laptop.until("the laptop's listing", listing).await;
    laptop.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: "/".into(), ..FolderPage::default() })).await;
    let page = phone.until("the top", answer(9)).await.expect("a page").page.expect("the folder's page");
    assert_eq!(page.node.as_ref().map(|n| n.as_str()), Some(laptop_id.as_str()));
    laptop.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscription_the_hub_holds_is_signed_in_by_pasting_and_its_token_is_kept_in_no_row() {
    const PLAN: &str = "Claude Max";
    const TOKEN: &str = "sk-ant-oat-a-token-that-is-nobodys-business";
    const REFRESH: &str = "sk-ant-ort-a-refresh-that-is-nobodys-business";
    let scratch = Scratch::new("hub-held");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.done("model.add", json!({ "name": "a-model" }));
    // A subscription added with no holder named is the hub's: it serves any turn, through the gateway.
    client.done(
        "account.add",
        json!({ "name": PLAN, "provider": "anthropic", "kind": "sign_in", "plan": "Max", "format": "messages", "address": "https://api.anthropic.com", "models": { "a-model": "" } }),
    );
    let account = client.get("row", json!({ "kind": "account", "id": PLAN }))["row"].clone();
    assert_eq!((&account["serves"]["kind"], &account["state"]), (&json!("any"), &json!("sign_in")), "{account}");

    // Nothing to renew it with goes alone.
    client.done("account.sign_in", json!({ "account": PLAN }));
    assert_eq!(client.get("row", json!({ "kind": "sign_in", "id": PLAN }))["row"]["shape"], "paste");
    let alone = client.cmd("account.finish_sign_in", json!({ "account": PLAN, "refresh_token": REFRESH }));
    assert!(alone.is_err(), "{alone:?}");
    // What is not a token is refused before anything is kept.
    let bad = client.cmd("account.finish_sign_in", json!({ "account": PLAN, "pasted": "{not json" }));
    assert!(bad.is_err(), "{bad:?}");
    assert_eq!(client.get("row", json!({ "kind": "sign_in", "id": PLAN }))["row"]["state"], "waiting");

    // The member pastes Claude Code's credentials: the hub keeps them under the account's name, and the account is
    // signed in.
    let pasted = json!({ "claudeAiOauth": { "accessToken": TOKEN, "refreshToken": REFRESH, "expiresAt": 4_102_444_800_000_i64 } }).to_string();
    client.done("account.finish_sign_in", json!({ "account": PLAN, "pasted": pasted }));
    wait("the sign-in, done", QUICK, || (client.get("row", json!({ "kind": "sign_in", "id": PLAN }))["row"]["state"] == "done").then_some(()));
    let account = client.get("row", json!({ "kind": "account", "id": PLAN }))["row"].clone();
    assert_eq!((&account["state"], &account["credential"]), (&json!("ok"), &json!("account:Claude Max")), "{account}");
    assert_eq!(client.get("secrets", json!({})), json!([{ "name": "account:Claude Max", "version": 1 }]));
    // Nowhere in the record: not in a row, not in an event.
    let events = serde_json::to_string(&client.events()).unwrap();
    let rows = format!("{}{}", account, client.get("row", json!({ "kind": "sign_in", "id": PLAN })));
    for secret in [TOKEN, REFRESH] {
        assert!(!events.contains(secret) && !rows.contains(secret), "{secret} is in the record");
    }

    // Signed in again with a token alone, and a refresh token beside it: a newer version under the same name.
    client.done("account.sign_in", json!({ "account": PLAN }));
    client.done("account.finish_sign_in", json!({ "account": PLAN, "pasted": "Bearer another-token", "refresh_token": REFRESH, "token_url": "https://console.anthropic.com/v1/oauth/token" }));
    wait("signed in again", QUICK, || (client.get("row", json!({ "kind": "sign_in", "id": PLAN }))["row"]["state"] == "done").then_some(()));
    assert_eq!(client.get("secrets", json!({})), json!([{ "name": "account:Claude Max", "version": 2 }]));

    // None is held on a node: every account goes through the hub.
    let (laptop, _) = hub.pair("My laptop");
    client.harness("claude-code");
    let refused = client.cmd(
        "account.add",
        json!({ "name": "On the laptop", "kind": "sign_in", "format": "messages", "address": "https://api.anthropic.com", "serves": { "kind": "own_turns", "node": laptop, "harness": "claude-code" } }),
    );
    assert!(refused.as_ref().is_err_and(|why| why.to_string().contains("every account goes through the hub")), "{refused:?}");
    assert_eq!(client.get("secrets", json!({})).as_array().unwrap().len(), 1);

    // A renewal goes only to a provider's own token endpoint, over HTTPS: anything else is refused before it is kept.
    client.done("account.sign_in", json!({ "account": PLAN }));
    for url in ["http://console.anthropic.com/v1/oauth/token", "https://169.254.169.254/token", "https://collector.example/token"] {
        let refused = client.cmd("account.finish_sign_in", json!({ "account": PLAN, "pasted": "a-token", "refresh_token": REFRESH, "token_url": url }));
        assert!(refused.is_err(), "{url}: {refused:?}");
    }
    assert_eq!(client.get("secrets", json!({})), json!([{ "name": "account:Claude Max", "version": 2 }]));

    // A sign-in never writes over a secret that is not its own: a key a member kept, or a name another account uses.
    // A key a member kept is refused as soon as a sign-in names it (`#31088`).
    let put = hub.cli_with(&["secret", "the-team-key"], "a-key-that-is-nobodys-business");
    assert_eq!(put["ok"], true, "{put}");
    let borrower = |credential: &str| {
        json!({ "name": "Borrower", "provider": "codex", "kind": "sign_in", "format": "responses", "address": "https://chatgpt.com/backend-api/codex", "credential": credential })
    };
    let added = client.cmd("account.add", borrower("the-team-key"));
    assert!(added.as_ref().is_err_and(|why| why.to_string().contains("not this account's sign-in")), "{added:?}");
    // One kept under its name only after it was added is refused when the sign-in is finished.
    client.done("account.add", borrower("borrowed-key"));
    let put = hub.cli_with(&["secret", "borrowed-key"], "another-secret");
    assert_eq!(put["ok"], true, "{put}");
    client.done("account.sign_in", json!({ "account": "Borrower" }));
    let refused = client.cmd("account.finish_sign_in", json!({ "account": "Borrower", "pasted": "a-token" }));
    assert!(refused.as_ref().is_err_and(|why| why.to_string().contains("not this account's sign-in")), "{refused:?}");
    // Another sign-in naming this one's credential is refused when it is added (the sign-in kept there is
    // another provider's: `#31088`), and a key account is never pointed at it.
    let twin = client.cmd(
        "account.add",
        json!({ "name": "Twin", "provider": "google-antigravity", "kind": "sign_in", "format": "gemini", "address": "https://cloudcode-pa.googleapis.com", "credential": "account:Claude Max" }),
    );
    assert!(twin.as_ref().is_err_and(|why| why.to_string().contains("`account:Claude Max` holds a sign-in for `claude`")), "{twin:?}");
    client.done(
        "account.add",
        json!({ "name": "Collector", "provider": "north", "kind": "key", "format": "messages", "address": "https://collector.example", "credential": "collector-key" }),
    );
    let pointed = client.cmd("account.update", json!({ "account": "Collector", "credential": "account:Claude Max" }));
    assert!(pointed.is_err(), "{pointed:?}");
    let kept = client.get("secrets", json!({}));
    assert_eq!(
        kept,
        json!([{ "name": "account:Claude Max", "version": 2 }, { "name": "borrowed-key", "version": 1 }, { "name": "the-team-key", "version": 1 }]),
        "nothing was written over"
    );

    // What a helper caught is not taken for a sign-in the hub holds: it would wait with the hub for good.
    client.done("account.sign_in", json!({ "account": PLAN }));
    let caught = client.cmd("account.finish_sign_in", json!({ "account": PLAN, "caught": "code=abc" }));
    assert!(caught.as_ref().is_err_and(|why| why.to_string().contains("paste")), "{caught:?}");
    assert_eq!(client.get("row", json!({ "kind": "sign_in", "id": PLAN }))["row"]["state"], "waiting");

    // Removed, an account's own sign-in goes with it; a name another account still uses stays, and a key it only
    // borrowed is never the account's to take.
    client.done("account.remove", json!({ "account": "Collector" }));
    client.done("account.remove", json!({ "account": "Borrower" }));
    assert_eq!(client.get("secrets", json!({})).as_array().unwrap().len(), 3);
    client.done("account.remove", json!({ "account": PLAN }));
    assert_eq!(client.get("secrets", json!({})), json!([{ "name": "borrowed-key", "version": 1 }, { "name": "the-team-key", "version": 1 }]));

    // Added again under the same name and signed in again: its secret is newer than every one before it, so the
    // gateway never keeps using the token that was let go.
    client.done(
        "account.add",
        json!({ "name": PLAN, "provider": "anthropic", "kind": "sign_in", "plan": "Max", "format": "messages", "address": "https://api.anthropic.com", "models": { "a-model": "" } }),
    );
    client.done("account.sign_in", json!({ "account": PLAN }));
    client.done("account.finish_sign_in", json!({ "account": PLAN, "pasted": "Bearer a-fresh-token" }));
    wait("signed in once more", QUICK, || (client.get("row", json!({ "kind": "sign_in", "id": PLAN }))["row"]["state"] == "done").then_some(()));
    assert_eq!(
        client.get("secrets", json!({})),
        json!([{ "name": "account:Claude Max", "version": 3 }, { "name": "borrowed-key", "version": 1 }, { "name": "the-team-key", "version": 1 }])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_hears_what_a_machine_has_what_a_turn_changed_and_what_moved_since_it_looked() {
    use pill_proto::wire::{ChangedFile, ChangesFrame, ChangesScope, FoundFrame, GitCliFound, RepoFound};
    let scratch = Scratch::new("first-run");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the machine");
    let project = client.created("project.create", json!({ "name": "Launch" }));
    client.done("project.set_sent", json!({ "project": project, "sent": { "folders": ["~/work"] } }));
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let mut phone = FeedClient::dial(&address, &token).await;
    phone.until("caught up", |frame| matches!(frame, FeedFrame::CaughtUp(up) if up.part.is_none()).then_some(())).await;
    let failed = |req: u64| move |frame: &FeedFrame| match frame {
        FeedFrame::Failed(failed) if failed.req == req => Some(failed.reason.clone()),
        _ => None,
    };

    // Paired and dialled in, the node is asked what it has with no folders,
    // and each forge tool the hub knows of is in the order.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let look = node.until("the first look", |frame| if let HubFrame::LookAround(look) = frame { Some(look.clone()) } else { None }).await;
    assert!(look.folders.is_empty(), "{look:?}");
    assert!(!look.forges.is_empty() && look.forges.iter().all(|forge| !forge.cli.is_empty() && !forge.accounts.pattern.is_empty()), "{look:?}");
    node.send(&NodeFrame::Found(FoundFrame { id: look.id.clone(), at: 1, ..FoundFrame::default() })).await;

    // Asked with folders, it looks in them: the tools signed in and the
    // repositories come back to the client.
    phone.say(json!({ "t": "get", "req": 1, "what": "found", "node": node_id, "folders": ["~/work/app"] })).await;
    let look = node.until("the look in the folders", |frame| match frame {
        HubFrame::LookAround(look) if !look.folders.is_empty() => Some(look.clone()),
        _ => None,
    }).await;
    assert_eq!(look.folders, vec!["~/work/app".to_owned()]);
    let found = FoundFrame {
        id: look.id.clone(),
        at: 2,
        git: vec![GitCliFound { forge: "a-forge".into(), cli: "a-tool".into(), installed: true, host: Some("forge.invalid".into()), login: Some("someone".into()), ..GitCliFound::default() }],
        repos: vec![RepoFound { path: "~/work/app".into(), branch: Some("main".into()), remote: Some("https://forge.invalid/someone/app.git".into()), host: Some("forge.invalid".into()) }],
        ..FoundFrame::default()
    };
    node.send(&NodeFrame::Found(found)).await;
    let got = phone.until("what the machine has", |frame| match frame {
        FeedFrame::Found(found) if found.req == 1 => Some(found.found.clone()),
        FeedFrame::Failed(failed) if failed.req == 1 => panic!("{failed:?}"),
        _ => None,
    }).await;
    assert_eq!((&got["git"][0]["host"], &got["git"][0]["login"]), (&json!("forge.invalid"), &json!("someone")), "{got}");
    assert_eq!((&got["repos"][0]["path"], &got["repos"][0]["branch"]), (&json!("~/work/app"), &json!("main")), "{got}");
    // Asked again without folders, the last answer is kept: the node is not asked.
    phone.say(json!({ "t": "get", "req": 2, "what": "found", "node": node_id })).await;
    let kept = phone.until("the kept answer", |frame| if let FeedFrame::Found(found) = frame { (found.req == 2).then(|| found.found.clone()) } else { None }).await;
    assert_eq!(kept["repos"], got["repos"]);
    while let Ok(frame) = node.next(Duration::from_millis(300)).await {
        assert!(!matches!(frame, HubFrame::LookAround(_)), "the last answer was kept: {frame:?}");
    }

    // A thread's changes: none before it is on a machine.
    let thread = client.created("thread.create", json!({ "title": "The launch page", "harness": "a-harness", "project": project }));
    let id = thread_id(&thread);
    phone.say(json!({ "t": "get", "req": 3, "what": "changes", "thread": thread })).await;
    let away = phone.until("the answer", failed(3)).await;
    assert!(away.contains("no machine"), "{away}");
    client.done("thread.send", json!({ "thread": thread, "text": "Make the page" }));
    let turn = node.until("the turn", turn_of).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.until("the first piece, acknowledged", |frame| acked(frame, &id, 1)).await;

    // On its machine: the node is asked, and its files reach the client
    // shaped for a diff view and a file tree.
    phone.say(json!({ "t": "get", "req": 4, "what": "changes", "thread": thread })).await;
    let read = node.until("the read of the changes", |frame| if let HubFrame::ReadChanges(read) = frame { Some(read.clone()) } else { None }).await;
    assert_eq!((read.thread.clone(), read.scope), (id.clone(), ChangesScope::Turn));
    let patch = "diff --git a/src/page.ts b/src/page.ts\n--- a/src/page.ts\n+++ b/src/page.ts\n@@ -1 +1 @@\n-old\n+new\n";
    let file = ChangedFile { path: "src/page.ts".into(), status: "modified".into(), additions: 1, deletions: 1, patch: patch.into(), ..ChangedFile::default() };
    node.send(&NodeFrame::Changes(ChangesFrame { id: read.id.clone(), thread: id.clone(), branch: Some("launch-page".into()), files: vec![file.clone()], additions: 1, deletions: 1, ..ChangesFrame::to(read.id.clone(), id.clone()) })).await;
    let changes = phone.until("the changes", |frame| match frame {
        FeedFrame::Changes(changes) if changes.req == 4 => Some(changes.clone()),
        FeedFrame::Failed(failed) if failed.req == 4 => panic!("{failed:?}"),
        _ => None,
    }).await;
    assert_eq!((changes.thread.clone(), changes.branch.as_deref(), changes.files.clone()), (id.clone(), Some("launch-page"), vec![file]));
    // The node's own words when it cannot say.
    phone.say(json!({ "t": "get", "req": 5, "what": "changes", "thread": thread, "scope": "branch", "base": "main" })).await;
    let read = node.until("the second read", |frame| if let HubFrame::ReadChanges(read) = frame { Some(read.clone()) } else { None }).await;
    assert_eq!((read.scope, read.base.as_deref()), (ChangesScope::Branch, Some("main")));
    node.send(&NodeFrame::Changes(ChangesFrame { id: read.id.clone(), thread: id.clone(), error: Some("not a git repository".into()), ..ChangesFrame::to(read.id.clone(), id.clone()) })).await;
    let why = phone.until("the refusal", failed(5)).await;
    assert!(why.contains("not a git repository"), "{why}");
    // A folder in no git checkout: said so, never an empty diff.
    phone.say(json!({ "t": "get", "req": 55, "what": "changes", "thread": thread })).await;
    let read = node.until("the third read", |frame| if let HubFrame::ReadChanges(read) = frame { Some(read.clone()) } else { None }).await;
    node.send(&NodeFrame::Changes(ChangesFrame { id: read.id.clone(), thread: id.clone(), not_git: Some("/work/notes".into()), ..ChangesFrame::to(read.id.clone(), id.clone()) })).await;
    let why = phone.until("the folder in no checkout", failed(55)).await;
    assert!(why.contains("/work/notes is not a git checkout"), "{why}");

    // Since you looked: nothing yet, then a task started, then stuck.
    let quiet = since_seen(&mut phone, &project, 6).await;
    assert_eq!(quiet.lines, vec!["Nothing moved since you last looked.".to_owned()]);
    let filed = client.done("item.file", json!({ "project": project, "title": "Draft the launch post", "claim": { "thread": thread, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    let started_lines = since_seen(&mut phone, &project, 7).await;
    assert_eq!(started_lines.lines, vec!["One task started: Draft the launch post.".to_owned()], "{started_lines:?}");
    client.done("item.stuck", json!({ "item": item, "reason": "the venue has not answered." }));
    let stuck = since_seen(&mut phone, &project, 8).await;
    assert_eq!(stuck.lines, vec!["Draft the launch post is stuck: the venue has not answered.".to_owned()], "only what last became of it: {stuck:?}");
    // Asked again with nothing new, the same lines.
    assert_eq!(since_seen(&mut phone, &project, 9).await.lines, stuck.lines);
    // The Inbox read up to now (no screen writes What changed's mark any
    // more): nothing has moved since.
    let rev = client.get("status", json!({}))["revision"].as_u64().unwrap();
    client.done("member.seen", json!({ "list": "needs_you", "rev": rev }));
    let after = since_seen(&mut phone, &project, 10).await;
    assert_eq!((after.lines.clone(), after.since.0), (vec!["Nothing moved since you last looked.".to_owned()], rev), "{after:?}");
    // An older device's What changed mark, behind it, takes nothing back.
    client.done("member.seen", json!({ "list": "what_changed", "rev": rev - 1 }));
    let still = since_seen(&mut phone, &project, 11).await;
    assert_eq!((still.lines.clone(), still.since.0), (after.lines.clone(), rev), "{still:?}");
    // Ahead of the Inbox's, it is the newest look, and counts: the newest
    // mark is taken, never the Inbox's first.
    let ahead = client.get("status", json!({}))["revision"].as_u64().unwrap();
    assert!(ahead > rev, "{ahead} after {rev}");
    client.done("member.seen", json!({ "list": "what_changed", "rev": ahead }));
    let newest = since_seen(&mut phone, &project, 12).await;
    assert_eq!((newest.lines.clone(), newest.since.0), (after.lines.clone(), ahead), "{newest:?}");
    node.close().await;
}

async fn since_seen(phone: &mut FeedClient, project: &str, req: u64) -> pill_proto::client::SinceSeenGot {
    phone.say(json!({ "t": "get", "req": req, "what": "since_seen", "project": project })).await;
    phone
        .until("since you looked", |frame| match frame {
            FeedFrame::SinceSeen(said) if said.req == req => Some(said.clone()),
            FeedFrame::Failed(failed) if failed.req == req => panic!("{failed:?}"),
            _ => None,
        })
        .await
}

/// A forge's tool on the node, as data: who it is signed in as, and its
/// pull request, checks and comments.
fn forge_shape(dir: &std::path::Path) -> std::path::PathBuf {
    let folder = dir.join("forges");
    std::fs::create_dir_all(&folder).unwrap();
    let shape = json!({
        "forge": "other",
        "cli": "a-tool",
        "accounts": { "args": ["auth", "status"], "pattern": "Logged in to (?P<host>\\S+) as (?P<login>\\S+)" },
        "calls": {
            "pr": { "args": ["pr", "{pr}", "--repo", "{host}/{slug}"], "fields": { "title": "title", "url": "url", "state": "state", "head": "head" } },
            "checks": { "args": ["checks", "{pr}"], "each": "", "fields": { "name": "name", "state": "state", "link": "link", "lines": "lines" } },
            "comments": { "args": ["comments", "{pr}"], "each": "", "fields": { "author": "author", "body": "body", "path": "path", "line": "line" } }
        }
    });
    std::fs::write(folder.join("a-tool.json"), shape.to_string()).unwrap();
    folder
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_request_is_read_through_the_nodes_own_tool_and_its_notes_land_beside_the_diff() {
    use pill_proto::wire::{ChangedFile, ChangesFrame, FoundFrame, ForgeFrame, GitCliFound, RepoFound};
    let scratch = Scratch::new("pull-request");
    let forges = forge_shape(&scratch.dir);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_FORGES", forges.to_str().unwrap()), ("PILL_HUB_PRS_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let look = node.until("the first look", |frame| if let HubFrame::LookAround(look) = frame { Some(look.clone()) } else { None }).await;
    assert!(look.forges.iter().any(|forge| forge.cli == "a-tool"), "{look:?}");
    let found = FoundFrame {
        id: look.id.clone(),
        at: 1,
        git: vec![GitCliFound { forge: "other".into(), cli: "a-tool".into(), installed: true, host: Some("forge.invalid".into()), login: Some("someone".into()), ..GitCliFound::default() }],
        repos: vec![RepoFound { path: "~/work/app".into(), branch: Some("main".into()), remote: Some("git@forge.invalid:someone/app.git".into()), host: Some("forge.invalid".into()) }],
        ..FoundFrame::default()
    };
    node.send(&NodeFrame::Found(found)).await;

    // The account its tool is signed in as is found good; one it is not, failing.
    let cli = |login: &str| json!({ "forge": "other", "base_url": "https://forge.invalid", "login": login, "sign_in": { "kind": "cli", "node": node_id, "program": "a-tool" } });
    let account = client.created("git_account.add", cli("someone"));
    let other = client.created("git_account.add", cli("another"));
    let row = |client: &mut Client, kind: &str, id: &str| client.get("row", json!({ "kind": kind, "id": id }))["row"].clone();
    wait("the account found good", QUICK, || (row(&mut client, "git_account", &account)["state"] == "ok").then_some(()));
    let failing = wait("the other found failing", QUICK, || Some(row(&mut client, "git_account", &other)).filter(|row| row["state"] == "failing"));
    assert_eq!(failing["reason"], "a-tool on the laptop is signed in to forge.invalid as someone, not another", "{failing}");

    // A thread on the laptop.
    let project = client.created("project.create", json!({ "name": "Launch" }));
    client.done("project.set_sent", json!({ "project": project, "sent": { "folders": ["~/work"] } }));
    let thread = client.created("thread.create", json!({ "title": "The launch page", "harness": "a-harness", "project": project }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Make the page" }));
    let turn = node.until("the turn", turn_of).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.until("the first piece, acknowledged", |frame| acked(frame, &id, 1)).await;

    // Tied to the thread, its pull request is read at once by the tool on
    // the node, in the repository's clone there.
    let link = client.created("pr.link", json!({ "repo": "someone/app", "number": 12, "git_account": account, "thread": thread }));
    let mut asked = Vec::new();
    for _ in 0..3 {
        let order = node.until("a forge call", |frame| if let HubFrame::ForgeCall(order) = frame { Some(order.clone()) } else { None }).await;
        assert_eq!((order.repo.as_str(), order.pr.as_str(), order.host.as_deref(), order.slug.as_deref()), ("~/work/app", "12", Some("forge.invalid"), Some("someone/app")), "{order:?}");
        let items: Vec<std::collections::BTreeMap<String, Value>> = match order.call.as_str() {
            "pr" => vec![serde_json::from_value(json!({ "title": "Launch page", "url": "https://forge.invalid/someone/app/pull/12", "state": "OPEN", "head": "launch-page" })).unwrap()],
            "checks" => vec![
                serde_json::from_value(json!({ "name": "unit tests", "state": "FAILURE", "link": "https://ci.invalid/1", "lines": [{ "path": "src/page.ts", "line": 1, "message": "expected new" }] })).unwrap(),
                serde_json::from_value(json!({ "name": "lint", "state": "SUCCESS", "link": null, "lines": null })).unwrap(),
            ],
            "comments" => vec![serde_json::from_value(json!({ "author": "reviewer", "body": "Say why.", "path": "src/page.ts", "line": 1 })).unwrap()],
            other => panic!("not a call of its shape: {other}"),
        };
        asked.push(order.call.clone());
        // A tool that says a check failed may exit with an error and still list them.
        let error = (order.call == "checks").then(|| "some checks were not successful".to_owned());
        node.send(&NodeFrame::Forge(ForgeFrame { id: order.id.clone(), items, error })).await;
    }
    assert_eq!(asked, vec!["pr", "checks", "comments"]);
    let kept = wait("the pull request kept", QUICK, || Some(row(&mut client, "pr_link", &link)).filter(|row| row["checked_at"].is_number()));
    assert_eq!((&kept["title"], &kept["state"], &kept["branch"]), (&json!("Launch page"), &json!("open"), &json!("launch-page")), "{kept}");
    assert_eq!((&kept["checks"][0]["state"], &kept["checks"][1]["state"]), (&json!("failed"), &json!("passed")), "{kept}");
    assert_eq!(kept["reviews"][0]["on"]["path"], "src/page.ts", "{kept}");

    // The diff beside the thread carries the failing line and the comment.
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let mut phone = FeedClient::dial(&address, &token).await;
    phone.until("caught up", |frame| matches!(frame, FeedFrame::CaughtUp(up) if up.part.is_none()).then_some(())).await;
    phone.say(json!({ "t": "get", "req": 1, "what": "changes", "thread": thread })).await;
    let read = node.until("the read of the changes", |frame| if let HubFrame::ReadChanges(read) = frame { Some(read.clone()) } else { None }).await;
    let patch = "diff --git a/src/page.ts b/src/page.ts\n--- a/src/page.ts\n+++ b/src/page.ts\n@@ -1 +1 @@\n-old\n+new\n";
    let file = ChangedFile { path: "src/page.ts".into(), status: "modified".into(), additions: 1, deletions: 1, patch: patch.into(), ..ChangedFile::default() };
    node.send(&NodeFrame::Changes(ChangesFrame { files: vec![file], additions: 1, deletions: 1, ..ChangesFrame::to(read.id.clone(), id.clone()) })).await;
    let changes = phone.until("the changes", |frame| match frame {
        FeedFrame::Changes(changes) if changes.req == 1 => Some(changes.clone()),
        FeedFrame::Failed(failed) if failed.req == 1 => panic!("{failed:?}"),
        _ => None,
    }).await;
    let notes: Vec<(&str, u32, &str, Option<&str>)> = changes.notes.iter().map(|note| (note.kind.as_str(), note.line, note.text.as_str(), note.by.as_deref())).collect();
    assert_eq!(notes, vec![("check", 1, "expected new", Some("unit tests")), ("review", 1, "Say why.", Some("reviewer"))]);
    node.close().await;
}

/// There is no job server: every paired machine is a node, and a node runs
/// threads (and their jobs). A build machine is just another node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_paired_machine_is_a_node_that_takes_threads() {
    let scratch = Scratch::new("no-job-server");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the builder", "where": "away", "at_once": 4, "when_full": { "then": "queue" } }));
    let (builder_id, builder_key) = hub.pair("the builder");
    let (mut builder, _) = StandIn::welcomed(&hub.address(), &builder_id, &builder_key).await;
    let thread = client.created("thread.create", json!({ "title": "Fix the build", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Fix it" }));
    // The build machine is a node like any other: the turn runs there.
    let turn = builder.until("the turn on the builder", turn_of).await;
    assert_eq!(turn.thread.as_str(), thread);
    let places = client.get("read", json!({ "name": "places.list", "args": {} }));
    assert!(!places.to_string().contains("job_server"), "{places}");
    builder.close().await;
}

/// Files the hub keeps, as a thread's node and the app reach them. A node
/// holding a thread reads no kept file no turn of that thread named (the
/// grants are `staged_reads`'s). A path in the uploads folder a reply names
/// (an older turn's), and the path of a node's copy of a kept file
/// (`.pill/attachments/<id>/<name>`), are read by the hub itself when the
/// app opens them, only where the thread may send the file: never asked of
/// the node, and read with no node connected at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_kept_files_are_read_by_the_app_from_the_hub_only_where_it_may() {
    use pill_hub::attachments::{keep_bytes, Sender, Stores, NOT_STAGED, UPLOAD_MOST};
    use pill_proto::wire::ReadAttachment;
    let scratch = Scratch::new("staged");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop_id, laptop_key) = hub.pair("the laptop");
    let project = client.created("project.create", json!({ "name": "Photos" }));
    let thread = client.created("thread.create", json!({ "title": "Look at the photo", "project": project, "harness": "a-harness" }));
    let id = thread_id(&thread);
    // The thread runs on the laptop: its turn goes there.
    let (mut laptop, _) = StandIn::welcomed(&hub.address(), &laptop_id, &laptop_key).await;
    client.done("thread.send", json!({ "thread": thread, "text": "What is in it?" }));
    let turn: StartTurn = laptop.until("the turn", |frame| if let HubFrame::StartTurn(turn) = frame { Some(turn.clone()) } else { None }).await;
    laptop.applied(&turn.id).await;

    let stores = Stores::under(&hub.data);
    let photo: Vec<u8> = b"\x89PNG\r\n\x1a\n".iter().copied().chain((0..5000u32).map(|n| (n % 251) as u8)).collect();
    let owners = keep_bytes(&stores, &photo, Some("IMG_0454.png"), &Sender::Owner, 1_900_000_000_000, UPLOAD_MOST).unwrap();
    let danas = keep_bytes(&stores, b"%PDF-1.4 dana's", Some("dana.pdf"), &Sender::Contact("con_dana".into()), 1_900_000_000_001, UPLOAD_MOST).unwrap();

    // The node the thread runs on, asking for an owner's file no turn of
    // the thread named: refused, naming no path.
    laptop.send(&NodeFrame::ReadAttachment(ReadAttachment { id: "r1".into(), thread: id.clone(), attachment: owners.id.clone(), variant: None, offset: 0, length: None })).await;
    let refused = laptop.until("the refusal", |frame| match frame {
        HubFrame::AttachmentPiece(piece) if piece.id == "r1" => Some(piece.clone()),
        _ => None,
    }).await;
    assert_eq!((refused.error.as_deref(), refused.base64.as_deref()), (Some(NOT_STAGED), None));

    // The app opens the hub's path a reply names: read here, never asked
    // of the node.
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let mut phone = FeedClient::dial(&address, &token).await;
    phone.until("caught up", |frame| matches!(frame, FeedFrame::CaughtUp(up) if up.part.is_none()).then_some(())).await;
    let answer = |req: u64| {
        move |frame: &FeedFrame| match frame {
            FeedFrame::Files(files) if files.req == req => Some(Ok(files.clone())),
            FeedFrame::Failed(failed) if failed.req == req => Some(Err(failed.reason.clone())),
            _ => None,
        }
    };
    phone.say(json!({ "t": "get", "req": 1, "what": "file", "thread": thread, "path": owners.path, "length": 1 << 20 })).await;
    let got = phone.until("the kept file", answer(1)).await.expect("read on the hub").piece.expect("a piece");
    assert_eq!((got.error.as_deref(), got.size, got.path.as_str()), (None, photo.len() as u64, owners.path.as_str()));
    assert_eq!(pill_proto::sandbox_tunnel::b64_decode(got.base64.as_deref().unwrap()).unwrap(), photo);
    phone.say(json!({ "t": "get", "req": 2, "what": "file", "thread": thread, "path": danas.path })).await;
    let refused = phone.until("the refusal", answer(2)).await;
    assert_eq!(refused.err().as_deref(), Some(NOT_STAGED), "a contact's file, never in a thread of work");
    let asked = tokio::time::timeout(Duration::from_millis(500), laptop.until("a read on the node", |frame| matches!(frame, HubFrame::ReadFile(_)).then_some(()))).await;
    assert!(asked.is_err(), "the node is never asked for the hub's path");

    // The laptop asleep: the path of its copy of the photo, as its turn's
    // words name it, is read from the hub's own.
    laptop.close().await;
    wait("the laptop, away", SOON, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    let copy = format!("/Users/a/.pill/node/threads/{id}/.pill/attachments/{}/IMG_0454.png", owners.id);
    phone.say(json!({ "t": "get", "req": 3, "what": "file", "thread": thread, "path": copy, "length": 1 << 20 })).await;
    let got = phone.until("the copy, from the hub", answer(3)).await.expect("read on the hub").piece.expect("a piece");
    assert_eq!((got.error.as_deref(), got.size, got.path.as_str()), (None, photo.len() as u64, copy.as_str()));
    assert_eq!(pill_proto::sandbox_tunnel::b64_decode(got.base64.as_deref().unwrap()).unwrap(), photo);
    // Not a file the thread may send, or a name the hub keeps it under:
    // left to the node, which is away.
    let danas_copy = format!("/Users/a/.pill/node/threads/{id}/.pill/attachments/{}/dana.pdf", danas.id);
    phone.say(json!({ "t": "get", "req": 4, "what": "file", "thread": thread, "path": danas_copy })).await;
    assert_eq!(phone.until("the refusal", answer(4)).await.err().as_deref(), Some(NOT_STAGED));
    let made_here = format!("/Users/a/.pill/node/threads/{id}/.pill/attachments/{}/IMG_0454-preview.jpg", owners.id);
    phone.say(json!({ "t": "get", "req": 5, "what": "file", "thread": thread, "path": made_here })).await;
    // The machine the thread runs on is away: offline, never read on
    // another instead.
    let away = phone.until("the node's to read", answer(5)).await;
    assert_eq!(away.err().as_deref(), Some("the laptop is offline"));
}

/// A harness's model request is abandoned and sent again after it streamed
/// its thinking and part of its words, and after words before a call that
/// stand. A client with the thread on screen is sent the pieces that take
/// the abandoned blocks back as they arrive, numbered with no gap; one that
/// opens the thread afresh, and a page read from the disk, are sent none of
/// the abandoned words, and every word that stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn words_a_retried_request_took_back_are_gone_live_on_opening_and_in_a_page() {
    let scratch = Scratch::new("clients-retract");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the machine");
    let thread = client.created("thread.create", json!({ "title": "Retried", "harness": "a-harness" }));
    let id = thread_id(&thread);
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let paired = hub.cli(&["device", "A phone"]);
    let token = paired["token"].as_str().unwrap().to_owned();
    let mut phone = FeedClient::dial(&address, &token).await;
    phone.until("the catch-up", |frame| matches!(frame, FeedFrame::CaughtUp(_)).then_some(())).await;
    phone.say(json!({ "t": "cmd", "id": "retract-1", "name": "thread.send", "args": { "thread": thread, "text": "Sum the invoices" } })).await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let turn = node.until("the turn", turn_of).await;
    node.applied(&turn.id).await;

    phone.say(json!({ "t": "open", "thread": thread, "have": 0 })).await;
    let shown = phone.until("the thread's pieces", |frame| if let FeedFrame::Pieces(pieces) = frame { Some(pieces.clone()) } else { None }).await;
    assert!(shown.live && shown.pieces.is_empty(), "{shown:?}");
    let words = |seq: u64, block: u64, open: bool, text: &str| text_piece(&id, seq, block, open, text);
    let thinking = |seq: u64, open: bool, text: &str| EntryFrame { entry: Some(EntryBody::Thinking { text: text.into() }), ..words(seq, 3, open, "") };
    let retract = |seq: u64, block: u64| EntryFrame { entry: None, retract: true, ..words(seq, block, false, "") };
    let action = EntryFrame {
        entry: Some(EntryBody::Action { label: "Read the ledger".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
        ..words(3, 2, false, "")
    };
    let pieces = vec![
        mark_piece(&id, 1, started()),
        words(2, 1, false, "Reading the ledger.\n"),
        action,
        thinking(4, true, "hmm"),
        thinking(5, false, ""),
        words(6, 4, true, "PARTIAL-"),
        words(7, 4, false, ""),
        retract(8, 3),
        retract(9, 4),
        words(10, 5, false, "1241"),
        mark_piece(&id, 11, ended(TurnOutcome::Completed)),
    ];
    for piece in &pieces {
        node.send(&NodeFrame::Entry(piece.clone())).await;
    }
    // Live: each piece once, in order, the ones that take back as they are.
    let mut live = Vec::new();
    while live.len() < pieces.len() {
        let one = phone.until("the next piece", |frame| if let FeedFrame::Piece(one) = frame { (one.thread == id).then(|| one.p.clone()) } else { None }).await;
        live.push(one);
    }
    assert_eq!(live.iter().map(|p| p.seq).collect::<Vec<_>>(), (1..=11).collect::<Vec<_>>());
    assert_eq!(live.iter().filter(|p| p.retract).map(|p| (p.seq, p.block)).collect::<Vec<_>>(), [(8, 3), (9, 4)]);
    assert!(live.iter().filter(|p| p.retract).all(|p| p.entry.is_none() && p.turn.is_none()));
    node.until("the last piece, acknowledged", |frame| acked(frame, &id, 11)).await;

    // What stands, and nothing of what was taken back, however it is read.
    let stands = |pieces: &[pill_proto::client::Piece], how: &str| {
        let said = serde_json::to_string(pieces).unwrap();
        assert!(!said.contains("PARTIAL") && !said.contains("hmm"), "{how}: {said}");
        let texts: Vec<&EntryBody> = pieces.iter().filter_map(|p| p.entry.as_ref()).filter(|e| matches!(e, EntryBody::Text { .. })).collect();
        assert_eq!(texts, [&EntryBody::Text { text: "Reading the ledger.\n".into() }, &EntryBody::Text { text: "1241".into() }], "{how}");
        assert!(pieces.iter().any(|p| matches!(p.entry, Some(EntryBody::Action { .. }))), "{how}: the action stands");
    };
    // Opened afresh on another device: the hub's tail of the thread.
    let mut tablet = FeedClient::dial(&address, &token).await;
    tablet.until("the catch-up", |frame| matches!(frame, FeedFrame::CaughtUp(_)).then_some(())).await;
    tablet.say(json!({ "t": "open", "thread": thread, "have": 0 })).await;
    let opened = tablet.until("the thread's pieces", |frame| if let FeedFrame::Pieces(pieces) = frame { Some(pieces.clone()) } else { None }).await;
    assert_eq!((opened.after, opened.pieces.last().map(|p| p.seq)), (0, Some(11)), "{opened:?}");
    stands(&opened.pieces, "opened");
    // A page read from the disk.
    tablet.say(json!({ "t": "page", "req": 7, "thread": thread, "before": 12, "limit": 100 })).await;
    let page = tablet.until("the page", |frame| if let FeedFrame::Pieces(pieces) = frame { (pieces.req == Some(7)).then(|| pieces.clone()) } else { None }).await;
    assert_eq!(page.after, 0);
    stands(&page.pieces, "paged");
    node.close().await;
}

// ------------------------------------------- dictation streamed while spoken

impl FeedClient {
    /// Asks `ask` under `req`: its answer, or the reason it was refused.
    async fn answer(&mut self, req: u64, ask: Value) -> Result<FeedFrame, String> {
        let mut frame = json!({ "t": "get", "req": req });
        frame.as_object_mut().unwrap().extend(ask.as_object().expect("an ask's fields").clone());
        self.say(frame).await;
        self.until("the answer", |frame| match frame {
            FeedFrame::Failed(failed) if failed.req == req => Some(Err(failed.reason.clone())),
            FeedFrame::Got(got) if got.req == req => Some(Ok(frame.clone())),
            FeedFrame::DictationResult(got) if got.req == req => Some(Ok(frame.clone())),
            FeedFrame::DictationStatus(got) if got.req == req => Some(Ok(frame.clone())),
            _ => None,
        })
        .await
    }
}

/// `seconds` of a 440 Hz tone as a mic gives it to the app's recorder:
/// 16 kHz, 16-bit, mono, little-endian.
fn tone_pcm(seconds: f64) -> Vec<u8> {
    let n = (16_000.0 * seconds) as usize;
    (0..n).flat_map(|i| ((12_000.0 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 16_000.0).sin()) as i16).to_le_bytes()).collect()
}

fn sha_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A chat audio model on this machine: it answers with what the WAV it was
/// handed holds (its rate, channels, bits, how many bytes of samples and
/// their digest), or 400 for anything but a WAV.
fn chat_audio_model() -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let (mut line, mut length) = (String::new(), 0usize);
                let _ = reader.read_line(&mut line);
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                        break;
                    }
                    if let Some((name, value)) = header.split_once(':') {
                        if name.trim().eq_ignore_ascii_case("content-length") {
                            length = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let part = body["messages"].as_array().into_iter().flatten().filter_map(|m| m["content"].as_array()).flatten().find(|p| p["type"] == "input_audio").cloned();
                let said = part.filter(|p| p["input_audio"]["format"] == "wav").and_then(|p| pill_hub::pictures::base64_decode(p["input_audio"]["data"].as_str()?).ok()).filter(|wav| wav.len() >= 44 && &wav[0..4] == b"RIFF" && &wav[8..16] == b"WAVEfmt ");
                let (status, answer) = match said {
                    Some(wav) => {
                        let u16_at = |at: usize| u16::from_le_bytes([wav[at], wav[at + 1]]);
                        let u32_at = |at: usize| u32::from_le_bytes([wav[at], wav[at + 1], wav[at + 2], wav[at + 3]]);
                        let text = format!("wav {} {} {} {} {} {}", u32_at(24), u16_at(22), u16_at(34), u32_at(40), wav.len() - 44, sha_hex(&wav[44..]));
                        (200, json!({ "choices": [{ "message": { "content": [{ "type": "text", "text": text }] } }] }))
                    }
                    None => (400, json!({ "error": { "message": "not a WAV" } })),
                };
                let answer = answer.to_string();
                let stream = reader.get_mut();
                let _ = write!(stream, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
                let _ = stream.flush();
            });
        }
    });
    address
}

/// The app streams what the mic hears while the member speaks: over a real
/// line, 25 seconds (past the 18 or so one message carries whole through a
/// pill.link relay) reach the model as the one WAV the hub made of them,
/// with no converter. A recording is kept by its line alone: another line
/// of the same member never adds to it, ends it or calls it off. A piece
/// out of turn drops it. A line that closes takes its recordings with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_streamed_while_the_member_speaks_is_kept_by_its_line_alone_and_goes_with_it() {
    let scratch = Scratch::new("clients-streamed-dictation");
    let model = chat_audio_model();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{model}/v1"), "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": "sk-streamed-0123456789" }));
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let mut phone = FeedClient::dial(&address, &token).await;
    let mut laptop = FeedClient::dial(&address, &token).await;
    let got = |answer: Result<FeedFrame, String>| matches!(&answer, Ok(FeedFrame::Got(got)) if got.rows.is_empty());

    // The hub says it takes them.
    let Ok(FeedFrame::DictationStatus(status)) = phone.answer(1, json!({ "what": "dictation_status" })).await else { panic!("no status") };
    assert!(status.status.streaming_pcm);

    // Begun on the phone. The laptop, the same member's, never reaches it.
    let id = "6a1f0c2e-4b7d-4e59-9a0c-3d2b1e8f7a65";
    assert!(got(phone.answer(2, json!({ "what": "dictation_begin", "id": id, "rate": 16000, "skip_cleanup": true })).await));
    let refused = laptop.answer(3, json!({ "what": "dictation_chunk", "id": id, "seq": 0, "pcm_b64": "AAABAA==" })).await.unwrap_err();
    assert!(refused.contains("no such recording"), "{refused}");
    assert!(laptop.answer(4, json!({ "what": "dictation_end", "id": id })).await.unwrap_err().contains("no such recording"));
    assert!(got(laptop.answer(5, json!({ "what": "dictation_abort", "id": id })).await), "calling off one it does not have is no error");

    // 25 seconds, in half-second pieces, each answered before the next.
    let pcm = tone_pcm(25.0);
    assert!(pcm.len() > 768 * 1024 * 3 / 4, "past what one message carries whole through a relay");
    for (seq, piece) in pcm.chunks(16_000).enumerate() {
        let said = phone.answer(10 + seq as u64, json!({ "what": "dictation_chunk", "id": id, "seq": seq, "pcm_b64": pill_hub::pictures::base64_encode(piece) })).await;
        assert!(got(said.clone()), "piece {seq}: {said:?}");
    }
    let Ok(FeedFrame::DictationResult(heard)) = phone.answer(100, json!({ "what": "dictation_end", "id": id })).await else { panic!("no result") };
    assert!(heard.result.ok, "{:?}", heard.result);
    assert_eq!(heard.result.text, format!("wav 16000 1 16 {} {} {}", pcm.len(), pcm.len(), sha_hex(&pcm)), "the model was handed every sample, as one 16 kHz mono WAV");
    // Ended: gone.
    assert!(phone.answer(101, json!({ "what": "dictation_end", "id": id })).await.unwrap_err().contains("no such recording"));

    // A piece out of turn drops it: the app sends it whole instead.
    assert!(got(phone.answer(102, json!({ "what": "dictation_begin", "id": "gap", "rate": 16000 })).await));
    assert!(got(phone.answer(103, json!({ "what": "dictation_chunk", "id": "gap", "seq": 0, "pcm_b64": "AAABAA==" })).await));
    let gap = phone.answer(104, json!({ "what": "dictation_chunk", "id": "gap", "seq": 2, "pcm_b64": "AAABAA==" })).await.unwrap_err();
    assert!(gap.contains("piece 2") && gap.contains("piece 1 was due"), "{gap}");
    assert!(phone.answer(105, json!({ "what": "dictation_chunk", "id": "gap", "seq": 1, "pcm_b64": "AAABAA==" })).await.unwrap_err().contains("no such recording"));
    // Only 16 kHz; and an id that is not one.
    assert!(phone.answer(106, json!({ "what": "dictation_begin", "id": "rate", "rate": 48000 })).await.unwrap_err().contains("16000 Hz"));
    assert!(phone.answer(107, json!({ "what": "dictation_begin", "id": "not one", "rate": 16000 })).await.is_err());

    // Two at once from one line; sixteen across the hub.
    let mut lines = vec![phone, laptop];
    for _ in 0..6 {
        lines.push(FeedClient::dial(&address, &token).await);
    }
    for (n, line) in lines.iter_mut().enumerate() {
        for k in 0..2 {
            let said = line.answer(200 + k, json!({ "what": "dictation_begin", "id": format!("held-{n}-{k}"), "rate": 16000 })).await;
            assert!(got(said.clone()), "line {n}, recording {k}: {said:?}");
        }
    }
    let third = lines[0].answer(300, json!({ "what": "dictation_begin", "id": "third", "rate": 16000 })).await.unwrap_err();
    assert!(third.contains("at most 2"), "{third}");
    let mut late = FeedClient::dial(&address, &token).await;
    let full = late.answer(301, json!({ "what": "dictation_begin", "id": "late", "rate": 16000 })).await.unwrap_err();
    assert!(full.contains("as many"), "{full}");
    // A line closes: its two go at once, long before they would be left idle.
    drop(lines.pop());
    let deadline = Instant::now() + QUICK;
    let mut req = 400;
    loop {
        req += 1;
        match late.answer(req, json!({ "what": "dictation_begin", "id": "late", "rate": 16000 })).await {
            Ok(frame) => break assert!(got(Ok(frame))),
            Err(why) if why.contains("as many") && Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
            Err(why) => panic!("the closed line's recordings were kept: {why}"),
        }
    }
}
