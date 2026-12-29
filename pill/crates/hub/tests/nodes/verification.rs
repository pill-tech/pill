//! An account Google wants verified, with a stand-in node: its one-time
//! address goes to the owner's screens that have the thread open and no
//! other, again to one that opens the thread while it stands, and is over
//! with a turn that completes or a new sign-in. Never one of an account that
//! may be leased, nor one that is not Google's, nor on a hub that offers no
//! card for it; and it is written nowhere.
//!
//! Run with `cargo test -p pill-hub --test nodes verification::`.

use crate::common;

use std::path::Path;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{ClientFrame, FeedFrame};
use pill_proto::verification::{VerificationRequired, VerificationRequiredFrame, VERIFICATION_TTL_MS};
use pill_proto::wire::{HubFrame, NodeFrame, TurnOutcome};
use pill_proto::ThreadId;
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(20);
/// The hub told to offer the card the address is opened from.
const OFFERED: (&str, &str) = ("PILL_HUB_FEATURES", "antigravity_verification");
const CLIENTS: (&str, &str) = ("PILL_HUB_CLIENTS", "127.0.0.1:0");
/// What only the address's query holds.
const TOKEN: &str = "AKeyQ-one-time-token";

type Line = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

struct Screen {
    line: Line,
}

impl Screen {
    async fn dial(address: &str, token: &str) -> Screen {
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut screen = Screen { line };
        screen.say(json!({ "t": "hello", "token": token })).await;
        screen
    }

    async fn say(&mut self, frame: Value) {
        let frame: ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        self.line.send(Message::Binary(encode(&frame, Packing::default()).to_vec())).await.expect("the frame is sent");
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&FeedFrame) -> Option<T>) -> T {
        loop {
            match tokio::time::timeout(QUICK, self.line.next()).await.unwrap_or_else(|_| panic!("{what} in time")).expect("the line stays open") {
                Ok(Message::Binary(bytes)) => {
                    if let Some(found) = wanted(&decode(&bytes, 64 << 20).expect("a frame of the feed's")) {
                        return found;
                    }
                }
                Ok(Message::Close(_)) | Err(_) => panic!("the line closed while waiting for {what}"),
                Ok(_) => {}
            }
        }
    }

    async fn open(&mut self, thread: &ThreadId) {
        self.say(json!({ "t": "open", "thread": thread, "have": 0 })).await;
        self.until("the thread's pieces", |frame| matches!(frame, FeedFrame::Pieces(p) if &p.thread == thread && p.live).then_some(())).await;
    }

    /// Sends a command as the member, and waits until it is done.
    async fn does(&mut self, id: &str, name: &str, args: Value) {
        self.say(json!({ "t": "cmd", "id": id, "name": name, "args": args })).await;
        self.until(name, |frame| match frame {
            FeedFrame::Done(done) if done.id == id => Some(()),
            FeedFrame::Refused(refused) if refused.id == id => panic!("`{name}` was refused: {}", refused.reason),
            _ => None,
        })
        .await;
    }

    async fn asked(&mut self) -> VerificationRequired {
        self.until("the verification", |frame| match frame {
            FeedFrame::VerificationRequired(required) => Some(required.clone()),
            _ => None,
        })
        .await
    }

    async fn over(&mut self) -> ThreadId {
        self.until("its end", |frame| match frame {
            FeedFrame::VerificationCleared(over) => Some(over.thread.clone()),
            _ => None,
        })
        .await
    }

    /// Nothing of a verification came before the answer to this ping: what
    /// the hub had to say of one was said by then.
    async fn told_nothing(&mut self, n: u64) {
        self.say(json!({ "t": "ping", "n": n })).await;
        self.until("the pong", |frame| match frame {
            FeedFrame::VerificationRequired(_) | FeedFrame::VerificationCleared(_) => panic!("told: {frame:?}"),
            FeedFrame::Pong(pong) if pong.n == n => Some(()),
            _ => None,
        })
        .await;
    }
}

fn asks(thread: &ThreadId, url: &str) -> NodeFrame {
    NodeFrame::VerificationRequired(VerificationRequiredFrame {
        thread: thread.clone(),
        harness: "antigravity".into(),
        reason: "Your current account is not eligible for Antigravity. Verify your account to continue.".into(),
        verification_url: url.into(),
        credentials_cleared: true,
    })
}

fn link() -> String {
    format!("https://accounts.google.com/v3/signin/continue?plt={TOKEN}&continue=https://developers.google.com/x")
}

/// No file under `dir` (the record, the transcripts, the keys, the log)
/// holds the address's token.
fn assert_written_nowhere(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            assert_written_nowhere(&path);
        } else if kind.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            assert!(!bytes.windows(TOKEN.len()).any(|at| at == TOKEN.as_bytes()), "{} holds the token", path.display());
        }
    }
}

