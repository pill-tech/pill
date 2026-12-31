//! The pill.link relay on a real hub, end to end, with the relay itself
//! (`vendor/pill-link/crates/server`) running in this process on loopback:
//!
//! - off, the hub dials no relay at all, even with a relay's address set;
//! - turned on, it connects with its own Ed25519 key, kept sealed in keys.db;
//! - a pairing link through the relay names the relay, the hub's id and its
//!   key, and a screen pairs, says hello, reads and sends a command over an
//!   end-to-end stream the relay cannot read;
//! - a stream that says nothing is closed after the hub's timeout;
//! - turned off, the hub lets go of the relay;
//! - before the feed welcomes a screen it takes no more than a hello from
//!   it, after as much as over a socket; screens still proving themselves
//!   are capped, and a pairing screen or a secret form that waits for a person
//!   is not one of them; made-up pairing tries lock no real screen out;
//! - a new relay address is a new connection; a move takes the key with the
//!   snapshot and the machine left behind lets go of it, and of the relay;
//! - a hello said inside the end-to-end one is welcomed a round trip sooner,
//!   once; a command there is never taken; a hub that started again, its keys
//!   for that gone, welcomes the screen on the same line;
//! - a relay that goes away, the tries to reach it after and its return are
//!   on the hub's log, with no key, token or address.
//!
//! Run with `cargo test -p pill-hub --test link relay::`.

use crate::common;

use std::time::{Duration, Instant};

use common::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use pill_link_client::{connect_device, connect_device_with, DeviceOptions, EarlyKey, HubKey, PairingLink, SecureStream};
use pill_link_server::{Config, Rate, RunningRelay};
use pill_proto::client::{ByeWhy, ClientFrame, FeedFrame, Welcome};
use pill_proto::WORKSPACE_KEY;
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const QUICK: Duration = Duration::from_secs(15);
/// The hub's timeout for a stream that says nothing, shortened.
const UNAUTH_MS: u64 = 1500;

async fn relay() -> RunningRelay {
    relay_at("127.0.0.1:0".parse().unwrap()).await
}

async fn relay_at(listen: std::net::SocketAddr) -> RunningRelay {
    let config = Config {
        listen,
        ping_interval: Duration::from_secs(1),
        shutdown_grace: Duration::from_secs(2),
        rate_tunnel: Rate::UNLIMITED,
        rate_hub_connect: Rate::UNLIMITED,
        rate_hub_takeover: Rate::UNLIMITED,
        rate_status: Rate::UNLIMITED,
        rate_stream_open: Rate::UNLIMITED,
        // Off by default: a relay serves no cards until it is told where.
        cards_allow_relay_origin: true,
        ..Config::default()
    };
    RunningRelay::start(config).await.expect("the relay starts")
}