/// Google's Cloud Code, as far as a pasted sign-in asks it.
async fn google() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 16384];
                let _ = socket.read(&mut buf).await;
                let answer = json!({ "cloudaicompanionProject": "a-project", "currentTier": { "id": "free-tier" } }).to_string();
                let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).await;
            });
        }
    });
    url
}

async fn begins(client: &mut Client, node: &mut StandIn, title: &str) -> ThreadId {
    let thread = client.created("thread.create", json!({ "title": title, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Begin" }));
    let turn = tokio::time::timeout(QUICK, node.until("a turn", |frame| match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }))
    .await
    .expect("a turn in time");
    let id = thread_id(&thread);
    assert_eq!(turn.thread, id);
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.until("its first piece, acknowledged", |frame| acked(frame, &id, 1)).await;
    id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_to_verify_is_told_to_the_threads_screens_alone_and_written_nowhere() {
    let scratch = Scratch::new("verification");
    let google_url = google().await;
    let providers = scratch.dir.join("hub").join("providers");
    std::fs::create_dir_all(&providers).unwrap();
    let mut descriptor: Value = serde_json::from_str(include_str!("../../../../providers/google-antigravity.json")).unwrap();
    descriptor["address"] = json!(google_url);
    descriptor["control_address"] = json!(google_url);
    descriptor["oauth"]["userinfo_url"] = json!(format!("{google_url}/userinfo"));
    std::fs::write(providers.join("google-antigravity.json"), descriptor.to_string()).unwrap();

    let hub = HubProcess::start(&scratch.dir, &[CLIENTS, OFFERED]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let (other_id, other_key) = hub.pair("Mac mini");
    let (mut mac, _) = StandIn::welcomed(&hub.address(), &mac_id, &mac_key).await;
    let a = begins(&mut client, &mut mac, "Asks Google").await;
    let b = begins(&mut client, &mut mac, "Something else").await;
    let (mut other, _) = StandIn::welcomed(&hub.address(), &other_id, &other_key).await;

    // Before the phone is paired: the command line adds none after.
    client.done("account.add", json!({ "name": "Antigravity", "kind": "sign_in", "provider": "google-antigravity", "format": "", "address": "", "models": { "gemini-x": "" } }));
    let paired = hub.cli(&["device", "A phone"]);
    let token = paired["token"].as_str().unwrap().to_owned();
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let mut on_a = Screen::dial(&address, &token).await;
    let mut on_b = Screen::dial(&address, &token).await;
    on_a.open(&a).await;
    on_b.open(&b).await;

    // Another node's word of a thread it does not run, and addresses that
    // are none to offer: dropped. The first that is told is the good one.
    other.send(&asks(&a, &link().replace("signin", "forged"))).await;
    for bad in ["http://accounts.google.com/x", "https://sites.google.com/view/phish?next=https://accounts.google.com/", "https://evilgoogle.com/x", "https://google.com.evil.com/x", "https://me@accounts.google.com/x", "https://accounts.google.com/o/oauth2/v2/auth?plt=x", "https://accounts.google.com/v3/signin/continue?plt=x&continue=https://sites.google.com/view/phish"] {
        mac.send(&asks(&a, bad)).await;
    }
    mac.send(&asks(&a, &link())).await;
    let told = on_a.asked().await;
    assert_eq!((&told.thread, told.verification_url.as_str(), told.credentials_cleared), (&a, link().as_str(), true));
    let left = told.expires_at - now_ms();
    assert!(left > 0 && left <= VERIFICATION_TTL_MS, "{left}");
    on_b.told_nothing(1).await;

    // A page loaded again, and one that opens the thread only now, have it.
    drop(on_a);
    let mut again = Screen::dial(&address, &token).await;
    again.told_nothing(2).await;
    again.open(&a).await;
    assert_eq!(again.asked().await, told);
    on_b.say(json!({ "t": "open", "thread": a, "have": 0 })).await;
    assert_eq!(on_b.asked().await, told);

    // A turn that fails again leaves it; one that completes is its end.
    mac.send(&NodeFrame::Entry(mark_piece(&a, 2, ended(TurnOutcome::Failed)))).await;
    mac.send(&NodeFrame::Entry(mark_piece(&a, 3, started()))).await;
    mac.until("its third piece, acknowledged", |frame| acked(frame, &a, 3)).await;
    again.told_nothing(3).await;
    mac.send(&NodeFrame::Entry(mark_piece(&a, 4, ended(TurnOutcome::Completed)))).await;
    assert_eq!(again.over().await, a);
    assert_eq!(on_b.over().await, a);
    let mut late = Screen::dial(&address, &token).await;
    late.open(&a).await;
    late.told_nothing(4).await;

    // Antigravity signed in again is the end of every one.
    mac.send(&asks(&b, &link())).await;
    assert_eq!(on_b.asked().await.thread, b);
    for (id, name, args) in [("s1", "account.sign_in", json!({ "account": "Antigravity" })), ("s2", "account.finish_sign_in", json!({ "account": "Antigravity", "pasted": "a-google-token" }))] {
        late.does(id, name, args).await;
    }
    assert_eq!(on_b.over().await, b);

    assert!(!client.list(b.as_str()).iter().any(|piece| serde_json::to_string(piece).unwrap().contains(TOKEN)));
    assert_written_nowhere(&scratch.dir);
}

/// Where Antigravity runs on accounts leased from a pool, no screen is ever
/// told the address, though the node said it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_leased_accounts_address_is_dropped_by_the_hub_too() {
    // Never asked: no turn here is Antigravity's.
    told_to_nobody("verification-leased", &[CLIENTS, OFFERED, ("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL", "http://127.0.0.1:9")]).await;
}

/// Nor on a hub that offers no card to open it from, told to leave it out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_offers_no_card_tells_no_address() {
    told_to_nobody("verification-off", &[CLIENTS, ("PILL_HUB_FEATURES", "-antigravity_verification")]).await;
}

const BEA: &str = "mem_01JD00000000000000000000BE";

/// It signs whoever opens it in to the owner's account: a member who is not
/// the owner is told neither as it comes nor as they open the thread, though
/// they see the thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_owner_is_told_the_address() {
    let scratch = Scratch::new("verification-owner");
    // Two people's devices are paired by the local key.
    let mut hub = HubProcess::start(&scratch.dir, &[CLIENTS, OFFERED, DEMO_SEATS]);
    hub.stop();
    // A second member, no owner: written into the record's file, as no
    // command of today makes one.
    {
        let conn = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
        let (body, rev, created): (String, i64, i64) = conn.query_row("SELECT body, rev, created_rev FROM r_member WHERE id = ?1", [&hub.owner], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        let mut row: Value = serde_json::from_str(&body).unwrap();
        row["id"] = json!(BEA);
        row["name"] = json!("Bea");
        row["role"] = json!("member");
        conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, ?2, ?3, 0, ?4, 0)", rusqlite::params![BEA, rev, created, row.to_string()]).unwrap();
    }
    hub.start_again();
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let (mut mac, _) = StandIn::welcomed(&hub.address(), &mac_id, &mac_key).await;
    let a = begins(&mut client, &mut mac, "Asks Google").await;
    let key = std::fs::read_to_string(hub.data.join("local.key")).unwrap();
    let mut bea = Client::connect(&hub.socket(), json!({ "kind": "member", "member": BEA, "key": key.trim() }));
    for (by, name, token) in [(&mut client, "A phone", "the-owners-token"), (&mut bea, "Bea's phone", "beas-token")] {
        by.created("device.pair", json!({ "name": name, "public_key": pill_hub::keys::digest(token) }));
    }
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let mut owners = Screen::dial(&address, "the-owners-token").await;
    let mut beas = Screen::dial(&address, "beas-token").await;
    owners.open(&a).await;
    beas.open(&a).await;
    mac.send(&asks(&a, &link())).await;
    assert_eq!(owners.asked().await.thread, a);
    beas.told_nothing(1).await;
    // Nor as she opens it again while it stands, as the owner is.
    let mut again = Screen::dial(&address, "beas-token").await;
    again.open(&a).await;
    again.told_nothing(2).await;
    let mut back = Screen::dial(&address, "the-owners-token").await;
    back.open(&a).await;
    assert_eq!(back.asked().await.thread, a);
    assert_written_nowhere(&scratch.dir);
}

/// A node says a thread's account must be verified, on a hub started with
/// `env`: the thread's screen hears nothing of it, then or as it opens the
/// thread again.
async fn told_to_nobody(name: &str, env: &[(&str, &str)]) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let (mut mac, _) = StandIn::welcomed(&hub.address(), &mac_id, &mac_key).await;
    let a = begins(&mut client, &mut mac, "Asks Google").await;
    let paired = hub.cli(&["device", "A phone"]);
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let mut on_a = Screen::dial(&address, paired["token"].as_str().unwrap()).await;
    on_a.open(&a).await;
    mac.send(&asks(&a, &link())).await;
    // Taken in order on its line: once the piece after it is acknowledged,
    // the frame before was looked at.
    mac.send(&NodeFrame::Entry(mark_piece(&a, 2, ended(TurnOutcome::Failed)))).await;
    mac.until("the piece after it, acknowledged", |frame| acked(frame, &a, 2)).await;
    on_a.told_nothing(1).await;
    on_a.say(json!({ "t": "close", "thread": a })).await;
    on_a.open(&a).await;
    on_a.told_nothing(2).await;
    assert_written_nowhere(&scratch.dir);
}