/// How many hubs the relay has connected now, from its `/healthz`.
async fn hubs_at(relay: &RunningRelay) -> u64 {
    let mut socket = tokio::net::TcpStream::connect(relay.addr()).await.expect("the relay's port");
    socket.write_all(b"GET /healthz HTTP/1.1\r\nHost: relay\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut answer = Vec::new();
    socket.read_to_end(&mut answer).await.unwrap();
    let answer = String::from_utf8_lossy(&answer);
    let body = answer.split("\r\n\r\n").nth(1).unwrap_or_default();
    let health: Value = serde_json::from_str(body.trim()).unwrap_or_else(|_| panic!("not JSON: {answer}"));
    health["hubs"].as_u64().expect("a count of hubs")
}

fn relay_status(client: &mut Client) -> Value {
    client.get("read", json!({ "name": "places.list" }))["relay_status"].clone()
}

/// Waits until `look` says so, or fails saying `what`.
async fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + QUICK;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn say(stream: &mut SecureStream, frame: Value) {
    let frame: ClientFrame = serde_json::from_value(frame).expect("a client's frame");
    stream.send(&encode(&frame, Packing::default())).await.expect("sent through the relay");
}

/// The next frame from the hub, or None once the stream has ended.
async fn next(stream: &mut SecureStream) -> Option<FeedFrame> {
    match tokio::time::timeout(QUICK, stream.recv()).await.expect("a frame in time") {
        Ok(Some(bytes)) => Some(decode(&bytes, 64 << 20).expect("a feed frame")),
        Ok(None) | Err(_) => None,
    }
}

async fn next_of<T>(stream: &mut SecureStream, what: &str, mut wanted: impl FnMut(&FeedFrame) -> Option<T>) -> T {
    loop {
        let frame = next(stream).await.unwrap_or_else(|| panic!("the stream ended waiting for {what}"));
        if let Some(found) = wanted(&frame) {
            return found;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_pairs_and_works_through_the_relay_only_while_the_owner_keeps_it_on() {
    let relay = relay().await;
    let relay_url = relay.url();
    let scratch = Scratch::new("relay");
    let unauth = UNAUTH_MS.to_string();
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_TAILSCALE_URL", "off"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_RELAY_UNAUTH_MS", &unauth), DEMO_SEATS],
    );
    let mut client = hub.client();

    // The hub made its key once, sealed in keys.db, and in no file of its own.
    assert!(!hub.data.join("relay-identity.key").exists());
    let sealed = sealed_seed(&hub.data.join("keys.db")).expect("the hub's relay key, in keys.db");

    // 1. Off, with the relay's address set: the hub dials nothing.
    client.done("workspace.set_connection", json!({ "relay_url": relay_url }));
    let ws = client.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    let kept = &ws["connection"]["relay"];
    assert_eq!((kept["on"].as_bool(), kept["url"].as_str()), (Some(false), Some(relay_url.as_str())), "{ws}");
    let hub_id = kept["hub_id"].as_str().expect("the hub's id").to_owned();
    let hub_key = kept["hub_key"].as_str().expect("the hub's key").to_owned();
    assert_eq!((hub_id.len(), hub_key.len()), (32, 43));
    assert_eq!(relay_status(&mut client)["state"], "off");
    assert_eq!(client.get("status", json!({}))["relay"]["state"], "off");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(hubs_at(&relay).await, 0, "a hub with the relay off dials no relay");
    assert_eq!(relay_status(&mut client)["state"], "off");

    // 2. On: connected, with its key.
    client.done("workspace.set_connection", json!({ "relay": true }));
    let status = until("the hub to connect to the relay", || Some(relay_status(&mut client)).filter(|s| s["state"] == "connected")).await;
    assert_eq!(status["relay"], relay_url.as_str(), "{status}");
    assert_eq!(status["hub_id"], hub_id.as_str(), "{status}");
    assert!(status["connected_since"].as_i64().is_some(), "{status}");
    assert_eq!(hubs_at(&relay).await, 1);
    // The socket's own status, and a look again, say the same live.
    assert_eq!(client.get("status", json!({}))["relay"], status);
    assert_eq!(client.get("connection_refresh", json!({}))["relay"], status);

    // 3. A link through the relay: the relay's own form, with the hub's
    // Ed25519 key, which the relay never sees.
    let link = client.done("device.pair_link", json!({ "via": "relay" }))["output"].clone();
    let url = link["url"].as_str().unwrap().to_owned();
    let token = link["token"].as_str().unwrap().to_owned();
    assert_eq!(url, format!("{relay_url}/pair/{hub_id}#k={hub_key}&t={token}"));
    assert_eq!(link["hub_key"], hub_key.as_str());
    assert_eq!(link["via"], "relay");
    assert!(token.starts_with("pd_"));
    let parsed = PairingLink::parse(&url).expect("a pairing link the relay's own client reads");
    assert_eq!(parsed.relay, relay_url);
    assert_eq!(parsed.hub_key.to_string(), hub_key);
    assert_eq!(parsed.token.as_deref(), Some(token.as_str()));

    // 4. A screen pairs through an end-to-end stream...
    let mut screen = connect_device(&parsed.relay, &parsed.hub_key).await.expect("a stream to the hub");
    say(&mut screen, json!({ "t": "pair", "token": token, "name": "Pixel 9", "hub_key": hub_key, "os": "Android 17", "client": "Chrome" })).await;
    let waiting = next_of(&mut screen, "pair_waiting", |f| match f {
        FeedFrame::PairWaiting(w) => Some(w.clone()),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await;
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    let paired = next_of(&mut screen, "paired", |f| match f {
        FeedFrame::Paired(p) => Some(p.clone()),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await;
    assert_eq!(paired.hub_key, hub_key, "told back the key its link named");
    assert!(next(&mut screen).await.is_none(), "the pairing stream ends once paired");

    // A link spent is refused through the relay as anywhere.
    let mut again = connect_device(&parsed.relay, &parsed.hub_key).await.unwrap();
    say(&mut again, json!({ "t": "pair", "token": token, "name": "Another", "hub_key": hub_key })).await;
    let refused = next_of(&mut again, "a refusal", |f| match f {
        FeedFrame::Bye(bye) => Some(bye.reason.clone()),
        _ => None,
    })
    .await;
    assert!(refused.contains("expired or was used"), "{refused}");

    // ...then says hello with its own token on a new stream, reads, and
    // sends a command: the feed, unchanged, one frame per message.
    let mut line = connect_device(&parsed.relay, &parsed.hub_key).await.unwrap();
    say(&mut line, json!({ "t": "hello", "token": paired.token })).await;
    let welcome = next_of(&mut line, "a welcome", |f| match f {
        FeedFrame::Welcome(w) => Some(w.clone()),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await;
    assert_eq!(welcome.device.as_deref(), Some(paired.device.as_str()));
    say(&mut line, json!({ "t": "get", "req": 9, "what": "read", "name": "places.list" })).await;
    let read = next_of(&mut line, "the read", |f| match f {
        FeedFrame::ReadGot(got) if got.req == 9 => Some(got.answer.clone()),
        _ => None,
    })
    .await;
    assert_eq!(read["relay_status"]["state"], "connected", "{read}");
    assert!(read["relay_status"]["tunnels"].as_u64().unwrap_or(0) >= 1, "{read}");
    say(&mut line, json!({ "t": "cmd", "id": "relay-c1", "name": "workspace.set_connection", "args": { "prefer_tailnet": false } })).await;
    let done = next_of(&mut line, "the command's answer", |f| match f {
        FeedFrame::Done(done) if done.id == "relay-c1" => Some(done.clone()),
        FeedFrame::Refused(refused) => panic!("refused: {refused:?}"),
        _ => None,
    })
    .await;
    assert!(!done.again);
    let ws = client.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    assert_eq!(ws["connection"]["prefer_tailnet"], false, "{ws}");
    // A wrong token through the relay is refused like anywhere else.
    let mut stranger = connect_device(&parsed.relay, &parsed.hub_key).await.unwrap();
    say(&mut stranger, json!({ "t": "hello", "token": "not-a-token" })).await;
    let bye = next_of(&mut stranger, "a refusal", |f| match f {
        FeedFrame::Bye(bye) => Some(bye.clone()),
        _ => None,
    })
    .await;
    assert!(bye.reason.contains("no paired device"), "{bye:?}");

    // 5. A stream that says nothing is closed after the hub's timeout.
    // Timed from before the handshake: the hub's one deadline covers the
    // handshake and the first frame together.
    let opened = Instant::now();
    let mut silent = connect_device(&parsed.relay, &parsed.hub_key).await.expect("the handshake alone");
    let ended = tokio::time::timeout(Duration::from_secs(10), silent.recv()).await.expect("closed in time");
    assert!(!matches!(ended, Ok(Some(_))), "nothing is sent to a stream that said nothing: {ended:?}");
    let took = opened.elapsed();
    assert!(took >= Duration::from_millis(UNAUTH_MS - 300), "closed after {took:?}, before the timeout");
    assert!(took < Duration::from_millis(UNAUTH_MS + 5000), "closed only after {took:?}");

    // 6. Off: the hub lets go of the relay, and its screens with it.
    client.done("workspace.set_connection", json!({ "relay": false }));
    until("the hub to let go of the relay", || Some(relay_status(&mut client)).filter(|s| s["state"] == "off")).await;
    let mut gone = false;
    for _ in 0..100 {
        if hubs_at(&relay).await == 0 {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(gone, "the relay still has the hub");
    // Whatever was on its way (a health row) may come first; then the end.
    let mut ended = false;
    for _ in 0..50 {
        if next(&mut line).await.is_none() {
            ended = true;
            break;
        }
    }
    assert!(ended, "the screen's stream ends with the hub's connection");
    let refused = connect_device(&parsed.relay, &parsed.hub_key).await.err().expect("no hub to reach");
    assert!(refused.to_string().contains("4004") || refused.to_string().to_lowercase().contains("hub"), "{refused}");
    let off = client.cmd("device.pair_link", json!({ "via": "relay" })).expect_err("off: no link through it");
    assert!(off["error"].as_str().unwrap_or_default().contains("relay is off"), "{off}");

    // The key stays the same across restarts.
    drop(line);
    let mut hub = hub;
    hub.stop();
    hub.start_again();
    assert_eq!(sealed_seed(&hub.data.join("keys.db")).as_ref(), Some(&sealed), "the hub keeps its key");
    let mut client = hub.client();
    let ws = client.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    assert_eq!(ws["connection"]["relay"]["hub_key"], hub_key.as_str());
}

// --- the bounds, the cap, pairing tries, a new address, a move ---------------

/// The hub's relay seed as keys.db keeps it: sealed, never plain.
fn sealed_seed(db: &std::path::Path) -> Option<Vec<u8>> {
    let conn = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    conn.query_row("SELECT value FROM meta WHERE name = 'relay_identity'", [], |row| row.get::<_, Vec<u8>>(0)).ok()
}

/// A hub with the relay on and connected to `relay`, and its relay key.
async fn hub_on(scratch: &Scratch, relay: &RunningRelay, more: &[(&str, &str)]) -> (HubProcess, Client, HubKey) {
    let unauth = UNAUTH_MS.to_string();
    let mut env = vec![("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_TAILSCALE_URL", "off"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_RELAY_UNAUTH_MS", unauth.as_str()), DEMO_SEATS];
    env.extend_from_slice(more);
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.done("workspace.set_connection", json!({ "relay_url": relay.url(), "relay": true }));
    until("the hub to connect to the relay", || Some(relay_status(&mut client)).filter(|s| s["state"] == "connected")).await;
    let ws = client.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    let key = HubKey::parse(ws["connection"]["relay"]["hub_key"].as_str().expect("the hub's key")).unwrap();
    (hub, client, key)
}

/// What the relay answers a browser that opens `path`: its status and page.
async fn opened(relay: &RunningRelay, path: &str) -> (u16, String) {
    let mut socket = tokio::net::TcpStream::connect(relay.addr()).await.expect("the relay's port");
    socket.write_all(format!("GET {path} HTTP/1.1\r\nHost: relay\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    socket.read_to_end(&mut answer).await.unwrap();
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let status = answer.split_whitespace().nth(1).and_then(|status| status.parse().ok()).unwrap_or_else(|| panic!("not HTTP: {answer}"));
    (status, answer)
}

/// #59442 P2-1: a public card made on Redpill is served by nobody once the
/// hub is back on Stable, where nothing is left to list it or take it down;
/// on Redpill again, its link opens as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_public_card_is_served_only_while_the_hub_has_cards_on() {
    use pill_proto::cards::{Card, CardOgMode, CardPayload, CardTemplate, CardVisibility};
    let scratch = Scratch::new("relay-cards-gate");
    let relay = relay().await;
    let (mut hub, mut client, _) = hub_on(&scratch, &relay, &[("PILL_HUB_REDPILL", "1")]).await;
    let hub_id = relay_status(&mut client)["hub_id"].as_str().expect("the hub's id at the relay").to_owned();
    let thread = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
    let card = Card {
        id: pill_proto::CardId::parse("crd_01JD0000000000000000000001").unwrap(),
        token: pill_hub::cards::secret::new_token().unwrap(),
        version: 1,
        project: None,
        thread: Some(thread.clone()),
        created_by: pill_proto::Actor::Thread { thread },
        created_at: 1,
        updated_at: 1,
        payload: CardPayload::Structured { title: "Weight".into(), subtitle: None, summary: None, template: CardTemplate::Stat, data: json!({ "value": 81.4 }), accent: None, action_schema: None, actions: Vec::new() },
        visibility: CardVisibility::PublicLink,
        og_mode: CardOgMode::Rich,
        password_hash: None,
        password_by_member: false,
        password_epoch: 0,
        expires_at: None,
        revoked_at: None,
    };
    let kept = pill_hub::cards::store::Store::open(&hub.data.join("cards")).unwrap();
    kept.put(&card, Some(&[])).unwrap();
    drop(kept);
    let path = format!("/c/{hub_id}/{}", card.token);
    let (status, page) = opened(&relay, &path).await;
    assert!(status == 200 && page.contains("81.4"), "Redpill: {status} {page}");

    for (redpill, served) in [("0", false), ("1", true)] {
        drop(client);
        hub.stop();
        hubs_become(&relay, 0, "the hub to leave").await;
        hub.set_env("PILL_HUB_REDPILL", redpill);
        hub.start_again();
        client = hub.client();
        until("the hub to connect again", || Some(relay_status(&mut client)).filter(|s| s["state"] == "connected")).await;
        let (status, page) = opened(&relay, &path).await;
        assert_eq!(status == 200 && page.contains("81.4"), served, "PILL_HUB_REDPILL={redpill}: {status} {page}");
        assert!(served || !page.contains("Weight"), "nothing of the card is said: {page}");
    }
}

/// A device paired as the owner's, and its token.
fn a_device(client: &mut Client, name: &str) -> (String, String) {
    let token = format!("dt_{name}_{}", now_ms());
    let id = client.created("device.pair", json!({ "name": name, "public_key": pill_hub::keys::digest(&token) }));
    (id, token)
}

/// A stream through the relay that said hello with `token` and was welcomed.
async fn welcomed(relay: &RunningRelay, key: &HubKey, token: &str) -> SecureStream {
    let mut line = connect_device(&relay.url(), key).await.expect("a stream to the hub");
    say(&mut line, json!({ "t": "hello", "token": token })).await;
    next_of(&mut line, "a welcome", |f| match f {
        FeedFrame::Welcome(_) => Some(()),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await;
    line
}

/// How many hubs `relay` has, once it has `want` (or fails).
async fn hubs_become(relay: &RunningRelay, want: u64, what: &str) {
    let end = Instant::now() + QUICK;
    while hubs_at(relay).await != want {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_sends_no_more_than_a_hello_before_its_welcome_and_as_much_as_a_socket_after() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-bounds");
    let (_hub, mut client, key) = hub_on(&scratch, &relay, &[]).await;
    let (_device, token) = a_device(&mut client, "Pixel");

    // Before its welcome: a message past a hello's 1 MiB ends the stream,
    // and nothing of it reaches the feed.
    let mut early = connect_device(&relay.url(), &key).await.unwrap();
    let _ = early.send(&vec![b'x'; (1 << 20) + 1]).await;
    let ended = tokio::time::timeout(QUICK, early.recv()).await.expect("ended in time");
    assert!(!matches!(ended, Ok(Some(_))), "nothing comes back to an oversized first message: {ended:?}");

    // After it: 17 MiB, past the relay client's 16 MiB default, goes
    // through whole, as a dictation of that size does over a socket.
    let mut line = welcomed(&relay, &key, &token).await;
    let pad = "a".repeat(17 << 20);
    let json = format!(r#"{{"t":"ping","n":77,"pad":"{pad}"}}"#);
    let message = pill_sync::codec::pack(json.as_bytes(), Packing { deflate_over: usize::MAX, level: 1 });
    assert!(message.len() > 17 << 20);
    line.send(&message).await.expect("sent through the relay");
    let n = next_of(&mut line, "the pong", |f| match f {
        FeedFrame::Pong(p) if p.n == 77 => Some(p.n),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await;
    assert_eq!(n, 77);
    let status = relay_status(&mut client);
    assert_eq!(status["tunnels"], 1, "only the welcomed screen counts: {status}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn screens_still_proving_themselves_are_capped_and_turned_away_at_once() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-cap");
    let (_hub, mut client, key) = hub_on(&scratch, &relay, &[("PILL_HUB_RELAY_UNAUTH_LIMIT", "2")]).await;
    let (_device, token) = a_device(&mut client, "Pixel");

    // Two streams that say nothing hold both slots...
    let silent: Vec<SecureStream> = vec![connect_device(&relay.url(), &key).await.unwrap(), connect_device(&relay.url(), &key).await.unwrap()];
    // ...so a third is turned away before any handshake, at once.
    let started = Instant::now();
    let refused = connect_device(&relay.url(), &key).await.err().expect("past the cap: turned away");
    assert!(refused.to_string().contains("4029") || refused.to_string().contains("too many"), "{refused}");
    assert!(started.elapsed() < Duration::from_millis(UNAUTH_MS), "turned away at once, not after a timeout");
    assert_eq!(relay_status(&mut client)["tunnels"], 0, "streams not welcomed are not counted");
    // Once they are closed for saying nothing, there is room again, and a
    // welcomed screen gives its slot back.
    drop(silent);
    tokio::time::sleep(Duration::from_millis(UNAUTH_MS + 500)).await;
    let _first = welcomed(&relay, &key, &token).await;
    let _second = welcomed(&relay, &key, &token).await;
    let _third = welcomed(&relay, &key, &token).await;
    let status = relay_status(&mut client);
    assert_eq!(status["tunnels"], 3, "{status}");
}

/// With one slot for screens proving themselves: a secret form that waits for
/// its secret and a pairing screen that waits for the owner's yes hold none, so
/// a device signs in beside both, and each then goes on to its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_form_and_a_pairing_screen_that_wait_keep_no_screen_out_of_the_relay() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-waiting");
    let (_hub, mut client, key) = hub_on(&scratch, &relay, &[("PILL_HUB_RELAY_UNAUTH_LIMIT", "1")]).await;
    let (_device, token) = a_device(&mut client, "Pixel");
    let url = client.done("secret.intake_link", json!({ "name": "AN_API_KEY", "secret_kind": "api_key" }))["output"]["url"].as_str().unwrap().to_owned();
    let secret = url.split("&t=").nth(1).expect("a token in the link").to_owned();
    let link = client.done("device.pair_link", json!({ "via": "relay" }))["output"]["token"].as_str().unwrap().to_owned();
    let answered = |f: &FeedFrame| match f {
        FeedFrame::SecretIntakeReply(reply) => Some(reply.ok),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    };

    let mut form = connect_device(&relay.url(), &key).await.unwrap();
    say(&mut form, json!({ "t": "secret_intake", "op": "get_spec", "token": secret })).await;
    assert!(next_of(&mut form, "the form's spec", answered).await);
    let mut screen = connect_device(&relay.url(), &key).await.expect("the form holds no slot");
    say(&mut screen, json!({ "t": "pair", "token": link, "name": "Pixel 9", "hub_key": key.to_string() })).await;
    let waiting = next_of(&mut screen, "pair_waiting", |f| match f {
        FeedFrame::PairWaiting(w) => Some(w.clone()),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await;
    let _line = welcomed(&relay, &key, &token).await;

    say(&mut form, json!({ "t": "secret_intake", "op": "submit", "token": secret, "payload": "a-value-0123456789" })).await;
    assert!(next_of(&mut form, "the form's answer", answered).await, "kept");
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    next_of(&mut screen, "paired", |f| match f {
        FeedFrame::Paired(_) => Some(()),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn made_up_pairing_tries_through_the_relay_lock_no_real_screen_out() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-tries");
    let (_hub, mut client, key) = hub_on(&scratch, &relay, &[]).await;
    let token = client.done("device.pair_link", json!({ "via": "relay" }))["output"]["token"].as_str().unwrap().to_owned();
    // 35 made-up tokens, each refused as such: never "too many tries".
    for n in 0..35 {
        let mut stream = connect_device(&relay.url(), &key).await.unwrap();
        say(&mut stream, json!({ "t": "pair", "token": format!("pd_madeup{n:04}"), "name": "Mallory" })).await;
        let why = next_of(&mut stream, "a refusal", |f| match f {
            FeedFrame::Bye(bye) => Some(bye.reason.clone()),
            _ => None,
        })
        .await;
        assert!(!why.contains("too many"), "try {n}: {why}");
    }
    // The real link still pairs.
    let mut screen = connect_device(&relay.url(), &key).await.unwrap();
    say(&mut screen, json!({ "t": "pair", "token": token, "name": "Pixel 9", "hub_key": key.to_string() })).await;
    let waiting = next_of(&mut screen, "pair_waiting", |f| match f {
        FeedFrame::PairWaiting(w) => Some(w.clone()),
        FeedFrame::Bye(bye) => panic!("a real screen was locked out: {}", bye.reason),
        _ => None,
    })
    .await;
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    next_of(&mut screen, "paired", |f| match f {
        FeedFrame::Paired(p) => Some(p.clone()),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_relay_address_lets_go_of_the_old_relay_and_connects_to_the_new() {
    let first = relay().await;
    let second = relay().await;
    let scratch = Scratch::new("relay-moved-address");
    let (_hub, mut client, key) = hub_on(&scratch, &first, &[]).await;
    let (_device, token) = a_device(&mut client, "Pixel");
    let mut line = welcomed(&first, &key, &token).await;

    client.done("workspace.set_connection", json!({ "relay_url": second.url() }));
    hubs_become(&first, 0, "the hub letting go of the old relay").await;
    hubs_become(&second, 1, "the hub connecting to the new relay").await;
    let status = until("connected to the new relay", || Some(relay_status(&mut client)).filter(|s| s["state"] == "connected" && s["relay"] == second.url().as_str())).await;
    assert_eq!(status["relay"], second.url().as_str(), "{status}");
    // The screen on the old relay lost its line; one on the new one works.
    let mut ended = false;
    for _ in 0..50 {
        if next(&mut line).await.is_none() {
            ended = true;
            break;
        }
    }
    assert!(ended, "the old relay's screen is let go");
    let _through_new = welcomed(&second, &key, &token).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_takes_the_relay_key_with_the_snapshot_and_the_hub_left_lets_go_of_it() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-move");
    let (hub, mut client, key) = hub_on(&scratch, &relay, &[]).await;
    let (_device, token) = a_device(&mut client, "Pixel");
    let mut line = welcomed(&relay, &key, &token).await;
    let sealed = sealed_seed(&hub.data.join("keys.db")).expect("the relay key, sealed");

    client.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } }));
    let snapshot = scratch.dir.join("snapshot");
    let exported = hub.cli(&["snapshot", "export", snapshot.to_str().unwrap()]);
    assert_eq!(exported["ok"], true, "{exported}");

    // The snapshot's keys.db carries the key, sealed under the hub's master
    // key, and it is this hub's key.
    let carried = sealed_seed(&snapshot.join("keys.db")).expect("the snapshot carries the relay key");
    assert_eq!(carried, sealed);
    let kek = pill_hub::keys::kek::resolve(&hub.data, false).expect("the hub's master key");
    let seed: [u8; 32] = kek.open(&carried, pill_hub::keys::seal::RELAY_IDENTITY_AAD).expect("it opens").try_into().unwrap();
    assert_eq!(pill_link_client::HubIdentity::from_secret_bytes(&seed).hub_key(), key);
    // The machine left behind has let go of it, and of the relay and its screens.
    assert_eq!(sealed_seed(&hub.data.join("keys.db")), None, "the demoted hub keeps no relay key");
    hubs_become(&relay, 0, "the demoted hub letting go of the relay").await;
    let mut ended = false;
    for _ in 0..50 {
        if next(&mut line).await.is_none() {
            ended = true;
            break;
        }
    }
    assert!(ended, "the demoted hub's screens are let go");
    assert_eq!(relay_status(&mut client)["state"], "off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_and_on_again_quickly_the_hub_still_connects_anew() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-toggle");
    let (_hub, mut client, _key) = hub_on(&scratch, &relay, &[]).await;
    let before = relay_status(&mut client)["connected_since"].as_i64().unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    // Off and on within the hub's 100 ms coalescing of record changes.
    client.done("workspace.set_connection", json!({ "relay": false }));
    client.done("workspace.set_connection", json!({ "relay": true }));
    let status = until("a fresh connection", || Some(relay_status(&mut client)).filter(|s| s["state"] == "connected" && s["connected_since"].as_i64().is_some_and(|t| t > before))).await;
    assert!(status["connected_since"].as_i64().unwrap() > before, "{status}");
}

/// The relay gone, then back: the hub's log says why its connection ended,
/// the tries that failed after and that it was reached again, and never the
/// relay's address, the hub's id or key, or a pairing token.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_relay_that_goes_away_is_said_on_the_hubs_log_with_no_secret() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-gone-log");
    let (_hub, mut client, key) = hub_on(&scratch, &relay, &[]).await;
    let (_device, token) = a_device(&mut client, "Pixel");
    let _line = welcomed(&relay, &key, &token).await;
    let hub_id = relay_status(&mut client)["hub_id"].as_str().expect("the hub's id at the relay").to_owned();
    let listen = relay.addr();
    let addr = listen.to_string();
    relay.shutdown().await.expect("the relay stops");
    let log = scratch.dir.join("hub.log");
    let said = |opens: &str| -> Vec<String> { std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|l| l.starts_with(opens)).map(str::to_owned).collect() };
    const ENDED: &str = "pill-hub: the relay connection ended: ";
    const UNREACHED: &str = "pill-hub: the relay was not reached: ";
    const AGAIN: &str = "pill-hub: the relay was reached again: ";
    let unreached = until("two tries that failed on the log", || Some(said(UNREACHED)).filter(|lines| lines.len() >= 2)).await;
    let ended = said(ENDED);
    assert_eq!(ended.len(), 1, "one connection, ended once: {ended:?}");
    for field in ["code=", " reason=\"", " uptime_ms=", " replaced_streak=0"] {
        assert!(ended[0].contains(field), "{field}: {}", ended[0]);
    }
    assert_eq!(said(AGAIN), [""; 0], "not back yet");
    let _relay = relay_at(listen).await;
    let again = until("the relay reached again on the log", || Some(said(AGAIN)).filter(|lines| !lines.is_empty())).await;
    assert_eq!(again.len(), 1, "said once: {again:?}");
    let failed: usize = again[0].split(' ').find_map(|f| f.strip_prefix("failed_tries=")).expect("how many tries failed").parse().unwrap();
    assert!(failed >= unreached.len() && again[0].contains(" outage_ms="), "{}", again[0]);
    for line in ended.iter().chain(&unreached).chain(&again) {
        for secret in [hub_id.as_str(), &key.to_string(), &token, &addr] {
            assert!(!line.contains(secret), "{line}");
        }
    }
    for (n, line) in unreached.iter().enumerate() {
        assert!(line.contains("error=\"") && line.contains(" backoff_ms=") && line.ends_with(&format!(" tries={}", n + 1)), "{line}");
    }
}

fn packed(frame: &Value) -> Vec<u8> {
    encode(&serde_json::from_value::<ClientFrame>(frame.clone()).unwrap(), Packing::default()).to_vec()
}

/// The hub's welcome on `line`.
async fn welcome_on(line: &mut SecureStream) -> Welcome {
    next_of(line, "a welcome", |f| match f {
        FeedFrame::Welcome(welcome) => Some(welcome.clone()),
        FeedFrame::Bye(bye) => panic!("refused: {}", bye.reason),
        _ => None,
    })
    .await
}

/// The key a welcome gave to say the next hello to.
fn key_of(welcome: &Welcome) -> EarlyKey {
    let said = welcome.relay_early_key.as_ref().expect("a key for early frames");
    let bytes = |text: &str| URL_SAFE_NO_PAD.decode(text).unwrap();
    EarlyKey { id: bytes(&said.id).try_into().unwrap(), key: bytes(&said.key).try_into().unwrap(), ttl_ms: said.ttl_ms }
}

/// A stream whose end-to-end hello says `frames`, sealed to `to`.
async fn said_early(relay: &RunningRelay, key: &HubKey, to: EarlyKey, frames: &[Value]) -> SecureStream {
    let options = DeviceOptions { early: frames.iter().map(packed).collect(), early_key: Some(to), carry_hello: true, ..DeviceOptions::default() };
    connect_device_with(&relay.url(), key, options).await.expect("a stream to the hub")
}

async fn answers(line: &mut SecureStream, n: u64) {
    say(line, json!({ "t": "ping", "n": n })).await;
    next_of(line, "the pong", |f| matches!(f, FeedFrame::Pong(p) if p.n == n).then_some(())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hello_said_early_is_welcomed_and_nothing_that_acts_is_taken_there() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-early");
    let (_hub, mut client, key) = hub_on(&scratch, &relay, &[]).await;
    let (device, token) = a_device(&mut client, "Pixel");
    let hello = json!({ "t": "hello", "token": token });

    // A device from before all this, or on its first line: as ever, and given the key for its next.
    let mut first = connect_device(&relay.url(), &key).await.unwrap();
    say(&mut first, hello.clone()).await;
    let to = key_of(&welcome_on(&mut first).await);
    assert!(to.ttl_ms > 12 * 60 * 60 * 1_000 && to.ttl_ms <= 24 * 60 * 60 * 1_000, "{}", to.ttl_ms);

    let mut line = said_early(&relay, &key, to, &[hello.clone(), json!({ "t": "pace", "low_bandwidth": false })]).await;
    assert!(line.early_taken());
    assert_eq!(key_of(&welcome_on(&mut line).await).id, to.id, "the same key for as long as it is handed out");
    // Both streams go on as any other.
    answers(&mut line, 5).await;
    answers(&mut first, 6).await;

    // A command, a pairing or anything but a hello first: the stream ends, and the feed never heard of it.
    let ping = json!({ "t": "ping", "n": 1 });
    let pair = json!({ "t": "pair", "token": "pd_x", "name": "Mallory" });
    let prove = json!({ "t": "device_prove" });
    let cmd = json!({ "t": "cmd", "id": "relay-early-1", "name": "workspace.set_connection", "args": { "relay": false } });
    for frames in [vec![hello.clone(), cmd.clone()], vec![hello.clone(), ping], vec![hello.clone(), hello.clone()], vec![pair], vec![prove], vec![cmd]] {
        let mut line = said_early(&relay, &key, to, &frames).await;
        assert!(line.early_taken(), "{frames:?}");
        assert!(next(&mut line).await.is_none(), "{frames:?}");
    }
    assert_eq!(relay_status(&mut client)["state"], "connected");

    // A device whose clock is far off is not read early, and is welcomed all the same.
    let options = DeviceOptions { early: vec![packed(&hello)], early_key: Some(to), now_ms: Some(1), ..DeviceOptions::default() };
    let mut line = connect_device_with(&relay.url(), &key, options).await.unwrap();
    assert!(!line.early_taken());
    welcome_on(&mut line).await;

    // One whose access is gone hears so, with threads to open said behind its hello.
    client.done("device.revoke", json!({ "device": device }));
    let open = json!({ "t": "open", "thread": "thr_01JD0000000000000000000001", "have": 0 });
    for _ in 0..8 {
        let mut frames = vec![hello.clone()];
        frames.resize(16, open.clone());
        let mut line = said_early(&relay, &key, to, &frames).await;
        assert!(line.early_taken());
        assert!(matches!(next(&mut line).await, Some(FeedFrame::Bye(bye)) if bye.why == ByeWhy::Token));
        assert!(next(&mut line).await.is_none());
    }
}

/// The hub starts again: the keys it had were in its memory alone. A screen that says its hello to one of them, in the
/// upgrade, is welcomed on that very line, and given a key of the new process.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hello_said_to_a_key_the_hub_lost_is_welcomed_on_the_same_line() {
    let relay = relay().await;
    let scratch = Scratch::new("relay-early-lost");
    let (mut hub, mut client, key) = hub_on(&scratch, &relay, &[]).await;
    let (_device, token) = a_device(&mut client, "Pixel");
    let hello = json!({ "t": "hello", "token": token });
    let mut first = connect_device(&relay.url(), &key).await.unwrap();
    say(&mut first, hello.clone()).await;
    let old = key_of(&welcome_on(&mut first).await);

    drop(client);
    hub.stop();
    hubs_become(&relay, 0, "the hub to leave").await;
    hub.start_again();
    let mut client = hub.client();
    until("the hub to connect again", || Some(relay_status(&mut client)).filter(|s| s["state"] == "connected")).await;

    let mut line = said_early(&relay, &key, old, std::slice::from_ref(&hello)).await;
    assert!(!line.early_taken());
    let new = key_of(&welcome_on(&mut line).await);
    assert_ne!((new.id, new.key), (old.id, old.key));
    answers(&mut line, 7).await;
    let mut line = said_early(&relay, &key, new, &[hello]).await;
    assert!(line.early_taken());
    welcome_on(&mut line).await;
}
