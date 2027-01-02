//! Places on a real hub (spec 18, `docs/places.md`): a machine joins with a
//! token, once; a screen pairs with a link over the feed, once; the hub
//! finds Tailscale; a sandbox plugin is described, paged, stopped and
//! checked for conformance; and the hub moves to a new machine, leaving
//! the old one demoted.
//!
//! Run with `cargo test -p pill-hub --test nodes places::`.

use crate::common;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{ByeWhy, ClientFrame, FeedFrame};
use pill_proto::wire::{Carries, Hello, HubFrame, NodeFrame, WIRE_VERSION};
use pill_proto::{IdGen, NodeId, WORKSPACE_KEY};
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(15);
const TAILNET: &str = "https://studio.tail1234.ts.net";

fn workspace(client: &mut Client) -> Value {
    client.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone()
}

fn refusal(answer: &Value) -> String {
    answer["error"].as_str().unwrap_or_default().to_owned()
}

/// Where a machine that joins says it keeps its threads' folders.
const JOINED_THREADS: &str = "/srv/pill-node/threads";

/// A machine dials with a join token: welcomed, or the reason it was not.
async fn join(address: &str, token: &str, machine: &str, os: &str) -> Result<NodeId, String> {
    let node: NodeId = IdGen::new().id(now_ms());
    dial(address, &node, |hello| {
        hello.join = Some(token.to_owned());
        hello.machine = Some(machine.to_owned());
        hello.os = Some(os.to_owned());
        hello.threads_dir = Some(JOINED_THREADS.to_owned());
    })
    .await
    .map(|()| node)
}

/// `node` dials with the key it always has, its hello saying nothing of its
/// machine but what `says` adds: welcomed, or the reason it was not.
async fn dial(address: &str, node: &NodeId, says: impl FnOnce(&mut Hello)) -> Result<(), String> {
    let (mut socket, _) = tokio_tungstenite::connect_async(address).await.expect("the hub's port");
    let key = format!("{}{}", "k".repeat(24), node.as_str().chars().rev().take(16).collect::<String>());
    let mut hello = Hello {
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
        wire: WIRE_VERSION,
        min_version: None,
        max_version: None,
        features: Vec::new(),
        node: node.clone(),
        key,
        engine: "stand-in".into(),
        version: "0".into(),
        carries: Carries::default(),
        live: None,
        sends_bodies: false,
        join: None,
        machine: None,
        os: None,
    };
    says(&mut hello);
    // A hub that cuts a hello short may close before all of it is written.
    let hello = serde_json::to_string(&NodeFrame::Hello(hello)).unwrap();
    socket.send(Message::Text(hello)).await.map_err(|err| err.to_string())?;
    loop {
        match tokio::time::timeout(QUICK, socket.next()).await.expect("an answer to the hello") {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<HubFrame>(&text) {
                Ok(HubFrame::Welcome(_)) => return Ok(()),
                other => panic!("the first frame is not a welcome: {other:?}"),
            },
            Some(Ok(Message::Close(frame))) => return Err(frame.map(|f| f.reason.to_string()).unwrap_or_default()),
            Some(Ok(_)) => continue,
            Some(Err(err)) => return Err(err.to_string()),
            None => return Err(String::new()),
        }
    }
}

/// Waits until the node's row says `wanted` of where it keeps its threads'
/// folders.
async fn threads_dir_said(client: &mut Client, node: &NodeId, wanted: Option<&str>) {
    let deadline = tokio::time::Instant::now() + QUICK;
    loop {
        let row = client.get("row", json!({ "kind": "node", "id": node }))["row"].clone();
        if row["threads_dir"].as_str() == wanted {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "its threads' folder never became {wanted:?}: {row}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// Waits until the node's row says `wanted` of its home folder.
async fn home_said(client: &mut Client, node: &NodeId, wanted: Option<&str>) {
    let deadline = tokio::time::Instant::now() + QUICK;
    loop {
        let row = client.get("row", json!({ "kind": "node", "id": node }))["row"].clone();
        if row["id"] == json!(node) && row["home"].as_str() == wanted {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "its home never became {wanted:?}: {row}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// Where a node keeps its threads' folders is what its last hello said: one
/// that comes back saying nothing of its machine, or a folder not taken,
/// has none, and what else its row says stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_back_with_no_threads_folder_no_longer_has_the_one_it_said() {
    let scratch = Scratch::new("places-threads-dir");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TAILSCALE_URL", TAILNET), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let token = client.done("node.join_token", json!({}))["output"]["token"].as_str().expect("the token").to_owned();
    let node = join(&hub.address(), &token, "Studio", "Ubuntu 24.04").await.expect("it joins");
    threads_dir_said(&mut client, &node, Some(JOINED_THREADS)).await;
    for not_taken in [None, Some("/tmp/threads"), Some("/private/var/lib/threads")] {
        dial(&hub.address(), &node, |hello| hello.threads_dir = not_taken.map(str::to_owned)).await.expect("welcomed");
        threads_dir_said(&mut client, &node, None).await;
        assert_eq!(client.get("row", json!({ "kind": "node", "id": node }))["row"]["os"], "Ubuntu 24.04");
        dial(&hub.address(), &node, |hello| hello.threads_dir = Some(JOINED_THREADS.to_owned())).await.expect("welcomed");
        threads_dir_said(&mut client, &node, Some(JOINED_THREADS)).await;
    }
}

/// A node's home folder goes on its row as its last hello said it, and is
/// told with what the machine has (`memory.detect`): a folder under it is
/// one source, from `~/` or written whole. One that comes back saying none,
/// as an older node does, has none, and its sources are told by their paths.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nodes_home_is_what_it_last_said_and_its_folders_are_told_by_it() {
    let scratch = Scratch::new("places-home");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TAILSCALE_URL", TAILNET), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let token = client.done("node.join_token", json!({}))["output"]["token"].as_str().expect("the token").to_owned();
    let node = join(&hub.address(), &token, "Studio", "macOS 27").await.expect("it joins");
    let detected = |client: &mut Client| {
        let answer = client.ask(json!({ "do": "read", "name": "memory.detect", "args": {} }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["machines"][0].clone()
    };
    let add = |path: &str| json!({ "node": node, "path": path, "name": "Sessions", "format": { "kind": "open" } });
    home_said(&mut client, &node, None).await;
    assert!(detected(&mut client).get("home").is_none());

    dial(&hub.address(), &node, |hello| hello.home = Some("/Users/ana/".into())).await.expect("welcomed");
    home_said(&mut client, &node, Some("/Users/ana")).await;
    assert_eq!(detected(&mut client)["home"], "/Users/ana");
    client.done("source.add", add("~/sessions"));
    let refused = client.cmd("source.add", add("/Users/ana/sessions")).expect_err("it is there already");
    assert!(refused.to_string().contains("exists"), "{refused}");
    client.done("source.add", add("/Users/sam/sessions"));

    // One not taken, and none at all.
    for none in [Some("/"), None] {
        dial(&hub.address(), &node, |hello| hello.home = none.map(str::to_owned)).await.expect("welcomed");
        home_said(&mut client, &node, None).await;
        assert!(detected(&mut client).get("home").is_none());
        dial(&hub.address(), &node, |hello| hello.home = Some("/Users/ana".into())).await.expect("welcomed");
        home_said(&mut client, &node, Some("/Users/ana")).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_joins_with_a_token_once_and_a_multi_machine_token_until_it_is_revoked() {
    let scratch = Scratch::new("places-join");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TAILSCALE_URL", TAILNET), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();

    // Single use, 15 minutes, by default: the token is in the first answer
    // alone, with the commands to run on the machine.
    let made = client.done("node.join_token", json!({}));
    let out = &made["output"];
    assert_eq!(out["kind"], "enrollment", "{made}");
    let token = out["token"].as_str().expect("the token, once").to_owned();
    assert!(token.starts_with("pj_"), "{token}");
    let join_line = out["join"].as_str().unwrap();
    assert!(join_line.starts_with(&format!("printf '%s' '{token}' | pill-node join --join-stdin --hub ws://studio.tail1234.ts.net:")), "{join_line}");
    let install = out["install"].as_str().unwrap();
    assert!(install.contains("pill.dev/install.sh") && install.ends_with("| bash -s -- --cli-only") && !install.contains("--verify") && !install.contains("| sh"), "{made}");
    let lasts = out["expires_at"].as_i64().unwrap() - now_ms();
    assert!((14 * 60_000..=15 * 60_000).contains(&lasts), "{lasts}");
    // The record keeps the digest, never the token.
    let ws = workspace(&mut client);
    assert!(!ws.to_string().contains(&token), "the token is kept nowhere");

    let joined = join(&hub.address(), &token, "Studio", "Ubuntu 24.04").await.expect("the first machine joins");
    let node = client.get("row", json!({ "kind": "node", "id": joined }))["row"].clone();
    assert_eq!((node["name"].as_str(), node["os"].as_str(), node["state"].as_str()), (Some("Studio"), Some("Ubuntu 24.04"), Some("running")));
    // Where it keeps its threads' folders goes on its row as it said it.
    threads_dir_said(&mut client, &joined, Some(JOINED_THREADS)).await;
    let again = join(&hub.address(), &token, "Laptop", "macOS 27").await.expect_err("a second machine is refused");
    assert!(again.contains("used already"), "{again}");

    // Several machines, 1 hour, at most 2: the third is refused; revoked,
    // none more.
    let multi = client.done("node.join_token", json!({ "multi": true, "expires": "1h", "max_uses": 2 }))["output"].clone();
    let shared = multi["token"].as_str().unwrap().to_owned();
    assert!(shared.starts_with("pm_"));
    join(&hub.address(), &shared, "Worker 1", "Ubuntu 24.04").await.expect("one");
    join(&hub.address(), &shared, "Worker 2", "Ubuntu 24.04").await.expect("two");
    let third = join(&hub.address(), &shared, "Worker 3", "Ubuntu 24.04").await.expect_err("past its cap");
    assert!(third.contains("as many times as it allows"), "{third}");
    let open = client.done("node.join_token", json!({ "multi": true, "expires": "24h" }))["output"].clone();
    client.done("token.revoke", json!({ "enrollment": open["enrollment"] }));
    let revoked = join(&hub.address(), open["token"].as_str().unwrap(), "Worker 4", "Ubuntu 24.04").await.expect_err("revoked");
    assert!(revoked.contains("revoked"), "{revoked}");

    // Paused, a node takes no new turn; the read says so.
    client.done("node.pause", json!({ "node": joined }));
    let places = client.get("read", json!({ "name": "places.list" }));
    let row = places["machines"].as_array().unwrap().iter().find(|m| m["id"] == joined.as_str()).cloned().unwrap();
    assert_eq!(row["state"], "paused");
    assert_eq!(places["hub_host"]["os"].as_str().map(|os| !os.is_empty()), Some(true), "{places}");
}

/// Join attempts are counted in memory before the record is written: past
/// ten a minute from one address, a token that lets nothing in is told to
/// wait. One that does is never kept out by them (SEC-3A H-3): made-up ones,
/// from there or from everywhere, were a way to keep every machine from
/// joining. What a joining machine says of itself is cut to 128 characters.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_attempts_are_limited_and_what_a_machine_says_is_cut_short() {
    let scratch = Scratch::new("places-join-limit");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TAILSCALE_URL", TAILNET), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let multi = client.done("node.join_token", json!({ "multi": true, "expires": "1h" }))["output"].clone();
    let shared = multi["token"].as_str().unwrap().to_owned();

    let joined = join(&hub.address(), &shared, &format!("  {}", "N".repeat(300)), &"o".repeat(500)).await.expect("a machine with a long name joins");
    let node = client.get("row", json!({ "kind": "node", "id": joined }))["row"].clone();
    assert_eq!(node["name"].as_str().map(|n| n.chars().count()), Some(128), "{node}");
    assert_eq!(node["os"].as_str().map(|o| o.chars().count()), Some(128), "{node}");

    for n in 0..10 {
        let wrong = join(&hub.address(), "pm_not-a-token", "Guess", "Linux").await.expect_err("a wrong token");
        assert!(!wrong.contains("too many join attempts"), "attempt {n} was limited: {wrong}");
    }
    let limited = join(&hub.address(), "pm_not-one-either", "Guess", "Linux").await.expect_err("past the limit");
    assert!(limited.contains("too many join attempts"), "{limited}");
    join(&hub.address(), &shared, "Eleventh", "Linux").await.expect("a good token is counted apart");
    // One revoked lets nothing in, and is counted with the rest.
    client.done("token.revoke", json!({ "enrollment": multi["enrollment"] }));
    let limited = join(&hub.address(), &shared, "Twelfth", "Linux").await.expect_err("revoked");
    assert!(limited.contains("too many join attempts"), "{limited}");
}

/// SEC-3A H-3: what the nodes' address takes before it knows who sends it: a
/// hello, never a node's frame's worth of bytes, and nothing from a page.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stranger_is_read_no_further_than_a_hello_and_a_page_is_no_node() {
    let scratch = Scratch::new("places-pre-auth");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TAILSCALE_URL", TAILNET), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let token = client.done("node.join_token", json!({}))["output"]["token"].as_str().unwrap().to_owned();
    // A machine with a great deal to say of itself: hundreds of turns, jobs
    // and skills. Its hello is let in, joining and dialled again.
    let much = |hello: &mut Hello| {
        let mut ids = IdGen::new();
        let mut at = 1_900_000_000_000;
        let mut next = || {
            at += 1;
            at
        };
        hello.live = Some((0..300).map(|n| pill_proto::wire::LiveTurn { thread: ids.id(next()), turn: Some(format!("msg_{n:026}")), running: true }).collect());
        hello.jobs = (0..200).map(|_| ids.id(next())).collect();
        hello.carries.skills = (0..300).map(|n| format!("a-skill-with-a-long-name-{n}")).collect();
    };
    let node: NodeId = IdGen::new().id(now_ms());
    dial(&hub.address(), &node, |hello| {
        hello.join = Some(token);
        hello.machine = Some("Studio".into());
        much(hello);
        let bytes = serde_json::to_string(&hello).unwrap().len();
        assert!((40 << 10..64 << 10).contains(&bytes), "the premise: large, and a hello: {bytes}");
    })
    .await
    .expect("a large hello joins");
    dial(&hub.address(), &node, much).await.expect("and is welcomed again");

    // Past a hello, a connection is cut, whoever it says it is.
    let stranger: NodeId = IdGen::new().id(now_ms());
    let cut = dial(&hub.address(), &stranger, |hello| hello.machine = Some("N".repeat(1 << 20))).await.expect_err("too large");
    assert!(!cut.contains("not paired"), "never read as a hello: {cut}");
    // Nor is one whose frame only says it is large held to be sent the rest.
    let mut raw = tokio_tungstenite::connect_async(hub.address()).await.unwrap().0;
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let io = match raw.get_mut() {
            tokio_tungstenite::MaybeTlsStream::Plain(io) => io,
            _ => unreachable!(),
        };
        // A masked text frame of 15 MiB, under the most a frame may be.
        io.write_all(&[0x81, 0xff, 0, 0, 0, 0, 0, 0xf0, 0, 0, 0, 0, 0, 0]).await.unwrap();
        let piece = vec![b' '; 32 << 10];
        let mut sent = 0usize;
        while sent < 15 << 20 && io.write_all(&piece).await.is_ok() {
            sent += piece.len();
        }
        let mut rest = Vec::new();
        let ended = tokio::time::timeout(QUICK, io.read_to_end(&mut rest)).await;
        assert!(ended.is_ok(), "the connection was still open after {sent} bytes");
    }

    // A page in a browser is no node, whatever its site: not the hub's own.
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    for origin in ["https://evil.example", "https://app.pill.link", "http://127.0.0.1", "null"] {
        let mut request = hub.address().into_client_request().unwrap();
        request.headers_mut().insert("origin", origin.parse().unwrap());
        match tokio_tungstenite::connect_async(request).await {
            Err(tokio_tungstenite::tungstenite::Error::Http(refused)) => assert_eq!(refused.status(), 403, "{origin}"),
            other => panic!("a page at {origin} was not refused: {:?}", other.map(|_| ())),
        }
    }
}

/// SEC-3A H-3: a page of another site opens no line to the hub, the app's own
/// does; and connections that never say who they are hold no more than their
/// places, let go of as they end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screens_line_is_opened_by_the_apps_pages_alone_and_strangers_are_bounded() {
    use tokio::io::AsyncReadExt;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let scratch = Scratch::new("places-origins");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_TAILSCALE_URL", TAILNET)]);
    let mut client = hub.client();
    let address = client.get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();
    // Before a device is paired: from then on it is one's to change.
    client.done("workspace.set_connection", json!({ "custom": "https://hub.example.com" }));
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let open = |origin: Option<&str>, path: &str| {
        let mut request = format!("ws://{address}{path}").into_client_request().unwrap();
        if let Some(origin) = origin {
            request.headers_mut().insert("origin", origin.parse().unwrap());
        }
        tokio_tungstenite::connect_async(request)
    };
    let own = format!("http://{address}");
    for origin in [None, Some("capacitor://localhost"), Some("tauri://localhost"), Some("https://app.pill.link"), Some(TAILNET), Some("https://hub.example.com"), Some(own.as_str())] {
        let (line, _) = open(origin, "/").await.unwrap_or_else(|err| panic!("{origin:?}: {err}"));
        let mut feed = Feed { line };
        feed.say(json!({ "t": "hello", "token": token })).await;
        feed.until("a welcome", |f| matches!(f, FeedFrame::Welcome(_)).then_some(())).await;
    }
    for origin in ["https://evil.example", "https://hub.example.com.evil.example", "null"] {
        for path in ["/", "/e2e"] {
            match open(Some(origin), path).await {
                Err(tokio_tungstenite::tungstenite::Error::Http(refused)) => assert_eq!(refused.status(), 403, "{origin} {path}"),
                other => panic!("a page at {origin} was let in at {path}: {:?}", other.map(|_| ())),
            }
        }
    }

    // Connections that say nothing: as many as there are places, and the next
    // is closed at once.
    let mut silent = Vec::new();
    for _ in 0..pill_hub::knocks::SCREENS.here {
        silent.push(tokio::net::TcpStream::connect(&address).await.unwrap());
    }
    let mut over = tokio::net::TcpStream::connect(&address).await.unwrap();
    let read = tokio::time::timeout(Duration::from_secs(5), over.read(&mut [0u8; 1])).await.expect("closed, not kept waiting");
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
    // Past their grace, they keep nobody out: a screen signs in while they
    // are all still there, and the hub says how it is.
    tokio::time::sleep(pill_hub::knocks::GRACE + Duration::from_millis(200)).await;
    let (line, _) = open(None, "/").await.expect("the oldest gave way");
    let mut feed = Feed { line };
    feed.say(json!({ "t": "hello", "token": token })).await;
    feed.until("a welcome", |f| matches!(f, FeedFrame::Welcome(_)).then_some(())).await;
    let mut health = tokio::net::TcpStream::connect(&address).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut health, b"GET /healthz HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").await.unwrap();
    let mut said = String::new();
    tokio::time::timeout(QUICK, health.read_to_string(&mut said)).await.expect("answered").unwrap();
    assert!(said.starts_with("HTTP/1.1 200"), "{said}");
    // Gone, their places are free, and a screen signs in.
    drop(silent);
    let deadline = tokio::time::Instant::now() + QUICK;
    loop {
        if let Ok((line, _)) = open(None, "/").await {
            let mut feed = Feed { line };
            feed.say(json!({ "t": "hello", "token": token })).await;
            feed.until("a welcome", |f| matches!(f, FeedFrame::Welcome(_)).then_some(())).await;
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "the places were never let go of");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// SEC-3A H-3: made-up pairing links past an address's bound never keep a real
/// one from there out (one address is every screen behind a proxy).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn made_up_pairing_links_never_keep_a_real_one_out() {
    let scratch = Scratch::new("places-pair-flood");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let address = client.get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();
    let link = client.done("device.pair_link", json!({}))["output"].clone();
    let (token, key) = (link["token"].as_str().unwrap(), link["hub_key"].as_str().unwrap());
    let mut shut = false;
    for n in 0..40 {
        shut = pair_at_once(&address, &format!("pd_{n:0>36}"), key, "Junk").await.expect_err("no such link").contains("too many pairing tries");
    }
    assert!(shut, "the premise: this address is past its bound");
    let (mut feed, waiting) = Feed::show(&address, token, key).await.expect("the real link waits for its yes");
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    feed.answer().await.expect("paired");
}

/// As little of a client as the test needs, on the feed.
struct Feed {
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
}

impl Feed {
    async fn dial(address: &str) -> Feed {
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        Feed { line }
    }

    async fn say(&mut self, frame: Value) {
        let frame: ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        self.line.send(Message::Binary(encode(&frame, Packing::default()).to_vec())).await.expect("sent");
    }

    async fn next(&mut self) -> Option<FeedFrame> {
        loop {
            match tokio::time::timeout(QUICK, self.line.next()).await.expect("a frame in time")? {
                Ok(Message::Binary(bytes)) => return Some(decode(&bytes, 64 << 20).expect("a feed frame")),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => continue,
            }
        }
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&FeedFrame) -> Option<T>) -> T {
        loop {
            let frame = self.next().await.unwrap_or_else(|| panic!("the line closed waiting for {what}"));
            if let Some(found) = wanted(&frame) {
                return found;
            }
        }
    }

    /// Shows a link's token, on a line of its own: told it waits for an
    /// approval (the line stays open), or why not.
    async fn show(address: &str, token: &str, hub_key: &str) -> Result<(Feed, pill_proto::client::PairWaiting), String> {
        let mut feed = Feed::dial(address).await;
        feed.say(json!({ "t": "pair", "token": token, "name": "Pixel 9", "hub_key": hub_key, "os": "Android 17", "client": "Chrome" })).await;
        match feed.next().await {
            Some(FeedFrame::PairWaiting(waiting)) => Ok((feed, waiting)),
            Some(FeedFrame::Bye(bye)) => Err(bye.reason),
            other => panic!("not an answer to pairing: {other:?}"),
        }
    }

    /// The answer after the wait: paired, or why not.
    async fn answer(&mut self) -> Result<pill_proto::client::Paired, String> {
        match self.next().await {
            Some(FeedFrame::Paired(paired)) => Ok(paired),
            Some(FeedFrame::Bye(bye)) => Err(bye.reason),
            other => panic!("not an answer to pairing: {other:?}"),
        }
    }

    /// Pairs with a link's token, approved by `client`, the member who made
    /// the link.
    async fn pair(address: &str, token: &str, hub_key: &str, client: &mut Client) -> Result<pill_proto::client::Paired, String> {
        let (mut feed, waiting) = Feed::show(address, token, hub_key).await?;
        client.done("device.approve_pairing", json!({ "request": waiting.request }));
        feed.answer().await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pairing_link_goes_over_the_tailnet_and_pairs_one_screen_once() {
    let scratch = Scratch::new("places-pair");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_TAILSCALE_URL", TAILNET), ("PILL_HUB_LOCAL_NODE", "off"), DEMO_SEATS]);
    let mut client = hub.client();
    let address = client.get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();

    // What the hub found of its machine and of Tailscale.
    let ws = workspace(&mut client);
    assert_eq!(ws["connection"]["tailscale"]["found"], TAILNET, "{ws}");
    assert!(ws["connection"]["local"].as_str().unwrap().starts_with("http://127.0.0.1:"));
    assert!(!ws["hub_host"]["name"].as_str().unwrap_or_default().is_empty(), "{ws}");

    let link = client.done("device.pair_link", json!({}))["output"].clone();
    let url = link["url"].as_str().unwrap();
    let key = link["hub_key"].as_str().unwrap();
    let token = link["token"].as_str().unwrap();
    assert_eq!(url, format!("{TAILNET}/#k={key}&t={token}"));
    assert!(key.starts_with("hpk_") && token.starts_with("pd_"));

    // A link named for another hub is refused before it is spent.
    let elsewhere = Feed::pair(&address, token, "hpk_another", &mut client).await.expect_err("another hub's key");
    assert!(elsewhere.contains("another hub"), "{elsewhere}");
    let paired = Feed::pair(&address, token, key, &mut client).await.expect("the screen pairs");
    assert_eq!(paired.hub_key, key);
    let spent = Feed::pair(&address, token, key, &mut client).await.expect_err("a second screen is refused");
    assert!(spent.contains("expired or was used"), "{spent}");

    // The device says hello with its own token, and is told which it is.
    let mut feed = Feed::dial(&address).await;
    feed.say(json!({ "t": "hello", "token": paired.token })).await;
    let welcome = feed.until("a welcome", |f| match f {
        FeedFrame::Welcome(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(welcome.device.as_deref(), Some(paired.device.as_str()));
    // And which hub this is: the key its link named, which `/pill.json`
    // says to any origin too.
    assert_eq!(welcome.hub_key.as_deref(), Some(key), "the welcome says the hub's key");
    let (head, body) = plain_get(&address, "/pill.json").await;
    assert!(head.contains("access-control-allow-origin: *"), "{head}");
    let said: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(said["url"], "/", "{said}");
    assert_eq!(said["hub_key"], key, "{said}");
    assert!(said.get("relay_hub_key").is_none(), "no relay key while the relay is off: {said}");
    assert!(!body.contains(token) && !body.contains(&paired.token), "never a token: {body}");
    let (head, _) = plain_get(&address, "/healthz").await;
    assert!(head.contains("access-control-allow-origin: *"), "{head}");
    // Listening on loopback alone: no way in over the local network, and
    // the line that opens one.
    let ws = workspace(&mut client);
    assert!(ws["connection"]["lan"].get("found").is_none(), "{ws}");
    assert!(ws["connection"]["lan"]["setup"].as_str().is_some_and(|s| s.contains("PILL_HUB_CLIENTS=0.0.0.0:")), "{ws}");
    // The reads, over the feed.
    feed.say(json!({ "t": "get", "req": 7, "what": "read", "name": "places.list" })).await;
    let got = feed.until("the read", |f| match f {
        FeedFrame::ReadGot(got) if got.req == 7 => Some(got.answer.clone()),
        _ => None,
    })
    .await;
    assert_eq!(got["connection"]["tailscale"]["found"], TAILNET);

    // With Tailscale off, a link goes to this machine's address alone.
    client.done("workspace.set_connection", json!({ "tailscale": false }));
    let local = client.done("device.pair_link", json!({}))["output"].clone();
    assert!(local["url"].as_str().unwrap().starts_with("http://127.0.0.1:"), "{local}");
    // The relay is there to turn on, with the hub's key, and is off.
    let ws = workspace(&mut client);
    assert_eq!(ws["connection"]["relay"]["on"], false, "{ws}");
    assert_eq!(ws["connection"]["relay"]["available"], true, "{ws}");
    assert_eq!(ws["connection"]["relay"]["hub_key"].as_str().map(str::len), Some(43), "{ws}");
    let off = client.cmd("device.pair_link", json!({ "via": "relay" })).expect_err("the relay is off");
    assert!(refusal(&off).contains("relay is off"), "{off}");
}

/// A stand-in `tailscale` in `dir`, signed out and serving nothing: its
/// folder, and a PATH with it first. It says what `status.json` and
/// `serve.json` there hold, once it has run the shell lines in `broken`, if
/// any, as `$1` is asked.
#[cfg(unix)]
fn stand_in_tailscale(dir: &std::path::Path) -> (std::path::PathBuf, String) {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("status.json"), json!({ "BackendState": "NeedsLogin" }).to_string()).unwrap();
    std::fs::write(bin.join("serve.json"), "{}").unwrap();
    let program = bin.join("tailscale");
    let script = format!("#!/bin/sh\n[ ! -f '{0}/broken' ] || . '{0}/broken'\ncase \"$1\" in\n  status) cat '{0}/status.json' ;;\n  serve) cat '{0}/serve.json' ;;\nesac\n", bin.display());
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    (bin, path)
}

/// A Tailscale that hangs or fails says nothing of how it is: the refresh is
/// refused, and the address that worked is kept, with the links made over
/// it. One that answers that it is not running is believed.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tailscale_that_does_not_answer_never_drops_the_address_that_worked() {
    let scratch = Scratch::new("places-refresh-silent");
    let (bin, path) = stand_in_tailscale(&scratch.dir);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PATH", &path)]);
    let mut client = hub.client();
    let address = client.get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();
    let proxy = format!("http://{address}");
    std::fs::write(bin.join("status.json"), json!({ "BackendState": "Running", "Self": { "DNSName": "studio.tail1234.ts.net." } }).to_string()).unwrap();
    std::fs::write(bin.join("serve.json"), json!({ "TCP": { "443": { "HTTPS": true } }, "Web": { "studio.tail1234.ts.net:443": { "Handlers": { "/": { "Proxy": proxy } } } } }).to_string()).unwrap();
    let good = client.get("connection_refresh", json!({}))["connection"].clone();
    assert_eq!(good["tailscale"]["found"], TAILNET, "{good}");
    let revision = client.get("status", json!({}))["revision"].clone();

    for broken in ["[ \"$1\" != status ] || exit 1", "[ \"$1\" != serve ] || exit 1", "[ \"$1\" != status ] || exec sleep 60", "[ \"$1\" != serve ] || exec sleep 60"] {
        std::fs::write(bin.join("broken"), format!("{broken}\n")).unwrap();
        let refused = client.try_get("connection_refresh", json!({})).expect_err(broken);
        assert!(refused["error"].as_str().unwrap().contains("did not answer"), "{broken}: {refused}");
        assert_eq!(workspace(&mut client)["connection"], good, "{broken}");
        assert_eq!(client.get("status", json!({}))["revision"], revision, "{broken}: something was written");
        let said = hub.cli(&["refresh-connection"]);
        assert_eq!(said["ok"], false, "{broken}: {said}");
    }
    let link = client.done("device.pair_link", json!({ "via": "tailscale" }))["output"].clone();
    assert!(link["url"].as_str().unwrap().starts_with(TAILNET), "{link}");

    // Answering again; then it says it was stopped.
    std::fs::remove_file(bin.join("broken")).unwrap();
    assert_eq!(client.get("connection_refresh", json!({}))["connection"], good);
    std::fs::write(bin.join("status.json"), json!({ "BackendState": "Stopped" }).to_string()).unwrap();
    let stopped = client.get("connection_refresh", json!({}));
    assert!(stopped["connection"]["tailscale"]["found"].is_null(), "{stopped}");
}

/// Tailscale set up while the hub runs is found when it is asked to look
/// again, with no restart: by the socket's `connection_refresh` and by
/// `pill-hub refresh-connection`. It is a member's to ask, and one that
/// finds nothing new writes nothing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tailnet_set_up_while_the_hub_runs_is_found_with_no_restart() {
    let scratch = Scratch::new("places-refresh");
    let (bin, path) = stand_in_tailscale(&scratch.dir);
    let says = |file: &str, what: &Value| std::fs::write(bin.join(file), what.to_string()).unwrap();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PATH", &path)]);
    let mut client = hub.client();
    let status = client.get("status", json!({}));
    let address = status["clients_address"].as_str().unwrap().to_owned();
    let port: u16 = address.rsplit_once(':').unwrap().1.parse().unwrap();
    let host = workspace(&mut client)["hub_host"].clone();

    // Signed out: nothing to use and no line to run.
    let looked = client.get("connection_refresh", json!({}));
    assert_eq!(looked["clients_address"], address.as_str(), "{looked}");
    assert_eq!(looked["relay"], status["relay"], "{looked}");
    assert_eq!(looked["relay"]["state"], "off", "{looked}");
    assert_eq!(looked["connection"], workspace(&mut client)["connection"], "{looked}");
    let tailscale = &looked["connection"]["tailscale"];
    assert!(tailscale["found"].is_null() && tailscale["setup"].is_null(), "{looked}");

    // Signed in, and serving nothing: the line that serves the hub.
    says("status.json", &json!({ "BackendState": "Running", "Self": { "DNSName": "studio.tail1234.ts.net." } }));
    assert!(workspace(&mut client)["connection"]["tailscale"]["setup"].is_null(), "not known until it is asked to look");
    let looked = client.get("connection_refresh", json!({}));
    assert_eq!(looked["connection"]["tailscale"]["setup"], format!("tailscale serve --bg http://127.0.0.1:{port}"), "{looked}");

    // Served: its address, from the command line this time, and the next
    // link goes over it.
    says("serve.json", &json!({ "TCP": { "443": { "HTTPS": true } }, "Web": { "studio.tail1234.ts.net:443": { "Handlers": { "/": { "Proxy": format!("http://127.0.0.1:{port}") } } } } }));
    let looked = hub.cli(&["refresh-connection"]);
    assert_eq!(looked["ok"], true, "{looked}");
    let tailscale = &looked["result"]["connection"]["tailscale"];
    assert!(tailscale["found"] == TAILNET && tailscale["setup"].is_null(), "{looked}");
    let link = client.done("device.pair_link", json!({}))["output"].clone();
    assert!(link["url"].as_str().unwrap().starts_with(TAILNET), "{link}");

    // Nothing new, several at once: nothing written, the machine as it was.
    let revision = client.get("status", json!({}))["revision"].clone();
    let asked: Vec<_> = (0..4)
        .map(|_| {
            let mut client = hub.client();
            std::thread::spawn(move || client.get("connection_refresh", json!({})))
        })
        .collect();
    for one in asked {
        assert_eq!(one.join().unwrap()["connection"]["tailscale"]["found"], TAILNET);
    }
    assert_eq!(client.get("status", json!({}))["revision"], revision);
    assert_eq!(workspace(&mut client)["hub_host"], host);

    // No longer served: said so.
    says("serve.json", &json!({}));
    assert!(client.get("connection_refresh", json!({}))["connection"]["tailscale"]["found"].is_null());

    // A member's alone.
    let key = std::fs::read_to_string(hub.data.join("local.key")).unwrap();
    let mut outside = Client::connect(&hub.socket(), json!({ "kind": "outside", "name": "A script", "key": key.trim() }));
    let refused = outside.try_get("connection_refresh", json!({})).expect_err("an outside caller");
    assert!(refused["error"].as_str().unwrap().contains("a member's to do"), "{refused}");
}

/// A plain `GET` on the clients' address: its head (lower case) and body.
async fn plain_get(address: &str, path: &str) -> (String, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let host = address.trim_start_matches("ws://").trim_start_matches("http://").trim_end_matches('/');
    let mut stream = tokio::net::TcpStream::connect(host).await.expect("the clients' address");
    stream.write_all(format!("GET {path} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\nconnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut all = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut all)).await.expect("answered in time").unwrap();
    let text = String::from_utf8_lossy(&all).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").expect("a head");
    (head.to_ascii_lowercase(), body.to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_local_network_is_a_way_in_the_owner_can_turn_off() {
    let scratch = Scratch::new("places-lan");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LAN_URL", "http://192.168.1.20:7420/"), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let ws = workspace(&mut client);
    assert_eq!(ws["connection"]["lan"]["found"], "http://192.168.1.20:7420", "{ws}");
    assert_eq!(ws["connection"]["lan"]["on"], true, "{ws}");
    // Plain http: never a way a pairing link goes.
    let refused = client.cmd("device.pair_link", json!({ "via": "lan" })).expect_err("never over the local network");
    assert!(refusal(&refused).contains("in the clear"), "{refused}");
    client.done("workspace.set_connection", json!({ "lan": false }));
    assert_eq!(workspace(&mut client)["connection"]["lan"]["on"], false);
    client.done("workspace.set_connection", json!({ "lan": true }));
    assert_eq!(workspace(&mut client)["connection"]["lan"]["on"], true);
}

fn request_state(client: &mut Client, request: &str) -> String {
    let ws = workspace(client);
    let found = ws["pairing_requests"].as_array().and_then(|all| all.iter().find(|r| r["id"] == request).cloned());
    found.map(|r| r["state"].as_str().unwrap_or_default().to_owned()).unwrap_or_default()
}

/// A screen that shows a good link waits, told so, while the members see
/// it; the member who made the link approves it, or a member denies it, or
/// nobody answers in time, or the screen goes away. Only an approval pairs
/// it, and every other end revokes the link.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pairing_screen_waits_for_a_member_to_approve_or_deny_it() {
    let scratch = Scratch::new("places-approve");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_TAILSCALE_URL", TAILNET), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_PAIRING_WAIT_MS", "4000"), DEMO_SEATS],
    );
    let mut client = hub.client();
    let address = client.get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();
    let mint = |client: &mut Client| {
        let link = client.done("device.pair_link", json!({}))["output"].clone();
        (link["token"].as_str().unwrap().to_owned(), link["hub_key"].as_str().unwrap().to_owned(), link["enrollment"].as_str().unwrap().to_owned())
    };
    let devices = |client: &mut Client| client.get("rows", json!({ "kind": "device" })).as_array().map(|a| a.len()).unwrap_or(0);
    let before = devices(&mut client);

    // Approve: the members see who waits; approved, it is paired with its
    // system and client, and says hello with its own token.
    let (token, key, _) = mint(&mut client);
    let (mut screen, waiting) = Feed::show(&address, &token, &key).await.expect("the link is good");
    assert!(waiting.expires_at > now_ms() && waiting.expires_at <= now_ms() + 4_500, "{waiting:?}");
    let ws = workspace(&mut client);
    let asked = ws["pairing_requests"].as_array().unwrap().iter().find(|r| r["id"] == waiting.request.as_str()).cloned().expect("the request, on the workspace row");
    assert_eq!((asked["name"].as_str(), asked["os"].as_str(), asked["client"].as_str(), asked["state"].as_str()), (Some("Pixel 9"), Some("Android 17"), Some("Chrome"), Some("waiting")));
    // A second screen with the same link, while the first waits: refused.
    let again = Feed::show(&address, &token, &key).await.err().expect("held for the first screen");
    assert!(again.contains("expired or was used"), "{again}");
    assert_eq!(devices(&mut client), before, "nothing paired before the approval");
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    let paired = screen.answer().await.expect("approved");
    let mut feed = Feed::dial(&address).await;
    feed.say(json!({ "t": "hello", "token": paired.token })).await;
    let welcome = feed.until("a welcome", |f| match f {
        FeedFrame::Welcome(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(welcome.device.as_deref(), Some(paired.device.as_str()));
    let row = client.get("row", json!({ "kind": "device", "id": paired.device.as_str() }))["row"].clone();
    assert_eq!((row["os"].as_str(), row["client"].as_str()), (Some("Android 17"), Some("Chrome")), "{row}");

    // Deny: told so, not paired, and the link is revoked.
    let (token, key, enrollment) = mint(&mut client);
    let (mut screen, waiting) = Feed::show(&address, &token, &key).await.expect("the link is good");
    client.done("device.deny_pairing", json!({ "request": waiting.request }));
    let denied = screen.answer().await.expect_err("denied");
    assert!(denied.contains("denied"), "{denied}");
    let ws = workspace(&mut client);
    assert_eq!(ws["enrollments"].as_array().unwrap().iter().find(|e| e["id"] == enrollment.as_str()).unwrap()["revoked"], true);
    assert_eq!(request_state(&mut client, waiting.request.as_str()), "denied");
    let spent = Feed::show(&address, &token, &key).await.err().expect("a denied link is spent");
    assert!(spent.contains("expired or was used"), "{spent}");

    // Nobody answers in time (4 s here): told so, the request ends.
    let (token, key, _) = mint(&mut client);
    let (mut screen, waiting) = Feed::show(&address, &token, &key).await.expect("the link is good");
    let late = screen.answer().await.expect_err("not answered");
    assert!(late.contains("in time"), "{late}");
    assert_eq!(request_state(&mut client, waiting.request.as_str()), "ended");
    let refused = client.cmd("device.approve_pairing", json!({ "request": waiting.request })).expect_err("too late");
    assert!(refusal(&refused).contains("ended"), "{refused}");

    // The screen goes away: the request ends at once, so nobody lets in a
    // screen that is gone.
    let (token, key, _) = mint(&mut client);
    let (screen, waiting) = Feed::show(&address, &token, &key).await.expect("the link is good");
    drop(screen);
    wait("the request to end", QUICK, || (request_state(&mut client, waiting.request.as_str()) == "ended").then_some(()));
    assert_eq!(devices(&mut client), before + 1, "only the approved screen is paired");

    // Pair tries are counted before anything is written: a burst on one
    // token is turned away.
    let mut told = Vec::new();
    for _ in 0..7 {
        let mut feed = Feed::dial(&address).await;
        feed.say(json!({ "t": "pair", "token": "pd_not-a-token", "name": "x" })).await;
        if let Some(FeedFrame::Bye(bye)) = feed.next().await {
            told.push(bye.reason);
        }
    }
    assert!(told.iter().any(|t| t.contains("too many")), "{told:?}");
}

/// A sandbox plugin on the Pill Sandbox Plugin API: 23 sandboxes in pages
/// of 10, owning threads and projects, stop and kill logged, nothing else.
#[cfg(unix)]
const PLUGIN: &str = r#"#!/bin/sh
log="$0.log"
case "$1" in
  describe) echo '{"api":1,"name":"Home Boxes","secrets":["HOME_BOX_TOKEN"],"fields":{"active_count":true,"live_sandboxes":true,"owning_thread":true,"age":true,"stop_action":true}}' ;;
  count) echo '{"active":23}' ;;
  list)
    from=0
    [ "$2" = "--cursor" ] && from=$3
    to=$((from + 10)); [ $to -gt 23 ] && to=23
    out=''; i=$from
    while [ $i -lt $to ]; do
      i=$((i + 1))
      p=alpha; [ $((i % 2)) -eq 0 ] && p=beta
      item="{\"id\":\"sb-$i\",\"thread\":\"thr-$i\",\"project\":\"$p\",\"up_s\":$((i * 60)),\"cpu\":4}"
      if [ -z "$out" ]; then out="$item"; else out="$out,$item"; fi
    done
    if [ $to -lt 23 ]; then next="\"$to\""; else next=null; fi
    echo "{\"sandboxes\":[$out],\"next\":$next}" ;;
  stop) [ "$2" = "--" ] || exit 9; echo "stop $3" >>"$log"; echo "{\"id\":\"$3\",\"state\":\"stopped\"}" ;;
  kill) [ "$2" = "--" ] || exit 9; echo "kill $3" >>"$log"; echo "{\"id\":\"$3\",\"state\":\"stopped\"}" ;;
  create) echo '{"id":"sb-new","state":"starting"}' ;;
  status) echo "{\"id\":\"$3\",\"state\":\"running\"}" ;;
  sync) echo '{"bytes":0}' ;;
  destroy) echo "destroy $3" >>"$log"; echo "{\"id\":\"$3\",\"state\":\"destroyed\"}" ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

#[cfg(unix)]
fn script(dir: &std::path::Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

/// `plugin test --live` never makes a sandbox it was not asked to: a
/// conforming plugin with no terminal to ask at and no `--yes` is not run
/// live (and says it conforms, though it exits failing); one that fails
/// conformance is never handed the account, `--yes` or not. Neither's
/// `create` is ever called. With `--yes`, the conforming one is run live:
/// its `create` is called and its whole lifecycle passes.
#[cfg(unix)]
#[test]
fn plugin_test_live_makes_nothing_without_yes_or_once_conformance_fails() {
    let scratch = Scratch::new("places-plugin-live");
    // Its create marks that it ran; its exec runs the command it is given
    // (`exec -- <id> <command...>`), so the lifecycle can pass in full.
    let good_text = PLUGIN
        .replace("  create) echo", "  create) : >\"$0.created\"; echo")
        .replace("  status) echo", "  exec) shift 3; exec \"$@\" ;;\n  status) echo");
    assert_ne!(good_text, PLUGIN, "its create marks that it ran");
    assert!(good_text.contains("  exec) shift 3;"), "it runs exec");
    let good = script(&scratch.dir, "pill-sandbox-home", &good_text);
    let made = |plugin: &str| std::path::Path::new(&format!("{plugin}.created")).exists();

    // Conforming, no terminal (run_program's stdin is null), no --yes.
    let (ok, said, err) = HubProcess::run_program(&["plugin", "test", &good, "--live"]);
    assert!(!ok, "{said}\n{err}");
    assert!(said.contains("pass list: 23 items"), "{said}");
    assert!(said.contains("FAIL live: not run"), "{said}");
    assert!(said.trim_end().ends_with("conforms; live lifecycle not run"), "{said}");
    assert!(!said.contains("does not conform") && !said.contains("pass create"), "{said}");
    assert!(!made(&good), "no create without --yes");

    // Conforming, with --yes: run live, and its create is called.
    let (ok, said, err) = HubProcess::run_program(&["plugin", "test", &good, "--live", "--yes"]);
    assert!(ok, "{said}\n{err}");
    assert!(said.contains("pass create: sb-new"), "{said}");
    assert!(said.contains("pass exec: stdout, stderr and the exit code passed through"), "{said}");
    assert!(said.contains("pass destroy again: destroyed"), "{said}");
    assert!(!said.contains("FAIL"), "{said}");
    assert!(said.trim_end().ends_with("conforms to the Pill Sandbox Plugin API 1"), "{said}");
    assert!(made(&good), "--yes runs create");

    // Failing conformance (a field no provider reports): never run live.
    let bad = script(
        &scratch.dir,
        "pill-sandbox-bad",
        "#!/bin/sh\ncase \"$1\" in\n  describe) echo '{\"api\":1,\"name\":\"Bad\",\"fields\":{\"spend\":true}}' ;;\n  create) : >\"$0.created\"; echo '{\"id\":\"sb-new\",\"state\":\"starting\"}' ;;\n  *) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;;\nesac\n",
    );
    let (ok, said, err) = HubProcess::run_program(&["plugin", "test", &bad, "--live", "--yes"]);
    assert!(!ok, "{said}\n{err}");
    assert!(said.contains("FAIL describe"), "{said}");
    assert!(said.contains("FAIL live: not run"), "{said}");
    assert!(said.trim_end().ends_with("does not conform"), "{said}");
    assert!(!made(&bad), "never handed the account");
}

#[cfg(unix)]
#[test]
fn a_sandbox_plugin_shows_only_what_it_reports_pages_on_the_hub_and_stops_a_sandbox() {
    let scratch = Scratch::new("places-sandboxes");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let plugin = script(&scratch.dir, "pill-sandbox-home", PLUGIN);

    // Conformance, as a person runs it before adding the plugin.
    let (ok, said, err) = HubProcess::run_program(&["plugin", "test", &plugin]);
    assert!(ok, "{said}\n{err}");
    assert!(said.contains("conforms to the Pill Sandbox Plugin API 1"), "{said}");
    assert!(said.contains("pass list: 23 items"), "{said}");
    assert!(said.contains("pass warm list (not declared): unsupported"), "{said}");

    // A plugin that declares a field no provider reports is refused.
    let bad = script(&scratch.dir, "pill-sandbox-bad", "#!/bin/sh\necho '{\"api\":1,\"name\":\"Bad\",\"fields\":{\"spend\":true}}'\n");
    let refused = client.cmd("sandbox_provider.add", json!({ "kind": "custom", "plugin": bad })).expect_err("an unknown field");
    assert!(refusal(&refused).contains("spend"), "{refused}");
    let (ok, said, _) = HubProcess::run_program(&["plugin", "test", &bad]);
    assert!(!ok && said.contains("FAIL describe"), "{said}");

    client.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin }));
    let provider = workspace(&mut client)["sandbox_providers"][0].clone();
    assert_eq!(provider["name"], "Home Boxes");
    assert_eq!(provider["fields"], json!({ "active_count": true, "live_sandboxes": true, "owning_thread": true, "age": true, "stop_action": true }));
    wait("the count", QUICK, || (workspace(&mut client)["sandbox_providers"][0]["count"] == 23).then_some(()));

    // Paged on the hub, ten at a time, through the plugin's own pages; only
    // the fields it declared (no CPU).
    let page = |client: &mut Client, args: Value| client.get("read", json!({ "name": "sandboxes.list", "args": args }));
    let first = page(&mut client, json!({ "provider": provider["id"], "page": 1 }));
    assert_eq!((first["total"].as_u64(), first["pages"].as_u64()), (Some(23), Some(3)), "{first}");
    // The member's: running, youngest first; no kind, as nothing says what each runs.
    assert_eq!(first["items"][0], json!({ "id": "sb-1", "thread": "thr-1", "project": "alpha", "up_s": 60, "state": "running", "can_wake": false, "terminal_pty": false }));
    assert_eq!(first["projects"], json!(["alpha", "beta"]));
    // Its only provider is the default: left out, it is the one read.
    assert_eq!(page(&mut client, json!({ "page": 1 })), first, "no `provider`: the only one");
    // One that is not set up is refused, naming the one that is.
    let gone = client.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": "sbx_01JD00000000000000000000ZZ" } }));
    assert!(refusal(&gone).contains("no such sandbox provider `sbx_01JD00000000000000000000ZZ`"), "{gone}");
    assert!(refusal(&gone).contains(&format!("Home Boxes (`{}`)", provider["id"].as_str().unwrap())), "{gone}");
    let last = page(&mut client, json!({ "provider": provider["id"], "page": 3 }));
    assert_eq!(last["items"].as_array().unwrap().len(), 3);
    let beta = page(&mut client, json!({ "provider": provider["id"], "project": "beta", "q": "sb-2" }));
    assert_eq!(beta["total"], 3, "sb-2, sb-20 and sb-22: beta's that hold sb-2: {beta}");
    let warm = client.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": provider["id"], "list": "warm" } }));
    assert!(refusal(&warm).contains("does not report warm bases"), "{warm}");

    client.done("sandbox.stop", json!({ "provider": provider["id"], "sandbox": "sb-4" }));
    client.done("sandbox.stop", json!({ "provider": provider["id"], "sandbox": "sb-5", "kill": true }));
    let log = std::fs::read_to_string(format!("{plugin}.log")).unwrap();
    assert_eq!(log, "stop sb-4\ndestroy sb-5\n");
    // A sandbox's id is never one the plugin could take for an option.
    let refused = client.cmd("sandbox.stop", json!({ "provider": provider["id"], "sandbox": "--all" })).expect_err("an id like an option");
    assert!(refusal(&refused).contains("starts with `-`"), "{refused}");
    assert_eq!(std::fs::read_to_string(format!("{plugin}.log")).unwrap(), "stop sb-4\ndestroy sb-5\n");

    // A custom plugin that is not there, or cannot be run, is refused as such.
    let missing = client.cmd("sandbox_provider.add", json!({ "kind": "custom", "plugin": scratch.dir.join("pill-sandbox-none").to_string_lossy() })).expect_err("no program");
    assert!(refusal(&missing).contains("there is no plugin at"), "{missing}");
    let flat = scratch.dir.join("pill-sandbox-flat");
    std::fs::write(&flat, "#!/bin/sh\n").unwrap();
    let flat = client.cmd("sandbox_provider.add", json!({ "kind": "custom", "plugin": flat.to_string_lossy() })).expect_err("not executable");
    assert!(refusal(&flat).contains("make it executable"), "{flat}");

    // boat.dev's plugin is not on this hub's PATH: it is set up all the
    // same, on its key's form, and checked live once it is installed.
    let places = client.get("read", json!({ "name": "places.list" }));
    let boat = &places["integrated_sandbox_providers"][0];
    assert_eq!((&boat["id"], &boat["installed"], &boat["available"], &boat["verify"]), (&json!("boat.dev"), &json!(false), &json!(true), &json!("format")), "{places}");
    assert_eq!((&boat["setup"][0]["name"], &boat["setup"][0]["kind"], &boat["setup"][0]["required"]), (&json!("api_key"), &json!("secret"), &json!(true)), "{places}");
    // Every integrated provider, each with its sizes; Modal with its two fields and GPUs.
    let ids: Vec<&str> = places["integrated_sandbox_providers"].as_array().unwrap().iter().filter_map(|p| p["id"].as_str()).collect();
    assert_eq!(ids, pill_proto::places::INTEGRATED_IDS, "{places}");
    let modal = places["integrated_sandbox_providers"].as_array().unwrap().iter().find(|p| p["id"] == "modal.com").unwrap();
    assert_eq!(modal["setup"].as_array().map(Vec::len), Some(2), "{modal}");
    assert_eq!(modal["resources"]["gpus"][0], "T4", "{modal}");
    // Which of them have screens, for the badge of one not set up yet.
    let screens: Vec<&str> = places["integrated_sandbox_providers"].as_array().unwrap().iter().filter(|p| p["capabilities"]["screen"] == true).filter_map(|p| p["id"].as_str()).collect();
    assert_eq!(screens, ["instabox.sh"], "{places}");
    // A provider set up with several fields is checked whole, by its fields.
    client.get("secret", json!({ "name": "modal-half", "value": "{\"token_id\":\"ak-0123456789\"}" }));
    let half = client.cmd("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "modal.com", "credential": "modal-half" })).expect_err("its secret is missing");
    assert!(refusal(&half).contains("Token secret"), "{half}");
    client.get("secret", json!({ "name": "boat-short", "value": "short" }));
    let short = client.cmd("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-short" })).expect_err("not a key's form");
    assert!(refusal(&short).contains("16 to 512"), "{short}");
    client.get("secret", json!({ "name": "boat-api-key", "value": "boat-key-0123456789" }));
    client.done("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true }));
    let added = workspace(&mut client)["sandbox_providers"].as_array().unwrap().iter().find(|p| p["plugin"] == "boat.dev").cloned().unwrap();
    assert_eq!((&added["credential"], &added["use_for_heavy_jobs"]), (&json!("boat-api-key"), &json!(true)), "{added}");
}

#[cfg(unix)]
const LAB_MANIFEST: &str = r#"{"id":"dev.example.lab","name":"Lab Boxes","version":"1.0.0","kind":"sandbox","run":{"command":"./bin/provider"},"secrets":["LAB_KEY"]}"#;

/// A sandbox plugin's folder: its manifest and its program.
#[cfg(unix)]
fn lab(dir: &std::path::Path, name: &str, manifest: &str, program: Option<&str>) -> std::path::PathBuf {
    let folder = dir.join(name);
    std::fs::create_dir_all(folder.join("bin")).unwrap();
    std::fs::write(folder.join("pill-plugin.json"), manifest).unwrap();
    if let Some(text) = program {
        script(&folder.join("bin"), "provider", text);
    }
    folder
}

#[cfg(unix)]
fn failed(validation: &Value) -> Vec<(String, String)> {
    validation["checks"].as_array().unwrap().iter().filter(|c| c["ok"] == false).map(|c| (c["name"].as_str().unwrap().to_owned(), c["detail"].as_str().unwrap_or("").to_owned())).collect()
}

/// A plugin a member built is checked whole (path, manifest, program,
/// probe) before it is attached; a broken one is refused with every check
/// that failed, in words; a sound one is attached as a cloud sandbox or a
/// channel plugin.
#[cfg(unix)]
#[test]
fn a_plugin_built_by_hand_is_checked_whole_then_attached() {
    let scratch = Scratch::new("places-attach");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let validate = |client: &mut Client, args: Value| client.get("read", json!({ "name": "plugin.validate", "args": args }));

    let good = lab(&scratch.dir, "lab", LAB_MANIFEST, Some(PLUGIN));
    let checked = validate(&mut client, json!({ "kind": "sandbox", "path": good }));
    assert_eq!(checked["ok"], true, "{checked}");
    assert_eq!((&checked["name"], &checked["version"], &checked["id"]), (&json!("Lab Boxes"), &json!("1.0.0"), &json!("dev.example.lab")), "{checked}");
    let names: Vec<&str> = checked["checks"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    // Its manifest names it Lab Boxes and `describe` Home Boxes: the
    // manifest's name is used, and the check says so.
    assert_eq!(names, ["manifest", "program", "describe", "errors", "name"], "{checked}");
    assert!(checked["checks"][4]["detail"].as_str().unwrap().contains("the manifest's is used"), "{checked}");

    // Where it is: a full path, no `..`, there.
    let relative = validate(&mut client, json!({ "kind": "sandbox", "path": "lab" }));
    assert_eq!(relative["ok"], false);
    assert!(failed(&relative)[0].1.contains("not a full path"), "{relative}");
    let climbing = validate(&mut client, json!({ "kind": "sandbox", "path": format!("{}/../lab", good.display()) }));
    assert!(failed(&climbing)[0].1.contains("`..`"), "{climbing}");
    let nowhere = validate(&mut client, json!({ "kind": "sandbox", "path": scratch.dir.join("none") }));
    assert!(failed(&nowhere)[0].1.contains("nothing at"), "{nowhere}");
    // Its manifest's fields.
    let bad = lab(&scratch.dir, "bad", r#"{"id":"Lab","name":"","version":"one","kind":"channel","run":{"command":"./bin/provider"},"secrets":["BAD-NAME"]}"#, Some(PLUGIN));
    let bad = validate(&mut client, json!({ "kind": "sandbox", "path": bad }));
    let (name, detail) = failed(&bad)[0].clone();
    assert_eq!(name, "manifest");
    assert!(detail.contains("`kind`") && detail.contains("reverse-DNS") && detail.contains("`name` is empty") && detail.contains("`version`") && detail.contains("BAD-NAME"), "{detail}");
    let names: Vec<&str> = bad["checks"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["manifest"], "a wrong manifest stops there: its program is never run: {bad}");
    let unread = lab(&scratch.dir, "unread", "{ not json", Some(PLUGIN));
    assert!(failed(&validate(&mut client, json!({ "kind": "sandbox", "path": unread })))[0].1.contains("not a sandbox plugin's manifest"));
    // Its program: there, inside its folder, runnable.
    let missing = lab(&scratch.dir, "missing", LAB_MANIFEST, None);
    let missing = validate(&mut client, json!({ "kind": "sandbox", "path": missing }));
    assert!(failed(&missing)[0].1.contains("does not hold"), "{missing}");
    let escape = lab(&scratch.dir, "escape", LAB_MANIFEST, None);
    std::os::unix::fs::symlink("/bin/sh", escape.join("bin/provider")).unwrap();
    let escape = validate(&mut client, json!({ "kind": "sandbox", "path": escape }));
    assert!(failed(&escape)[0].1.contains("leads outside the plugin's folder"), "{escape}");
    let flat = lab(&scratch.dir, "flat", LAB_MANIFEST, None);
    std::fs::write(flat.join("bin/provider"), "#!/bin/sh\n").unwrap();
    let flat = validate(&mut client, json!({ "kind": "sandbox", "path": flat }));
    assert!(failed(&flat)[0].1.contains("cannot be run"), "{flat}");
    // Its probe: it describes itself, and answers what it does not know.
    let silent = lab(&scratch.dir, "silent", LAB_MANIFEST, Some("#!/bin/sh\necho not json\n"));
    let silent_v = validate(&mut client, json!({ "kind": "sandbox", "path": silent }));
    assert_eq!(failed(&silent_v)[0].0, "describe", "{silent_v}");
    let refused = client.cmd("plugin.attach", json!({ "kind": "sandbox", "path": silent })).expect_err("its probe failed");
    assert!(refusal(&refused).contains("cannot be attached") && refusal(&refused).contains("describe"), "{refused}");
    assert!(workspace(&mut client)["sandbox_providers"].as_array().is_none_or(|p| p.is_empty()), "nothing attached");

    // Attached: a cloud sandbox like any, heavy jobs to it.
    client.done("plugin.attach", json!({ "kind": "sandbox", "path": good, "use_for_heavy_jobs": true }));
    let attached = workspace(&mut client)["sandbox_providers"][0].clone();
    assert_eq!((&attached["name"], &attached["kind"], &attached["use_for_heavy_jobs"]), (&json!("Lab Boxes"), &json!("custom"), &json!(true)), "{attached}");
    assert!(attached["plugin"].as_str().unwrap().ends_with("lab/bin/provider") && attached["package"] == json!(good), "{attached}");
    assert_eq!(attached["fields"], json!({ "active_count": true, "live_sandboxes": true, "owning_thread": true, "age": true, "stop_action": true }));
    let again = client.cmd("plugin.attach", json!({ "kind": "sandbox", "path": good })).expect_err("once");
    assert!(refusal(&again).contains("attached already"), "{again}");

    // A name no provider may have fails its check, and so its attach, unless
    // it is attached under another.
    let hidden = lab(&scratch.dir, "hidden", &LAB_MANIFEST.replace("Lab Boxes", "Lab\u{3164}Boxes"), Some(PLUGIN));
    let hidden_v = validate(&mut client, json!({ "kind": "sandbox", "path": hidden }));
    assert!(failed(&hidden_v).len() == 1 && failed(&hidden_v)[0].0 == "name", "{hidden_v}");
    let refused = client.cmd("plugin.attach", json!({ "kind": "sandbox", "path": hidden })).expect_err("its name is refused");
    assert!(refusal(&refused).contains("invisible character"), "{refused}");
    client.done("plugin.attach", json!({ "kind": "sandbox", "path": hidden, "name": "Bench" }));
    assert_eq!(workspace(&mut client)["sandbox_providers"][1]["name"], "Bench");

    // A channel plugin: the legacy webhook fixture, copied, checked by its conformance
    // probe; its own debounce said, read only.
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let chat = scratch.dir.join("chat");
    std::fs::create_dir_all(&chat).unwrap();
    for file in ["main.mjs", "icon.svg", "pill-plugin.json"] {
        std::fs::copy(from.join(file), chat.join(file)).unwrap();
    }
    // Its webhook samples, which the probe replays.
    std::fs::create_dir_all(chat.join("tests")).unwrap();
    for sample in std::fs::read_dir(from.join("tests")).unwrap() {
        let sample = sample.unwrap();
        if sample.file_type().unwrap().is_file() {
            std::fs::copy(sample.path(), chat.join("tests").join(sample.file_name())).unwrap();
        }
    }
    // Its name is held to a provider's rule: refused where it would hide or
    // turn round text, and otherwise said in the summary as it is kept.
    let named = |name: &str| {
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
        manifest["name"] = json!(name);
        std::fs::write(chat.join("pill-plugin.json"), manifest.to_string()).unwrap();
    };
    named("Chat\u{202E}ti\nx");
    let turned = validate(&mut client, json!({ "kind": "channel", "path": chat }));
    assert!(failed(&turned).len() == 1 && failed(&turned)[0].0 == "name" && failed(&turned)[0].1.starts_with("its manifest gives Chat\\u{202e}ti\\u{a}x: "), "{turned}");
    assert!(turned["checks"].as_array().unwrap().iter().any(|c| c["name"].as_str().unwrap().starts_with("probe: ")), "the rest is checked too, as another name may be given: {turned}");
    let refused = client.cmd("plugin.attach", json!({ "kind": "channel", "path": chat })).expect_err("its name is refused");
    assert!(refusal(&refused).contains("the plugin's name holds a control or invisible character"), "{refused}");
    let plugins = |client: &mut Client| client.get("rows", json!({ "kind": "plugin" }));
    let attached = |plugins: &Value| plugins.as_array().unwrap().iter().find(|p| p["row"]["id"] == "dev.example.channel").map(|p| p["row"]["name"].clone());
    // So is one given to attach it under, whatever its own.
    for own in ["Chat\u{202E}ti\nx", "Chat"] {
        named(own);
        for (given, why) in [("Lab\u{202E}ved\nx", "the plugin's name holds a control or invisible character"), ("\u{200D}", "the plugin's name shows nothing")] {
            let refused = client.cmd("plugin.attach", json!({ "kind": "channel", "path": chat, "name": given })).expect_err("the name given is refused");
            assert!(refusal(&refused).contains(why), "{own:?} as {given:?}: {refused}");
        }
    }
    assert_eq!(attached(&plugins(&mut client)), None, "nothing attached");
    // A good one given is used in place of a bad one of its own.
    named("Chat\u{202E}ti\nx");
    client.done("plugin.attach", json!({ "kind": "channel", "path": chat, "name": " Bench " }));
    assert_eq!(attached(&plugins(&mut client)), Some(json!("Bench")));
    client.done("plugin.remove", json!({ "plugin": "dev.example.channel" }));
    named(" Chat \u{1F468}\u{200D}\u{1F4BB} ");
    let channel = validate(&mut client, json!({ "kind": "channel", "path": chat }));
    assert_eq!(channel["ok"], true, "{channel}");
    assert_eq!(channel["summary"], "Chat \u{1F468}\u{200D}\u{1F4BB} can be attached", "{channel}");
    assert!(channel["checks"].as_array().unwrap().iter().any(|c| c["name"].as_str().unwrap().starts_with("probe: ")), "{channel}");
    assert!(channel["debounce"]["label"].as_str().is_some_and(|l| !l.is_empty()), "{channel}");
    let half = scratch.dir.join("half");
    std::fs::create_dir_all(&half).unwrap();
    std::fs::write(half.join("pill-plugin.json"), r#"{"spec":2,"id":"dev.example.half","name":"Half"}"#).unwrap();
    let half = validate(&mut client, json!({ "kind": "channel", "path": half }));
    assert_eq!(failed(&half)[0].0, "manifest", "{half}");
    let file = validate(&mut client, json!({ "kind": "channel", "path": good.join("pill-plugin.json") }));
    assert!(failed(&file)[0].1.contains("is a file"), "{file}");
    client.done("plugin.attach", json!({ "kind": "channel", "path": chat }));
    assert_eq!(attached(&plugins(&mut client)), Some(json!("Chat \u{1F468}\u{200D}\u{1F4BB}")));
}

/// A provider's new key its plugin refuses is refused by the name the
/// provider is attached under, never the plugin's own, its words on one
/// line; and the provider keeps what it had.
#[cfg(unix)]
#[test]
fn a_refused_new_key_is_said_by_the_name_its_provider_is_attached_under() {
    let scratch = Scratch::new("places-rekey");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let refuses = PLUGIN.replace(
        "count) echo '{\"active\":23}' ;;",
        "count) if [ -n \"$PILL_SANDBOX_CREDENTIAL\" ]; then printf '%s\\n' '{\"error\":{\"code\":\"auth\",\"message\":\"no such key\\nask \\u202efor another\"}}'; exit 1; fi; echo '{\"active\":23}' ;;",
    );
    assert_ne!(refuses, PLUGIN);
    let folder = lab(&scratch.dir, "lab", LAB_MANIFEST, Some(&refuses));
    client.done("plugin.attach", json!({ "kind": "sandbox", "path": folder, "name": "Bench" }));
    let provider = workspace(&mut client)["sandbox_providers"][0].clone();
    assert_eq!(provider["name"], "Bench", "{provider}");
    client.get("secret", json!({ "name": "bench-key", "value": "bench-key-0123456789" }));
    let refused = client.cmd("sandbox_provider.update", json!({ "provider": provider["id"], "credential": "bench-key" })).expect_err("its plugin refuses the key");
    assert!(refusal(&refused).contains("Bench refused the key: count: no such key ask \\u{202e}for another"), "{refused}");
    assert_eq!(workspace(&mut client)["sandbox_providers"][0]["credential"], provider["credential"], "nothing changed");
}

/// The reads Settings is drawn from: Pill-E and the defaults, the channel
/// catalog with one entry a channel and provider, each harness's versions, and each
/// node's capacity.
#[test]
fn settings_read_their_defaults_catalog_versions_and_capacity() {
    let scratch = Scratch::new("places-defaults");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();
    let read = |client: &mut Client, name: &str, args: Value| client.get("read", json!({ "name": name, "args": args }));
    let defaults = read(&mut client, "settings.defaults", json!({}));
    assert_eq!(defaults["assistant_name"]["default"], "Pill-E", "{defaults}");
    assert_eq!(defaults["assistant_name"]["now"], "Pill-E", "a fresh workspace's assistant is Pill-E: {defaults}");
    assert!(defaults["assistant_picture"]["now"].is_null() && defaults["assistant_picture"]["default"].is_null(), "no picture by default: {defaults}");
    assert_eq!(defaults["timezone"]["auto"], "auto");
    assert_eq!(defaults["system_jobs"]["retired"], json!(["judge", "cleanup"]));
    assert_eq!((&defaults["assistant_runs"], &defaults["assistant_own_runs"]), (&json!(false), &json!(false)), "no model yet for the Assistant to run on: {defaults}");
    client.done("workspace.set_timezone", json!({ "timezone": "" }));
    let auto = read(&mut client, "settings.defaults", json!({}));
    assert_eq!((&auto["timezone"]["set"], &auto["timezone"]["is_auto"]), (&json!("auto"), &json!(true)), "{auto}");
    let catalog = read(&mut client, "channels.catalog", json!({}));
    // Each channel by each provider at most once: iMessage by Sendblue, by
    // Linq and by Photon, never two of one.
    let offered: Vec<String> = catalog["plugins"].as_array().unwrap().iter().map(|p| format!("{} via {}", p["name"].as_str().unwrap().to_lowercase(), p["via"].as_str().unwrap_or("").to_lowercase())).collect();
    let unique: std::collections::HashSet<&String> = offered.iter().collect();
    assert_eq!(unique.len(), offered.len(), "each provider of a channel once: {catalog}");
    assert!(read(&mut client, "harness.versions", json!({}))["harnesses"].is_array());
    assert_eq!(read(&mut client, "node.capacity", json!({}))["nodes"], json!([]));
}

/// boat.dev, integrated: `pill-sandbox-boat` on the hub's PATH, given its
/// kept key and nothing else of the hub's environment.
#[cfg(unix)]
const BOAT: &str = r#"#!/bin/sh
env | cut -d= -f1 | sort > "$0.env"
case "$1" in
  describe) echo '{"api":1,"name":"boat.dev","secrets":["BOAT_API_KEY"],"fields":{"active_count":true,"live_sandboxes":true,"age":true,"stop_action":true}}' ;;
  count) [ "$BOAT_API_KEY" = "boat-key-0123456789" ] && [ "$PILL_SANDBOX_CREDENTIAL" = "$BOAT_API_KEY" ] && echo '{"active":4}' ;;
  list) echo '{"sandboxes":[],"next":null}' ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

#[cfg(unix)]
#[test]
fn boat_dev_is_added_once_its_plugin_is_installed_and_its_key_kept() {
    let scratch = Scratch::new("places-boat");
    let bin = scratch.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let boat = script(&bin, "pill-sandbox-boat", BOAT);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off"), ("PATH", &path), ("PILL_TEST_UNRELATED", "kept-from-plugins")]);
    let mut client = hub.client();
    let places = client.get("read", json!({ "name": "places.list" }));
    assert_eq!(places["integrated_sandbox_providers"][0]["installed"], true, "{places}");

    let unnamed = client.cmd("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev" })).expect_err("no credential");
    assert!(refusal(&unnamed).contains("credential"), "{unnamed}");
    let unkept = client.cmd("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })).expect_err("no such secret");
    assert!(refusal(&unkept).contains("no secret is kept under `boat-api-key`"), "{unkept}");
    client.get("secret", json!({ "name": "boat-api-key", "value": "boat-key-0123456789" }));
    client.done("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" }));
    wait("boat.dev's count", QUICK, || (workspace(&mut client)["sandbox_providers"][0]["count"] == 4).then_some(()));
    let env = std::fs::read_to_string(format!("{boat}.env")).unwrap();
    assert!(env.lines().any(|n| n == "BOAT_API_KEY") && !env.lines().any(|n| n.starts_with("PILL_HUB") || n == "PILL_TEST_UNRELATED"), "{env}");
}

/// boat.dev's plugin before and after it reported warm bases and what its
/// sandboxes can do: `$0.v2` beside it says which it is. v2 describes itself
/// as the real `pill-sandbox-boat` does (`isolated` from its `create`, no
/// `closed_inbound`). Each call's subcommand goes into `$0.calls`.
#[cfg(unix)]
const BOAT_UPGRADED: &str = r#"#!/bin/sh
echo "$1" >> "$0.calls"
case "$1" in
  describe)
    if [ -f "$0.v2" ]; then
      echo '{"api":1,"name":"boat.dev","secrets":["BOAT_API_KEY"],"create":["project","ttl","from","inbound","isolated"],"fields":{"active_count":true,"live_sandboxes":true,"warm_bases":true,"owning_thread":true,"age":true,"stop_action":true,"resources":true},"capabilities":{"endpoint":true,"resume":true}}'
    else
      echo '{"api":1,"name":"boat.dev","secrets":["BOAT_API_KEY"],"fields":{"active_count":true,"live_sandboxes":true,"age":true,"stop_action":true}}'
    fi ;;
  count) [ "$BOAT_API_KEY" = "boat-key-0123456789" ] && echo '{"active":4}' ;;
  list) echo '{"sandboxes":[],"next":null}' ;;
  warm) echo '{"bases":[],"next":null}' ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

/// The provider row a plugin names, from the workspace.
#[cfg(unix)]
fn provider_of(client: &mut Client, plugin: &str) -> Value {
    workspace(client)["sandbox_providers"].as_array().unwrap().iter().find(|p| p["plugin"] == plugin).cloned().unwrap_or(Value::Null)
}

/// `sandbox_provider.updated` said of one provider.
#[cfg(unix)]
fn updated_of(client: &mut Client, provider: &Value) -> Vec<Value> {
    client.events().into_iter().filter(|e| e["kind"] == "sandbox_provider.updated" && e["detail"]["provider"] == *provider).collect()
}

/// A boat.dev row kept from before its plugin reported warm bases (and
/// what its sandboxes can do) takes them when the hub starts with the
/// upgraded plugin: in place, its id, key and settings kept, and its warm
/// bases listed, with no removing and adding it again.
#[cfg(unix)]
#[test]
fn a_boat_dev_row_from_before_warm_bases_takes_them_when_the_hub_starts() {
    let scratch = Scratch::new("places-boat-refresh");
    let bin = scratch.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let boat = script(&bin, "pill-sandbox-boat", BOAT_UPGRADED);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off"), ("PATH", &path)]);
    let mut client = hub.client();
    client.get("secret", json!({ "name": "boat-api-key", "value": "boat-key-0123456789" }));
    client.done("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true }));
    wait("boat.dev's count", QUICK, || (provider_of(&mut client, "boat.dev")["count"] == 4).then_some(()));
    // As its plugin said then: no warm bases, nothing of its own sandboxes.
    let before = provider_of(&mut client, "boat.dev");
    assert!(before["fields"].get("warm_bases").is_none() && before["capabilities"].is_null(), "{before}");
    let warm = client.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": before["id"], "list": "warm" } }));
    assert!(refusal(&warm).contains("does not report warm bases"), "{warm}");
    let said_before = updated_of(&mut client, &before["id"]).len();
    drop(client);
    hub.stop();

    // Upgraded while the hub was down; it starts again.
    std::fs::write(format!("{boat}.v2"), "").unwrap();
    let calls = format!("{boat}.calls");
    let _ = std::fs::remove_file(&calls);
    hub.start_again();
    let mut client = hub.client();
    let after = wait("boat.dev's warm bases", QUICK, || {
        let p = provider_of(&mut client, "boat.dev");
        (p["fields"]["warm_bases"] == true).then_some(p)
    });
    assert_eq!(after["fields"], json!({ "active_count": true, "live_sandboxes": true, "warm_bases": true, "owning_thread": true, "age": true, "stop_action": true, "resources": true }), "{after}");
    assert_eq!(after["capabilities"], json!({ "endpoint": true, "resume": true, "isolated": true }), "stored as the plugin said it: {after}");
    let row: pill_proto::SandboxProvider = serde_json::from_value(after.clone()).unwrap();
    assert!(row.capabilities.closed_inbound.is_none());
    assert_eq!(row.effective_capabilities().closed_inbound.as_deref(), Some("boat-only"), "boat.dev's own closed mode is kept");
    for kept in ["id", "name", "credential", "added_at", "use_for_heavy_jobs", "setup_url"] {
        assert_eq!(after[kept], before[kept], "{kept} kept: {after}");
    }
    assert_eq!(workspace(&mut client)["sandbox_providers"].as_array().map(Vec::len), Some(1));
    let said = updated_of(&mut client, &after["id"]);
    assert_eq!(said.len(), said_before + 1, "said once, at start: {said:?}");
    assert_eq!(said.last().unwrap()["detail"]["changed"], json!(["fields", "capabilities"]));
    let warm = client.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": after["id"], "list": "warm" } }));
    assert_eq!(warm["ok"], true, "warm bases listed now: {warm}");
    // At start it is described first, then counted.
    let said = wait("boat.dev counted at start", QUICK, || std::fs::read_to_string(&calls).ok().filter(|c| c.lines().any(|l| l == "count")));
    let lines: Vec<&str> = said.lines().collect();
    let (described, counted) = (lines.iter().position(|l| *l == "describe"), lines.iter().position(|l| *l == "count"));
    assert_eq!(lines.first(), Some(&"describe"), "described first at start: {lines:?}");
    assert!(described.unwrap() < counted.unwrap(), "described before counted: {lines:?}");
}

/// A custom plugin upgraded while the hub runs: what it reports and what
/// its sandboxes can do are taken in place, said once; described again
/// unchanged, nothing is said; one that then fails to describe itself
/// keeps what it had.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upgraded_custom_plugin_is_followed_in_place_and_kept_when_it_fails() {
    let scratch = Scratch::new("places-custom-refresh");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let now = 1_900_000_000_000;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now));
    let config = pill_hub::Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let plugin = scratch.dir.join("pill-sandbox-lab");
    let swap = |text: &str| {
        let next = scratch.dir.join("next");
        std::fs::write(&next, text).unwrap();
        std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&next, &plugin).unwrap();
    };
    let plugin_with = |describe: &str| format!("#!/bin/sh\ncase \"$1\" in\ndescribe) echo '{describe}' ;;\nlist) echo '{{\"sandboxes\":[],\"next\":null}}' ;;\nwarm) echo '{{\"bases\":[],\"next\":null}}' ;;\n*) echo '{{\"error\":{{\"code\":\"unsupported\"}}}}'; exit 3 ;;\nesac\n");
    swap(&plugin_with(r#"{"api":1,"name":"Lab","create":["ttl"],"fields":{"live_sandboxes":true}}"#));
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin.to_str().unwrap() }));
    let before = provider_of(&mut member, plugin.to_str().unwrap());
    assert_eq!((&before["fields"], &before["capabilities"]), (&json!({ "live_sandboxes": true }), &Value::Null), "{before}");
    let warm = member.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": before["id"], "list": "warm" } }));
    assert!(refusal(&warm).contains("does not report warm bases"), "{warm}");

    // Upgraded: followed at the next look, in place, said once. Until
    // then, no warm base is booted from it.
    swap(&plugin_with(r#"{"api":1,"name":"Lab","create":["ttl","from","inbound","isolated"],"fields":{"live_sandboxes":true,"warm_bases":true,"stop_action":true},"capabilities":{"endpoint":true,"resume":true,"closed_inbound":"private-only"}}"#));
    let (warm, sandboxes) = (hub.sandbox_links.warm(), hub.sandbox_links.sandboxes());
    let old: pill_proto::SandboxProvider = serde_json::from_value(before.clone()).unwrap();
    assert!(!sandboxes.takes_from(&old).await, "known as it was described when added");
    assert!(!warm.eligible(sandboxes, &old).await);
    hub.places.refresh_described().await;
    let after = provider_of(&mut member, plugin.to_str().unwrap());
    assert_eq!(after["fields"], json!({ "live_sandboxes": true, "warm_bases": true, "stop_action": true }), "{after}");
    assert_eq!(after["capabilities"], json!({ "endpoint": true, "resume": true, "isolated": true, "closed_inbound": "private-only" }), "{after}");
    for kept in ["id", "name", "added_at", "kind"] {
        assert_eq!(after[kept], before[kept], "{kept} kept: {after}");
    }
    let row: pill_proto::SandboxProvider = serde_json::from_value(after.clone()).unwrap();
    assert!(sandboxes.takes_from(&row).await, "its `create --from` is followed with no restart");
    assert!(warm.eligible(sandboxes, &row).await, "and a warm base may be booted from it");
    let said = updated_of(&mut member, &after["id"]);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["detail"]["changed"], json!(["fields", "capabilities"]));
    let warm = member.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": after["id"], "list": "warm" } }));
    assert_eq!(warm["ok"], true, "warm bases listed now: {warm}");

    // Described again, unchanged: nothing said.
    hub.places.refresh_described().await;
    assert_eq!(updated_of(&mut member, &after["id"]).len(), 1, "said once");

    // Broken now: what it had is kept.
    swap("#!/bin/sh\necho '{\"error\":{\"code\":\"broken\"}}'\nexit 1\n");
    hub.places.refresh_described().await;
    let kept = provider_of(&mut member, plugin.to_str().unwrap());
    assert_eq!((&kept["fields"], &kept["capabilities"]), (&after["fields"], &after["capabilities"]), "{kept}");
    assert_eq!(updated_of(&mut member, &after["id"]).len(), 1);
    hub.stop().await;
}

/// A machine dials with a join token and, welcomed, holds its line open.
async fn join_and_hold(address: &str, token: &str, machine: &str) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    let (mut socket, _) = tokio_tungstenite::connect_async(address).await.expect("the hub's port");
    let node: NodeId = IdGen::new().id(now_ms());
    let key = format!("{}{}", "k".repeat(24), node.as_str().chars().rev().take(16).collect::<String>());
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
        threads_dir: None,
        home: None,
        wire: WIRE_VERSION,
        min_version: None,
        max_version: None,
        features: Vec::new(),
        node,
        key,
        engine: "stand-in".into(),
        version: "0".into(),
        carries: Carries::default(),
        live: None,
        sends_bodies: false,
        join: Some(token.to_owned()),
        machine: Some(machine.to_owned()),
        os: Some("Ubuntu 24.04".to_owned()),
    });
    socket.send(Message::Text(serde_json::to_string(&hello).unwrap())).await.unwrap();
    loop {
        match tokio::time::timeout(QUICK, socket.next()).await.expect("an answer to the hello") {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<HubFrame>(&text) {
                Ok(HubFrame::Welcome(_)) => return socket,
                other => panic!("the first frame is not a welcome: {other:?}"),
            },
            Some(Ok(_)) => continue,
            other => panic!("not welcomed: {other:?}"),
        }
    }
}

/// Reads a held line until the hub closes it: the reason it gave.
async fn closed_with(socket: &mut tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>) -> String {
    loop {
        match tokio::time::timeout(QUICK, socket.next()).await.expect("the hub closes the line") {
            Some(Ok(Message::Close(frame))) => return frame.map(|f| f.reason.to_string()).unwrap_or_default(),
            Some(Ok(_)) => continue,
            Some(Err(err)) => return err.to_string(),
            None => return String::new(),
        }
    }
}

#[cfg(unix)]
fn mode_of(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hub_moves_to_a_new_machine_and_the_machine_it_left_takes_no_more_commands() {
    let scratch = Scratch::new("places-move");
    let mut old = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = old.client();
    let project = client.created("project.create", json!({ "name": "Kept across the move" }));
    // A machine joined before the move holds its line; a token made before
    // it is not taken after.
    let first = client.done("node.join_token", json!({}))["output"]["token"].as_str().unwrap().to_owned();
    let mut held = join_and_hold(&old.address(), &first, "Worker").await;
    let late = client.done("node.join_token", json!({}))["output"]["token"].as_str().unwrap().to_owned();

    // Checked first: standalone, and the hub runs no node, so no step names
    // one. The plan says what D1 does, step by step.
    let dest = json!({ "kind": "new", "mode": "standalone" });
    let checked = client.get("read", json!({ "name": "hub.move_preflight", "args": { "dest": dest } }));
    assert_eq!(checked["ok"], true, "{checked}");
    let names: Vec<&str> = checked["checks"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Version", "Reachable", "Disk", "keys.db", "Running threads"]);
    assert!(checked["checks"][2]["said"].as_str().unwrap().contains("free"), "a real free-disk reading: {checked}");
    let plan: Vec<&str> = checked["plan"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    assert_eq!(plan[1], "Pause the hub and let running turns finish", "{plan:?}");
    assert!(plan.iter().any(|s| s.starts_with("Export a verified snapshot")) && plan.iter().any(|s| s.starts_with("Run move-in")), "{plan:?}");
    assert!(!plan.iter().any(|s| s.contains("Stream") || s.contains("WAL") || s.contains("Point clients")), "{plan:?}");

    let moving = client.done("workspace.move_hub", json!({ "dest": dest }))["output"].clone();
    let token = moving["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("hm_"), "{moving}");
    let folder = moving["snapshot_folder"].as_str().expect("the snapshot's folder is named");
    assert!(folder.starts_with("~/pill-hub-move-"), "{moving}");
    assert!(moving["join"].as_str().unwrap().contains(&format!("move-in {folder} --token {token} --standalone")), "{moving}");
    let lasts = moving["expires_at"].as_i64().unwrap() - now_ms();
    assert!(lasts > 23 * 3_600_000, "a move's token lasts a day: {lasts}");

    // An export that cannot be written leaves the hub as it was. Its
    // folder's parent is a file, not a folder: nothing can be made in it,
    // whoever runs the test (root writes into a read-only folder).
    let locked = scratch.dir.join("locked");
    std::fs::write(&locked, b"a file, not a folder").unwrap();
    let failed = old.cli(&["snapshot", "export", locked.join("snap").to_str().unwrap()]);
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(std::fs::read(&locked).unwrap(), b"a file, not a folder", "nothing is left behind");
    let ws = workspace(&mut client);
    assert!(ws["moved_to"].is_null() && ws["hub_state"] == "running" && !ws["hub_move"].is_null(), "not demoted, resumed, still moving: {ws}");
    client.created("project.create", json!({ "name": "Still the hub" }));
    // TEAR-W8-FU1 P1-1: a link to an empty folder is refused before the
    // demotion (it could never be replaced by the snapshot after it), and
    // the hub is as it was.
    let empty = scratch.dir.join("empty-target");
    std::fs::create_dir_all(&empty).unwrap();
    let link = scratch.dir.join("linked-snap");
    std::os::unix::fs::symlink(&empty, &link).unwrap();
    let before = workspace(&mut client)["rev"].clone();
    assert!(!before.is_null(), "the workspace row says its revision");
    let refused = old.cli(&["snapshot", "export", link.to_str().unwrap()]);
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(refused.to_string().contains("is a link"), "{refused}");
    assert!(std::fs::read_dir(&empty).unwrap().next().is_none() && std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "nothing was changed");
    let ws = workspace(&mut client);
    assert!(ws["moved_to"].is_null() && ws["hub_state"] == "running", "not demoted, resumed: {ws}");
    assert!(!old.data.join("pending-export.json").exists());
    // TEAR-W8-FU2 r3: refused before anything was paused, frozen or copied:
    // the workspace was never written (no pause, no resume), and no copy
    // was staged beside it.
    assert_eq!(ws["rev"], before, "the hub was never paused for it: {ws}");
    assert!(!std::fs::read_dir(&scratch.dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".linked-snap.partial-")), "nothing was staged");
    // A folder that is not empty is refused as early.
    let full = scratch.dir.join("full-snap");
    std::fs::create_dir_all(&full).unwrap();
    std::fs::write(full.join("theirs"), b"x").unwrap();
    let refused = old.cli(&["snapshot", "export", full.to_str().unwrap()]);
    assert!(refused["ok"] == false && refused.to_string().contains("not empty"), "{refused}");
    assert_eq!(workspace(&mut client)["rev"], before, "never paused for it");

    // The cutover: paused, copied, then demoted.
    let snapshot = scratch.dir.join("snapshot");
    let exported = old.cli(&["snapshot", "export", snapshot.to_str().unwrap()]);
    assert_eq!(exported["ok"], true, "{exported}");
    let export_id = exported["result"]["export_id"].as_str().unwrap_or_default().to_owned();
    assert!(!export_id.is_empty(), "{exported}");
    let manifest: Value = serde_json::from_slice(&std::fs::read(snapshot.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["export_id"], export_id.as_str());
    assert!(!snapshot.join("master.key").exists(), "the master key never travels with keys.db");
    assert!(!snapshot.join("local-node").exists());
    assert_eq!((mode_of(&snapshot), mode_of(&snapshot.join("manifest.json")), mode_of(&snapshot.join("record.db"))), (0o700, 0o600, 0o600));
    // The copy is in place: its marker is gone, and it was never carried.
    assert!(!old.data.join("pending-export.json").exists() && !snapshot.join("pending-export.json").exists());

    // The hub left is demoted: no member command, no machine joins, and the
    // nodes it had are told the hub moved.
    let refused = client.cmd("project.create", json!({ "name": "After the move" })).expect_err("the hub left is demoted");
    assert!(refusal(&refused).contains("this copy takes no more commands"), "{refused}");
    assert!(closed_with(&mut held).await.contains("hub_moved"));
    let joined = join(&old.address(), &late, "Late", "Ubuntu 24.04").await.expect_err("no machine joins a demoted hub");
    assert!(joined.contains("hub_moved") || joined.contains("moved"), "{joined}");
    let ws = workspace(&mut client);
    assert_eq!((ws["moved_to"].as_str(), ws["hub_state"].as_str()), (Some("a new machine"), Some("paused")), "{ws}");

    // Started again with the move's token, the hub left never becomes the
    // hub: its start stops, loudly.
    old.stop();
    let back = HubProcess::run_briefly(&old.data, &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_MOVE_TOKEN", &token)], Duration::from_secs(30));
    let (ok, said) = back.expect("the demoted hub does not start with the token");
    assert!(!ok && said.contains("does not start") && said.contains("moved to"), "{said}");

    // The new machine takes it: checked, copied, and the token left for its
    // start. Its owner brings the master key.
    let there = scratch.dir.join("new");
    let data = there.join("hub");
    let (ok, said, err) = HubProcess::run_program(&["move-in", snapshot.to_str().unwrap(), "--token", &token, "--standalone", "--data", data.to_str().unwrap()]);
    assert!(ok, "{said}\n{err}");
    assert_eq!((mode_of(&data), mode_of(&data.join("record.db")), mode_of(&data.join("move.json"))), (0o700, 0o600, 0o600));
    let (again, _, _) = HubProcess::run_program(&["move-in", snapshot.to_str().unwrap(), "--token", &token, "--standalone", "--data", data.to_str().unwrap()]);
    assert!(!again, "a folder that holds a record already is never taken over");
    let master = old.data.join("master.key");
    if master.exists() {
        std::fs::copy(&master, data.join("master.key")).unwrap();
    }

    // A node program is there, but the standalone mark keeps the hub from starting one.
    let sleeper = scratch.dir.join("sleeper.sh");
    std::fs::write(&sleeper, "#!/bin/sh\nexec sleep 3600\n").unwrap();
    std::fs::set_permissions(&sleeper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut moved = HubProcess::start_on(&there, data.clone(), &[("PILL_HUB_LOCAL_NODE", sleeper.to_str().unwrap())]);
    let mut client = moved.client();
    let ws = workspace(&mut client);
    assert!(ws["hub_move"].is_null() && ws["moved_to"].is_null(), "the move is done here: {ws}");
    assert_eq!(ws["hub_state"], "running", "{ws}");
    assert!(ws["local_node"].is_null(), "standalone: no node on this machine");
    assert!(!data.join("move.json").exists() && data.join("standalone").exists());
    assert_eq!(client.get("row", json!({ "kind": "project", "id": project }))["row"]["name"], "Kept across the move");
    client.created("project.create", json!({ "name": "After the move" }));
    assert!(!data.join("local-node").exists(), "standalone: no node was started");

    // Run a node here after all: the standalone mark goes, so the hub starts its node from its next start.
    client.done("node.enable_on_hub", json!({}));
    assert!(!data.join("standalone").exists(), "node.enable_on_hub removes the standalone mark");
    moved.stop();
    // TEAR-W8-FU1 F3: as a stop between `hub.moved` and removing
    // `move.json` leaves it, the token is still there at the next start.
    // The move is done here: the hub starts, and the file goes.
    std::fs::write(data.join("move.json"), json!({ "token": token, "mode": "with_node" }).to_string()).unwrap();
    moved.start_again();
    wait("move.json left by a stop to go", QUICK, || (!data.join("move.json").exists()).then_some(()));
    wait("the hub's own node", QUICK, || data.join("local-node").join("id").exists().then_some(()));
}

/// A move to a machine that is a node already: the token takes the hub
/// over there, the node keeps its own identity, and no second node starts.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hub_moves_to_an_existing_node_and_that_node_stays_the_one_there() {
    let scratch = Scratch::new("places-move-node");
    let mut old = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = old.client();
    let token = client.done("node.join_token", json!({}))["output"]["token"].as_str().unwrap().to_owned();
    let gmk = join(&old.address(), &token, "Mini PC", "Ubuntu 24.04").await.expect("the node joins");

    let dest = json!({ "kind": "node", "node": gmk });
    let checked = client.get("read", json!({ "name": "hub.move_preflight", "args": { "dest": dest } }));
    assert!(checked["plan"].as_array().unwrap().iter().any(|s| s.as_str().unwrap().contains("Point the node on Mini PC")), "{checked}");
    let moving = client.done("workspace.move_hub", json!({ "dest": dest }))["output"].clone();
    let move_token = moving["token"].as_str().expect("a node's machine is given a token too").to_owned();
    assert!(move_token.starts_with("hm_"));
    assert!(moving["join"].as_str().unwrap().ends_with("--existing-node"), "{moving}");
    assert_eq!(workspace(&mut client)["hub_move"]["to"], gmk.as_str(), "the move names the node");
    // Asked again (a wizard's later step), the token is not made again.
    let again = client.done("workspace.move_hub", json!({ "dest": dest, "old_node": "pause" }));
    assert!(again["output"]["token"].is_null(), "{again}");

    let snapshot = scratch.dir.join("snapshot");
    assert_eq!(old.cli(&["snapshot", "export", snapshot.to_str().unwrap()])["ok"], true);
    old.stop();

    let there = scratch.dir.join("gmk");
    let data = there.join("hub");
    let (ok, said, err) = HubProcess::run_program(&["move-in", snapshot.to_str().unwrap(), "--token", &move_token, "--existing-node", "--data", data.to_str().unwrap()]);
    assert!(ok, "{said}\n{err}");
    assert!(said.contains("keeps its own identity"), "{said}");
    let master = old.data.join("master.key");
    if master.exists() {
        std::fs::copy(&master, data.join("master.key")).unwrap();
    }
    // A node program is given: the hub must still start none of its own.
    let sleeper = scratch.dir.join("sleeper.sh");
    std::fs::write(&sleeper, "#!/bin/sh\nexec sleep 3600\n").unwrap();
    std::fs::set_permissions(&sleeper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let moved = HubProcess::start_on(&there, data.clone(), &[("PILL_HUB_LOCAL_NODE", sleeper.to_str().unwrap())]);
    let mut client = moved.client();
    let ws = workspace(&mut client);
    assert!(ws["hub_move"].is_null(), "{ws}");
    assert_eq!(ws["local_node"], gmk.as_str(), "the machine's own node is the hub's node there");
    std::thread::sleep(Duration::from_secs(2));
    assert!(!data.join("local-node").exists(), "no second node is made on that machine");
    assert!(data.join("existing-node").exists());
    let nodes = client.get("rows", json!({ "kind": "node" }));
    assert_eq!(nodes.as_array().map(Vec::len), Some(1), "one node, the one that was there: {nodes}");
}

/// A move's token that is not taken stops the new hub's start, loudly,
/// before its gateway is begun: no gateway is left running with no hub.
#[cfg(unix)]
#[test]
fn a_hub_moved_with_a_token_it_does_not_take_does_not_start() {
    let scratch = Scratch::new("places-move-token");
    let mut old = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = old.client();
    let token = client.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "with_node" } }))["output"]["token"].as_str().unwrap().to_owned();
    let snapshot = scratch.dir.join("snapshot");
    assert_eq!(old.cli(&["snapshot", "export", snapshot.to_str().unwrap()])["ok"], true);
    old.stop();
    let data = scratch.dir.join("new").join("hub");
    let wrong = format!("hm_{}", "0".repeat(36));
    assert_ne!(wrong, token);
    let (ok, said, err) = HubProcess::run_program(&["move-in", snapshot.to_str().unwrap(), "--token", &wrong, "--with-node", "--data", data.to_str().unwrap()]);
    assert!(ok, "{said}\n{err}");
    let master = old.data.join("master.key");
    if master.exists() {
        std::fs::copy(&master, data.join("master.key")).unwrap();
    }
    // A stand-in gateway that notes each start and then runs on.
    let gateway = scratch.dir.join("pill-gateway-stand-in");
    let began = scratch.dir.join("gateway-began");
    std::fs::write(&gateway, format!("#!/bin/sh\necho $$ >> '{}'\nexec sleep 600\n", began.display())).unwrap();
    std::fs::set_permissions(&gateway, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = HubProcess::run_briefly(&data, &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_GATEWAY", gateway.to_str().unwrap())], Duration::from_secs(30));
    let (ok, said) = started.expect("the hub stops at its start");
    assert!(!ok && said.contains("does not start"), "{said}");
    std::thread::sleep(Duration::from_secs(1));
    let pids: Vec<String> = std::fs::read_to_string(&began).unwrap_or_default().lines().map(str::to_owned).collect();
    for pid in &pids {
        let _ = std::process::Command::new("kill").arg(pid).status();
    }
    assert!(pids.is_empty(), "a gateway was begun for a hub that does not start: {pids:?}");
    assert!(!data.join("gateway.pid").exists(), "a gateway's process id was kept for a hub that does not start");
}

/// A start with a move's token that the move takes, which then fails after
/// its gateway was begun (here: the nodes' port is taken), stops that
/// gateway and leaves the move's one-use token unspent: started again once
/// the port is free, the hub moves in.
#[cfg(unix)]
#[test]
fn a_moved_hub_whose_start_fails_later_leaves_no_gateway_and_keeps_its_token() {
    let scratch = Scratch::new("places-move-later");
    let mut old = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = old.client();
    let token = client.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } }))["output"]["token"].as_str().unwrap().to_owned();
    let snapshot = scratch.dir.join("snapshot");
    assert_eq!(old.cli(&["snapshot", "export", snapshot.to_str().unwrap()])["ok"], true);
    old.stop();
    let there = scratch.dir.join("new");
    let data = there.join("hub");
    let (ok, said, err) = HubProcess::run_program(&["move-in", snapshot.to_str().unwrap(), "--token", &token, "--standalone", "--data", data.to_str().unwrap()]);
    assert!(ok, "{said}\n{err}");
    let master = old.data.join("master.key");
    if master.exists() {
        std::fs::copy(&master, data.join("master.key")).unwrap();
    }
    // A stand-in gateway that notes each start and runs until told to stop.
    // Its shell stays, so its command still names the hub's setup.
    let gateway = scratch.dir.join("pill-gateway-stand-in");
    let began = scratch.dir.join("gateway-began");
    std::fs::write(&gateway, format!("#!/bin/sh\necho $$ >> '{}'\ntrap 'exit 0' TERM\nwhile :; do sleep 0.2; done\n", began.display())).unwrap();
    std::fs::set_permissions(&gateway, std::fs::Permissions::from_mode(0o755)).unwrap();
    // The nodes' port is taken: the start fails after the gateway is begun.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nodes_at = taken.local_addr().unwrap().to_string();
    let started = HubProcess::run_briefly(
        &data,
        &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_GATEWAY", gateway.to_str().unwrap()), ("PILL_HUB_NODES", &nodes_at)],
        Duration::from_secs(30),
    );
    let (ok, said) = started.expect("the hub stops at its start");
    assert!(!ok, "the hub started on a taken port: {said}");
    std::thread::sleep(Duration::from_secs(1));
    let pids: Vec<String> = std::fs::read_to_string(&began).unwrap_or_default().lines().map(str::to_owned).collect();
    let running: Vec<&String> = pids.iter().filter(|pid| std::process::Command::new("kill").args(["-0", pid.as_str()]).status().is_ok_and(|status| status.success())).collect();
    for pid in &running {
        let _ = std::process::Command::new("kill").arg(pid.as_str()).status();
    }
    assert!(!pids.is_empty(), "the start failed before the gateway was begun: {said}");
    assert!(running.is_empty(), "a gateway was left running with no hub: {running:?} ({said})");
    assert!(!data.join("gateway.pid").exists(), "a gateway's process id was kept for a hub that does not start");
    assert!(data.join("move.json").exists(), "the move's token was spent by a start that failed");

    // Nor is it spent on an address this machine does not have.
    let missing = HubProcess::run_briefly(&data, &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_GATEWAY", "off"), ("PILL_HUB_NODES", "192.0.2.1:7421")], Duration::from_secs(30));
    let (ok, said) = missing.expect("the hub stops at its start");
    assert!(!ok && said.contains("192.0.2.1:7421"), "{said}");
    assert!(data.join("move.json").exists(), "the move's token was spent where no node reaches the hub");

    // Nor by a hub that finishes a move by its address, with no token.
    let mut hub = HubProcess::start(&scratch.dir.join("by-address"), &[("PILL_HUB_LOCAL_NODE", "off")]);
    hub.client().done("workspace.move_hub", json!({ "to": "https://pill.example.com" }));
    hub.stop();
    let by_address = HubProcess::run_briefly(&hub.data, &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_GATEWAY", "off"), ("PILL_HUB_ADDRESS", "https://pill.example.com"), ("PILL_HUB_NODES", "192.0.2.1:7421")], Duration::from_secs(30));
    let (ok, said) = by_address.expect("the hub stops at its start");
    assert!(!ok && said.contains("192.0.2.1:7421"), "{said}");

    // The port is free again: the same token moves the hub in.
    drop(taken);
    let mut moved = HubProcess::start_on(&there, data.clone(), &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = moved.client();
    let ws = workspace(&mut client);
    assert!(ws["hub_move"].is_null() && ws["moved_to"].is_null(), "the move is done here: {ws}");
    assert_eq!(ws["hub_state"], "running", "{ws}");
    assert!(!data.join("move.json").exists());
    moved.stop();
}

/// The hub's nodes' address is a tailnet's, and Tailscale is signed out as
/// the machine starts: the hub is up all the same, its screens and its own
/// socket served, and says what nodes wait for.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_whose_nodes_address_is_missing_starts_and_says_so() {
    let scratch = Scratch::new("places-nodes-missing");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_NODES", "192.0.2.1:7421")]);
    let mut client = hub.client();
    let status = client.get("status", json!({}));
    assert_eq!(status["nodes_address"], "192.0.2.1:7421", "{status}");
    assert!(status["nodes_waiting"].as_str().is_some_and(|why| why.starts_with("192.0.2.1:7421: ")), "{status}");
    let clients = status["clients_address"].as_str().unwrap().to_owned();
    tokio_tungstenite::connect_async(format!("ws://{clients}")).await.expect("screens are let in");
    // An address of the hub's own is no move: it starts the same.
    let own = Scratch::new("places-nodes-missing-own");
    let there = HubProcess::start(&own.dir, &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_ADDRESS", "https://pill.example.com"), ("PILL_HUB_NODES", "192.0.2.1:7421")]);
    assert!(there.client().get("status", json!({}))["nodes_waiting"].is_string());
    // A join line names the address machines will reach, not another.
    let join = client.done("node.join_token", json!({}))["output"]["join"].as_str().unwrap().to_owned();
    assert!(join.ends_with("--hub ws://192.0.2.1:7421"), "{join}");
}

/// And takes them once the address is this machine's, with no restart: the
/// address put on the loopback for real, which only root may do.
/// `cargo test -p pill-hub --test nodes -- --ignored places::nodes_join`
#[cfg(target_os = "linux")]
#[ignore = "gives this machine an address: run as root, on a machine to throw away"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nodes_join_once_the_missing_address_is_this_machines() {
    let ip = |verb: &str| std::process::Command::new("ip").args(["addr", verb, "100.101.102.77/32", "dev", "lo"]).status().is_ok_and(|status| status.success());
    let scratch = Scratch::new("places-nodes-back");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_NODES", "100.101.102.77:7421")]);
    let mut client = hub.client();
    assert!(client.get("status", json!({}))["nodes_waiting"].is_string());
    let token = client.done("node.join_token", json!({}))["output"]["token"].as_str().unwrap().to_owned();
    assert!(ip("add"), "root, and iproute2");
    let within = std::time::Instant::now() + QUICK;
    while !client.get("status", json!({}))["nodes_waiting"].is_null() {
        assert!(std::time::Instant::now() < within, "it never noticed the address");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let joined = join("ws://100.101.102.77:7421", &token, "Studio", "Ubuntu 24.04").await;
    ip("del");
    joined.expect("a machine joins at it");
}

/// A thread's token never runs a plugin or stops a sandbox, a member's
/// command told again does not run the plugin again, and a thread is never
/// given another project's sandboxes; it may check a move of the hub (TP-2),
/// and checking starts no move.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_never_runs_a_plugin_and_a_command_told_again_does_nothing_twice() {
    let scratch = Scratch::new("places-before");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let now = 1_900_000_000_000;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now));
    let config = pill_hub::Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    // A plugin that notes each call it is given.
    let plugin = scratch.dir.join("pill-sandbox-counted");
    let calls = scratch.dir.join("calls");
    std::fs::write(
        &plugin,
        format!(
            "#!/bin/sh\necho \"$1\" >> {}\ncase \"$1\" in\ndescribe) echo '{{\"api\":1,\"name\":\"Counted\",\"fields\":{{\"stop_action\":true,\"live_sandboxes\":true}},\"secrets\":[]}}' ;;\nstop|kill) echo '{{\"ok\":true}}' ;;\nlist) echo '{{\"items\":[],\"next\":null}}' ;;\n*) echo '{{}}' ;;\nesac\n",
            calls.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let count = || std::fs::read_to_string(&calls).map(|t| t.lines().count()).unwrap_or(0);

    // The member adds it: described once. The same command told again is
    // answered as it was, and the plugin is not asked again.
    let args = json!({ "kind": "custom", "plugin": plugin.to_str().unwrap() });
    let first = member.ask(json!({ "do": "command", "id": "cmd-add-counted-1", "name": "sandbox_provider.add", "args": args }));
    assert_eq!(first["ok"], true, "{first}");
    let described = count();
    assert!(described >= 1, "described");
    let again = member.ask(json!({ "do": "command", "id": "cmd-add-counted-1", "name": "sandbox_provider.add", "args": args }));
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(again["result"]["replayed"], true, "{again}");
    assert_eq!(count(), described, "told again, the plugin is not run again");
    let ws = member.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    assert_eq!(ws["sandbox_providers"].as_array().map(Vec::len), Some(1), "{ws}");
    let provider = ws["sandbox_providers"][0]["id"].as_str().unwrap().to_owned();

    // A thread: asked of the member, and nothing runs before his yes.
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Curious", "harness": "a-harness" }));
    let id = pill_proto::ThreadId::parse(&thread).unwrap();
    let mut agent = connect_thread(&hub, &id, now);
    let before = count();
    let add = agent.ask(json!({ "do": "command", "name": "sandbox_provider.add", "args": { "kind": "custom", "plugin": plugin.to_str().unwrap(), "name": "Other" } }));
    assert_eq!(add["ok"], true, "{add}");
    assert!(add["result"]["output"]["ask"]["id"].is_string(), "the member is asked: {add}");
    let stop = agent.ask(json!({ "do": "command", "name": "sandbox.stop", "args": { "provider": provider, "sandbox": "sb-1", "kill": true } }));
    assert!(stop["result"]["output"]["ask"]["id"].is_string(), "the member is asked: {stop}");
    let token_made = agent.ask(json!({ "do": "command", "name": "node.join_token", "args": {} }));
    assert!(token_made["result"]["output"]["ask"]["id"].is_string(), "the member is asked: {token_made}");
    assert!(token_made["result"]["output"].get("token").is_none(), "no token for a thread: {token_made}");
    let moved = agent.ask(json!({ "do": "command", "name": "workspace.move_hub", "args": { "dest": { "kind": "new", "mode": "standalone" } } }));
    assert_eq!(moved["ok"], false, "{moved}");
    assert_eq!(count(), before, "no plugin ran for a thread");
    // The move's checks are a lazy tool since TP-2 (refused only to a sealed
    // compartment or a contact's conversation): an open thread reads them,
    // and checking starts no move.
    let checked = agent.ask(json!({ "do": "read", "name": "hub.move_preflight", "args": { "dest": { "kind": "new", "mode": "standalone" } } }));
    assert_eq!(checked["ok"], true, "{checked}");
    assert!(checked["result"]["checks"].is_array() && checked["result"]["plan"].is_array(), "{checked}");
    let ws = member.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    assert!(ws["hub_move"].is_null() && ws["moved_to"].is_null(), "a check moves nothing: {ws}");
    assert_eq!(count(), before, "nor does a check run a plugin");
    // Nor is it given sandboxes outside its project.
    let listed = agent.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": provider } }));
    assert_eq!(listed["ok"], false, "a thread outside any project sees no sandboxes: {listed}");
    assert_eq!(count(), before, "nor is the plugin asked for its list");
    // The member stops one: the plugin is asked once; told again, not again.
    let stopped = member.ask(json!({ "do": "command", "id": "cmd-stop-1", "name": "sandbox.stop", "args": { "provider": provider, "sandbox": "sb-1" } }));
    assert_eq!(stopped["ok"], true, "{stopped}");
    let after_stop = count();
    let stopped_again = member.ask(json!({ "do": "command", "id": "cmd-stop-1", "name": "sandbox.stop", "args": { "provider": provider, "sandbox": "sb-1" } }));
    assert_eq!(stopped_again["ok"], true, "{stopped_again}");
    assert_eq!(count(), after_stop, "a stop told again stops nothing again");
    hub.stop().await;
}

/// A sandbox plugin that notes each warm list it is asked for, and has
/// no sandboxes or bases: `NAME`, `OWNING` and `CALLS` are filled in.
#[cfg(unix)]
const WARM_PLUGIN: &str = r#"#!/bin/sh
case "$1" in
  describe) echo '{"api":1,"name":"NAME","fields":{"live_sandboxes":true,"warm_bases":true,"owning_thread":OWNING},"secrets":[]}' ;;
  list) echo '{"sandboxes":[],"next":null}' ;;
  warm) echo "warm" >>CALLS; echo '{"bases":[],"next":null}' ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

/// A project's thread asking for warm bases is told they are the member's
/// alone, even of a provider that reports owning threads (B99: it was told
/// the provider names no project); asking for live sandboxes of a provider
/// that names no project is still told that. A warm refusal asks no plugin.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_thread_is_told_warm_bases_are_the_members() {
    let scratch = Scratch::new("places-warm-thread");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let now = 1_900_000_000_000;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now));
    let config = pill_hub::Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    // Two plugins that note each warm list they are asked: one reports
    // owning threads, one does not. Only warm lists are counted: live ones
    // are also read (and kept 10 seconds) by the hub's own counting.
    let calls = scratch.dir.join("calls");
    let mut ids = Vec::new();
    for (name, owning) in [("Owning", true), ("Blind", false)] {
        let plugin = scratch.dir.join(format!("pill-sandbox-{}", name.to_lowercase()));
        let text = WARM_PLUGIN.replace("NAME", name).replace("OWNING", &owning.to_string()).replace("CALLS", &calls.display().to_string());
        std::fs::write(&plugin, text).unwrap();
        std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let added = member.ask(json!({ "do": "command", "name": "sandbox_provider.add", "args": { "kind": "custom", "plugin": plugin.to_str().unwrap(), "name": name } }));
        assert_eq!(added["ok"], true, "{added}");
    }
    let ws = member.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    for name in ["Owning", "Blind"] {
        let provider = ws["sandbox_providers"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap_or_else(|| panic!("{name}: {ws}"));
        assert_eq!(provider["fields"]["owning_thread"].as_bool().unwrap_or(false), name == "Owning", "{provider}");
        ids.push(provider["id"].as_str().unwrap().to_owned());
    }
    let (owning, blind) = (ids[0].clone(), ids[1].clone());
    let count = || std::fs::read_to_string(&calls).map(|t| t.lines().count()).unwrap_or(0);
    // Counted from here; the member's warm list at the end proves it counts.
    let before = count();
    let listed = || count() - before;

    // A thread in a project.
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Engineering" }));
    let thread = member.created("thread.create", json!({ "title": "Curious", "harness": "a-harness", "project": project }));
    let id = pill_proto::ThreadId::parse(&thread).unwrap();
    let mut agent = connect_thread(&hub, &id, now);

    // Warm, of the provider that reports owning threads: the member's alone.
    let warm = agent.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": owning, "list": "warm" } }));
    assert_eq!(warm["ok"], false, "{warm}");
    assert_eq!(refusal(&warm), "warm bases are workspace-wide, not per-project: only the member lists them (use list: \"live\" to see this project's active sandboxes)", "{warm}");
    // Warm, of the provider that names no project: not pointed to `live`.
    let warm = agent.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": blind, "list": "warm" } }));
    assert_eq!(warm["ok"], false, "{warm}");
    assert_eq!(refusal(&warm), "warm bases are workspace-wide, not per-project: only the member lists them, and Blind does not say which project a sandbox is for: a thread sees none of its sandboxes", "{warm}");
    // Live, of the provider that names no project: refused as before.
    let live = agent.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": blind, "list": "live" } }));
    assert_eq!(live["ok"], false, "{live}");
    assert_eq!(refusal(&live), "Blind does not say which project a sandbox is for: a thread sees none of its sandboxes", "{live}");
    assert_eq!(listed(), 0, "no plugin was asked for a warm list it refused");
    // Live, of the provider that reports owning threads: its project's.
    let own = agent.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": owning, "list": "live" } }));
    assert_eq!(own["ok"], true, "{own}");
    assert_eq!(own["result"]["projects"], json!([project]), "kept to its project: {own}");
    // The member still lists warm bases.
    let members = member.ask(json!({ "do": "read", "name": "sandboxes.list", "args": { "provider": owning, "list": "warm" } }));
    assert_eq!(members["ok"], true, "{members}");
    assert_eq!(listed(), 1, "the member's warm list asked the plugin once");

    // A thread's live list is told whose each job sandbox of its own
    // project is, as the member's is, and nothing of another project's:
    // with the hub's job ledger and boat.dev-named sandboxes of two
    // projects there, the member reads titles, kinds and jobs of both; the
    // thread its own project's sandbox alone, bound to its own job (kind,
    // job, command, thread and title) and found by that job's id, and no
    // name, title or job of the other's.
    let other = member.created("project.create", json!({ "name": "Elsewhere" }));
    let theirs = member.created("thread.create", json!({ "title": "Their secret plan", "harness": "a-harness", "project": other }));
    let list = format!(
        "#!/bin/sh\ncase \"$1\" in\n  describe) echo '{{\"api\":1,\"name\":\"Named\",\"fields\":{{\"live_sandboxes\":true,\"owning_thread\":true}},\"secrets\":[]}}' ;;\n  list) echo '{{\"sandboxes\":[{{\"id\":\"bx_mine\",\"name\":\"pill-{thread}\",\"thread\":\"{thread}\",\"project\":\"Engineering\"}},{{\"id\":\"bx_theirs\",\"name\":\"pill-{theirs}\",\"thread\":\"{theirs}\",\"project\":\"Elsewhere\"}}],\"next\":null}}' ;;\n  *) echo '{{\"error\":{{\"code\":\"unsupported\"}}}}'; exit 3 ;;\nesac\n"
    );
    let named = scratch.dir.join("pill-sandbox-named");
    std::fs::write(&named, list).unwrap();
    std::fs::set_permissions(&named, std::fs::Permissions::from_mode(0o755)).unwrap();
    let added = member.ask(json!({ "do": "command", "name": "sandbox_provider.add", "args": { "kind": "custom", "plugin": named.to_str().unwrap(), "name": "Named" } }));
    assert_eq!(added["ok"], true, "{added}");
    let ws = member.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    let named_id = ws["sandbox_providers"].as_array().unwrap().iter().find(|p| p["name"] == "Named").unwrap()["id"].as_str().unwrap().to_owned();
    // A job of each thread, in the record; their sandboxes in the ledger,
    // written once the hub runs (what a start finds is destroyed then).
    let mine = member.created("job.start", json!({ "thread": thread, "command": "echo mine", "notify_on_end": false }));
    let their_job = member.created("job.start", json!({ "thread": theirs, "command": "echo theirs", "notify_on_end": false }));
    std::fs::write(data.join("sandbox-jobs.json"), json!([{ "provider": named_id, "sandbox": "bx_mine", "job": mine }, { "provider": named_id, "sandbox": "bx_theirs", "job": their_job }]).to_string()).unwrap();
    let as_member = member.get("read", json!({ "name": "sandboxes.list", "args": { "provider": named_id, "list": "live" } }));
    let theirs_item = as_member["items"].as_array().unwrap().iter().find(|i| i["id"] == "bx_theirs").cloned().unwrap_or_default();
    assert_eq!((theirs_item["kind"].as_str(), theirs_item["job"].as_str(), theirs_item["thread_title"].as_str()), (Some("job"), Some(their_job.as_str()), Some("Their secret plan")), "the member's is enriched: {as_member}");
    let live = |agent: &mut Client, q: Option<&str>| {
        let mut args = json!({ "provider": named_id, "list": "live" });
        if let Some(q) = q {
            args["q"] = json!(q);
        }
        let answer = agent.ask(json!({ "do": "read", "name": "sandboxes.list", "args": args }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"].clone()
    };
    let as_thread = live(&mut agent, None);
    assert_eq!(
        as_thread["items"],
        json!([{ "id": "bx_mine", "name": format!("pill-{thread}"), "thread": thread, "project": "Engineering", "kind": "job", "job": mine, "job_name": "echo mine", "thread_title": "Curious" }]),
        "its own, bound to its own job: {as_thread}"
    );
    // Found by its own job's id; never by the other's.
    let found = live(&mut agent, Some(&mine));
    assert_eq!((found["total"].as_u64(), found["items"][0]["id"].as_str()), (Some(1), Some("bx_mine")), "{found}");
    let not_found = live(&mut agent, Some(&their_job));
    assert_eq!(not_found["total"].as_u64(), Some(0), "{not_found}");
    for said in [as_thread.to_string(), found.to_string(), not_found.to_string()] {
        for leak in ["bx_theirs", "Their secret plan", theirs.as_str(), "Elsewhere", "echo theirs", "running"] {
            assert!(!said.contains(leak), "{leak} told to a thread: {said}");
        }
    }
    assert!(!as_thread.to_string().contains(their_job.as_str()), "their job told to a thread: {as_thread}");
    hub.stop().await;
}

/// A list naming no provider asks every one in reach: the heavy jobs one,
/// whose plugin prints its key back, is named with why and its key never
/// shown, beside the sandboxes of the others, whether they keep a project by
/// its name or its id. Named itself, or alone with others that fail, it is
/// an error that says whose it is.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_of_no_provider_names_the_one_that_fails_beside_the_others() {
    const KEY: &str = "leaky-key-0123456789";
    let scratch = Scratch::new("places-list-several");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let now = 1_900_000_000_000;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now));
    let config = pill_hub::Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Engineering" }));
    let thread = member.created("thread.create", json!({ "title": "Curious", "harness": "a-harness", "project": project }));
    let mut agent = connect_thread(&hub, &pill_proto::ThreadId::parse(&thread).unwrap(), now);

    hub.keys.put_secret("leaky-key", KEY, now).unwrap();
    let item = |id: &str, project: &str| json!({ "id": id, "project": project }).to_string();
    // While this is there, every plugin's list fails.
    let down = scratch.dir.join("down");
    std::fs::write(&down, "").unwrap();
    let mut add = |name: &str, list: String, args: Value| {
        let plugin = scratch.dir.join(format!("pill-sandbox-{}", name.to_lowercase()));
        let text = format!(
            "#!/bin/sh\ncase \"$1\" in\n  describe) echo '{{\"api\":1,\"name\":\"{name}\",\"fields\":{{\"live_sandboxes\":true,\"owning_thread\":true,\"image\":true}},\"secrets\":[]}}' ;;\n  list) if [ -f '{}' ]; then echo '{{\"error\":{{\"code\":\"busy\",\"message\":\"try later\"}}}}'; exit 1; fi; {list} ;;\n  *) echo '{{\"error\":{{\"code\":\"unsupported\"}}}}'; exit 3 ;;\nesac\n",
            down.display()
        );
        std::fs::write(&plugin, text).unwrap();
        std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut all = json!({ "kind": "custom", "plugin": plugin.to_str().unwrap(), "name": name });
        all.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        member.done("sandbox_provider.add", all);
        let ws = member.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
        ws["sandbox_providers"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap_or_else(|| panic!("{name}: {ws}"))["id"].as_str().unwrap().to_owned()
    };
    let echo = |items: String| format!("echo '{{\"sandboxes\":[{items}],\"next\":null}}'");
    // Some of the project's under its name, one under its id.
    let by_name = add("ByName", echo(format!("{},{},{}", item("sb-name", "Engineering"), item("sb-other", "Elsewhere"), item("sb-both", &project))), json!({}));
    let leaky = add("Leaky", "echo \"{\\\"sandboxes\\\":[{\\\"id\\\":\\\"sb-leak\\\",\\\"image\\\":\\\"$PILL_SANDBOX_CREDENTIAL\\\"}],\\\"next\\\":null}\"".into(), json!({ "credential": "leaky-key", "use_for_heavy_jobs": true }));
    let by_id = add("ById", echo(item("sb-id", &project)), json!({}));

    let list = |client: &mut Client, args: Value| client.ask(json!({ "do": "read", "name": "sandboxes.list", "args": args }));
    let why = "Leaky could not list its sandboxes: list: the plugin printed its secret back: its answer was dropped";
    let providers = json!([{ "id": by_name, "name": "ByName" }, { "id": leaky, "name": "Leaky", "error": why }, { "id": by_id, "name": "ById" }]);

    // All of them failing is an error naming each. (First, as a list that
    // failed is not kept, and one that answered is.)
    for client in [&mut agent, &mut member] {
        let none = list(client, json!({}));
        assert_eq!(none["ok"], false, "{none}");
        for name in ["ByName", "Leaky", "ById"] {
            assert!(refusal(&none).contains(&format!("{name} could not list its sandboxes: list: try later")), "{none}");
        }
    }
    std::fs::remove_file(&down).unwrap();

    // A thread: its own project's of both that answered.
    let said = list(&mut agent, json!({}));
    assert_eq!(said["ok"], true, "{said}");
    assert_eq!(said["result"]["providers"], providers, "{said}");
    assert_eq!(said["result"]["items"], json!([{ "id": "sb-name", "project": "Engineering", "provider": by_name }, { "id": "sb-both", "project": project, "provider": by_name }, { "id": "sb-id", "project": project, "provider": by_id }]), "{said}");
    assert_eq!((said["result"]["total"].as_u64(), &said["result"]["projects"]), (Some(3), &json!([project])), "{said}");
    assert!(!said.to_string().contains(KEY) && !said.to_string().contains("Elsewhere") && !said.to_string().contains("sb-other"), "{said}");
    let found = list(&mut agent, json!({ "q": "sb-id" }));
    assert_eq!((found["result"]["total"].as_u64(), &found["result"]["items"][0]["provider"]), (Some(1), &json!(by_id)), "{found}");

    // The member: every one's.
    let all = list(&mut member, json!({}));
    assert_eq!(all["result"]["providers"], providers, "{all}");
    assert_eq!((all["result"]["total"].as_u64(), all["result"]["running"].as_u64()), (Some(4), Some(4)), "{all}");
    assert!(!all.to_string().contains(KEY), "{all}");

    // Named: one that answers is as ever, one that fails says whose it is.
    let one = list(&mut agent, json!({ "provider": by_id }));
    assert!(one["result"]["providers"].is_null() && one["result"]["items"][0]["provider"].is_null(), "{one}");
    assert_eq!((&one["result"]["items"], &one["result"]["projects"]), (&json!([{ "id": "sb-id", "project": project }]), &json!([project])), "{one}");
    // One with some under each word: both, once each, and never another's.
    let both = list(&mut agent, json!({ "provider": by_name }));
    assert_eq!((&both["result"]["items"], &both["result"]["projects"]), (&json!([{ "id": "sb-name", "project": "Engineering" }, { "id": "sb-both", "project": project }]), &json!(["Engineering", project])), "{both}");
    for (q, total) in [("sb-name", 1), ("sb-both", 1), ("sb", 2), ("sb-other", 0)] {
        let found = list(&mut agent, json!({ "provider": by_name, "q": q }));
        assert_eq!(found["result"]["total"], total, "{q}: {found}");
        assert!(!found.to_string().contains("Elsewhere"), "{q}: {found}");
    }
    for client in [&mut agent, &mut member] {
        assert_eq!(refusal(&list(client, json!({ "provider": leaky }))), why);
    }
    hub.stop().await;
}

/// A list naming no provider waits for none that hangs: it is named with
/// why beside the sandboxes of one that answers. And a thread is told
/// nothing of a provider whose reach leaves its work out, neither one that
/// lists a sandbox under the thread's own project nor one that fails, though
/// both are there for the member.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_of_no_provider_waits_for_none_that_hangs_and_names_none_out_of_reach() {
    let scratch = Scratch::new("places-list-hangs");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let now = 1_900_000_000_000;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now));
    let mut config = pill_hub::Config::at(&data);
    // Long enough for a plugin that answers, however busy the machine is.
    config.sandbox_list_each_ms = 3_000;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Engineering" }));
    let other = member.created("project.create", json!({ "name": "Elsewhere" }));
    let thread = member.created("thread.create", json!({ "title": "Curious", "harness": "a-harness", "project": project }));
    let mut agent = connect_thread(&hub, &pill_proto::ThreadId::parse(&thread).unwrap(), now);

    // Stuck hangs once this is there, and until then its list fails (one that
    // failed is not kept): each provider added has them all counted, and
    // would wait for one that hangs.
    let hang = scratch.dir.join("hang");
    let mut ids = Vec::new();
    for (name, list) in [
        ("Prompt", r#"echo '{"sandboxes":[{"id":"sb-prompt","project":"Engineering"}],"next":null}'"#),
        ("Stuck", r#"if [ -f 'HANG' ]; then sleep 60; fi; echo '{"error":{"code":"busy","message":"not yet"}}'; exit 1"#),
        ("Walled", r#"echo '{"sandboxes":[{"id":"sb-walled","project":"Engineering"}],"next":null}'"#),
        ("Broken", r#"echo '{"error":{"code":"busy","message":"out of order"}}'; exit 1"#),
    ] {
        let plugin = scratch.dir.join(format!("pill-sandbox-{}", name.to_lowercase()));
        let text = r#"#!/bin/sh
case "$1" in
  describe) echo '{"api":1,"name":"NAME","fields":{"live_sandboxes":true,"owning_thread":true},"secrets":[]}' ;;
  list) LIST ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;
        std::fs::write(&plugin, text.replace("NAME", name).replace("LIST", list).replace("HANG", &hang.display().to_string())).unwrap();
        std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
        member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin.to_str().unwrap(), "name": name }));
        let ws = member.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
        ids.push(ws["sandbox_providers"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap_or_else(|| panic!("{name}: {ws}"))["id"].as_str().unwrap().to_owned());
    }
    let [prompt, stuck, walled, broken] = &ids[..] else { panic!("{ids:?}") };
    let elsewhere = json!({ "projects": { "kind": "only", "projects": [other] }, "threads": { "kind": "none" } });
    for provider in [walled, broken] {
        member.done("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": provider }, "reach": elsewhere, "force": true }));
    }

    std::fs::write(&hang, "").unwrap();

    let list = |client: &mut Client| {
        let asked = std::time::Instant::now();
        let said = client.ask(json!({ "do": "read", "name": "sandboxes.list", "args": {} }));
        assert!(asked.elapsed() < std::time::Duration::from_secs(20), "never held by the one that hangs: {:?}", asked.elapsed());
        assert_eq!(said["ok"], true, "{said}");
        said["result"].clone()
    };
    let late = "Stuck could not list its sandboxes: list: no answer within 3 s";

    // The thread: the two in reach, and no word of the others.
    let said = list(&mut agent);
    assert_eq!(said["providers"], json!([{ "id": prompt, "name": "Prompt" }, { "id": stuck, "name": "Stuck", "error": late }]), "{said}");
    assert_eq!(said["items"], json!([{ "id": "sb-prompt", "project": "Engineering", "provider": prompt }]), "{said}");
    for hidden in ["Walled", "Broken", "sb-walled", "out of order", walled.as_str(), broken.as_str()] {
        assert!(!said.to_string().contains(hidden), "{hidden} told to a thread out of its reach: {said}");
    }

    // The member: all four, so both were there to be told of.
    let said = list(&mut member);
    assert_eq!(
        said["providers"],
        json!([{ "id": prompt, "name": "Prompt" }, { "id": stuck, "name": "Stuck", "error": late }, { "id": walled, "name": "Walled" }, { "id": broken, "name": "Broken", "error": "Broken could not list its sandboxes: list: out of order" }]),
        "{said}"
    );
    assert!(said["items"].as_array().unwrap().iter().any(|i| i["id"] == "sb-walled" && i["provider"] == json!(walled)), "{said}");
    hub.stop().await;
}

/// Adding or changing a provider waits for every other to describe itself
/// and be counted, a few at once and each only so long: with several that
/// hang it takes as long as one does, the new one is counted all the same,
/// and one that hangs keeps the count it had.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_provider_is_added_and_changed_without_waiting_for_each_that_hangs() {
    let scratch = Scratch::new("places-count-hangs");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(1_900_000_000_000));
    let mut config = pill_hub::Config::at(&data);
    // Long enough for a plugin that answers, however busy the machine is.
    config.sandbox_count_within_ms = 3_000;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    // Once this is there, a Stuck neither describes itself nor counts.
    let hang = scratch.dir.join("hang");
    let write = |name: &str, active: u32| {
        let text = r#"#!/bin/sh
case "$0" in *stuck*) if [ -f 'HANG' ]; then exec sleep 60; fi ;; esac
case "$1" in
  describe) echo '{"api":1,"name":"NAME","fields":{"active_count":true},"secrets":[]}' ;;
  count) echo '{"active":ACTIVE}' ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;
        let text = text.replace("NAME", name).replace("ACTIVE", &active.to_string()).replace("HANG", &hang.display().to_string());
        script(&scratch.dir, &format!("pill-sandbox-{}", name.to_lowercase()), &text)
    };
    let stuck: Vec<String> = (0..4).map(|n| write(&format!("Stuck{n}"), 7)).collect();
    for plugin in &stuck {
        member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin }));
        assert_eq!(provider_of(&mut member, plugin)["count"], 7);
    }
    std::fs::write(&hang, "").unwrap();

    // One that hangs holds it up 5 s as it is described and 3 s as it is
    // counted: 8 s for all four at once, 32 s one after another.
    let most = std::time::Duration::from_secs(20);
    let prompt = write("Prompt", 2);
    let asked = std::time::Instant::now();
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": prompt }));
    assert!(asked.elapsed() < most, "added without waiting for each: {:?}", asked.elapsed());
    let added = provider_of(&mut member, &prompt);
    assert_eq!(added["count"], 2, "counted as it was added: {added}");

    write("Prompt", 3);
    let asked = std::time::Instant::now();
    member.done("sandbox_provider.update", json!({ "provider": added["id"], "name": "Prompter" }));
    assert!(asked.elapsed() < most, "changed without waiting for each: {:?}", asked.elapsed());
    let changed = provider_of(&mut member, &prompt);
    assert_eq!((&changed["name"], &changed["count"]), (&json!("Prompter"), &json!(3)), "{changed}");
    for plugin in &stuck {
        let kept = provider_of(&mut member, plugin);
        assert_eq!((&kept["count"], &kept["fields"]), (&json!(7), &json!({ "active_count": true })), "{kept}");
    }
    hub.stop().await;
}

/// A heavy job's sandbox its provider lists and no job of the record names
/// (left as the hub restarted while it was being made) is destroyed by the
/// thread it was made for, once; to a thread of another project, and once
/// gone, it is not there, in the words said of one that never was. A
/// thread's own sandbox, which its provider calls no job's, is not reached.
/// A provider whose reach leaves the thread's work out since is never its
/// default nor named to it, though its own sandbox there is still its to
/// destroy.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_left_being_made_is_destroyed_by_its_thread_alone() {
    let scratch = Scratch::new("places-orphan-sandbox");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let now = 1_900_000_000_000;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now));
    let config = pill_hub::Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    // A provider whose sandboxes are the files of a folder, each its item.
    let boxes = scratch.dir.join("boxes");
    std::fs::create_dir_all(&boxes).unwrap();
    let plugin = scratch.dir.join("pill-sandbox-left");
    let text = r#"#!/bin/sh
c="$1"; shift
case "$c" in
  describe) echo '{"api":1,"name":"Left","fields":{"live_sandboxes":true,"owning_thread":true,"stop_action":true},"secrets":[]}' ;;
  list) if [ -f "BOXES.down" ]; then echo '{"error":{"code":"busy","message":"try later"}}'; exit 1; fi; s=""; for f in BOXES/*; do if [ -f "$f" ]; then s="$s${s:+,}$(cat "$f")"; fi; done; echo "{\"sandboxes\":[$s],\"next\":null}" ;;
  status) if [ -f "BOXES/$2" ]; then echo "{\"id\":\"$2\",\"state\":\"running\"}"; else echo '{"error":{"code":"not_found","message":"gone"}}'; exit 1; fi ;;
  destroy) rm -f "BOXES/$2"; echo "{\"id\":\"$2\",\"state\":\"destroyed\"}" ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;
    std::fs::write(&plugin, text.replace("BOXES", &boxes.display().to_string())).unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let added = member.ask(json!({ "do": "command", "name": "sandbox_provider.add", "args": { "kind": "custom", "plugin": plugin.to_str().unwrap(), "name": "Left" } }));
    assert_eq!(added["ok"], true, "{added}");
    let ws = member.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].clone();
    let provider = ws["sandbox_providers"][0]["id"].clone();

    member.harness("a-harness");
    let speaking = |member: &mut Client, name: &str| {
        let project = member.created("project.create", json!({ "name": name }));
        let thread = member.created("thread.create", json!({ "title": name, "harness": "a-harness", "project": project }));
        let client = connect_thread(&hub, &pill_proto::ThreadId::parse(&thread).unwrap(), now);
        (project, thread, client)
    };
    let (_, thread, mut agent) = speaking(&mut member, "Engineering");
    let (elsewhere, _, mut stranger) = speaking(&mut member, "Elsewhere");
    let left = |id: &str, item: Value| std::fs::write(boxes.join(id), item.to_string()).unwrap();
    left("bx_left", json!({ "id": "bx_left", "name": format!("pill-{thread}"), "thread": thread, "kind": "job" }));
    left("bx_own", json!({ "id": "bx_own", "name": format!("pill-{thread}"), "thread": thread }));
    let destroy = |client: &mut Client, id: &str| client.ask(json!({ "do": "read", "name": "sandbox.destroy", "args": { "sandbox": id } }));
    let not_here = |id: &str| format!("no sandbox a job of yours kept is `{id}` (`sandbox`, as its job said: `kept <id>`)");
    for id in ["bx_left", "bx_own", "bx_none"] {
        let said = destroy(&mut stranger, id);
        assert_eq!((said["ok"].as_bool(), refusal(&said)), (Some(false), not_here(id)), "{said}");
    }
    for id in ["bx_own", "bx_none"] {
        let said = destroy(&mut agent, id);
        assert_eq!((said["ok"].as_bool(), refusal(&said)), (Some(false), not_here(id)), "{said}");
    }
    let said = destroy(&mut agent, "bx_left");
    assert_eq!(said["result"], json!({ "sandbox": "bx_left", "provider": provider, "job": null, "destroyed": true, "was_there": true, "orphaned": true }), "{said}");
    assert!(!boxes.join("bx_left").exists() && boxes.join("bx_own").exists());
    let again = destroy(&mut agent, "bx_left");
    assert_eq!((again["ok"].as_bool(), refusal(&again)), (Some(false), not_here("bx_left")), "{again}");
    // One under an id from before ids were held to what shows is let go of
    // too, and another's is said not there in plain text.
    let old = "bx_\u{202E}old\u{200B}";
    left(old, json!({ "id": old, "name": format!("pill-{thread}"), "thread": thread, "kind": "job" }));
    let said = destroy(&mut stranger, old);
    assert_eq!((said["ok"].as_bool(), refusal(&said)), (Some(false), not_here("bx_\\u{202e}old\\u{200b}")), "{said}");
    let said = destroy(&mut agent, old);
    assert_eq!((said["result"]["sandbox"].as_str(), said["result"]["destroyed"].as_bool()), (Some(old), Some(true)), "{said}");
    assert!(!boxes.join(old).exists());

    // Its reach narrowed to the other project since.
    left("bx_late", json!({ "id": "bx_late", "name": format!("pill-{thread}"), "thread": thread, "kind": "job" }));
    let only = json!({ "projects": { "kind": "only", "projects": [elsewhere] }, "threads": { "kind": "none" } });
    let narrowed = member.ask(json!({ "do": "command", "name": "reach.set", "args": { "target": { "kind": "sandbox_provider", "provider": provider }, "reach": only, "force": true } }));
    assert_eq!(narrowed["ok"], true, "{narrowed}");
    let on = |client: &mut Client, id: &str| client.ask(json!({ "do": "read", "name": "sandbox.destroy", "args": { "sandbox": id, "provider": provider } }));
    let said = destroy(&mut agent, "bx_late");
    assert!(said["ok"] == false && refusal(&said).starts_with(&not_here("bx_late")) && !said.to_string().contains("Left") && !said.to_string().contains(provider.as_str().unwrap()), "no default, and never named: {said}");
    let down = scratch.dir.join("boxes.down");
    std::fs::write(&down, "").unwrap();
    let said = on(&mut agent, "bx_late");
    assert_eq!((said["ok"].as_bool(), refusal(&said)), (Some(false), not_here("bx_late")), "nor by its trouble: {said}");
    let said = on(&mut stranger, "bx_late");
    assert!(refusal(&said).starts_with("Left could not list its sandboxes"), "in reach: said why: {said}");
    std::fs::remove_file(&down).unwrap();
    let said = on(&mut stranger, "bx_late");
    assert_eq!((said["ok"].as_bool(), refusal(&said)), (Some(false), not_here("bx_late")), "in reach, and not its own: {said}");
    let said = on(&mut agent, "bx_late");
    assert_eq!((said["result"]["destroyed"].as_bool(), said["result"]["orphaned"].as_bool()), (Some(true), Some(true)), "its own still: {said}");
    assert!(!boxes.join("bx_late").exists());
    hub.stop().await;
}

/// A thread asking for one unknown sandbox after another to be destroyed has
/// the provider's list read once, and once more for one it may not show yet,
/// never once each. One the kept list shows is destroyed with no other read.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unknown_orphan_ids_never_cost_a_provider_a_list_each() {
    let scratch = Scratch::new("places-orphan-lists");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let now = 1_900_000_000_000;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now));
    let config = pill_hub::Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Engineering" }));
    let thread = member.created("thread.create", json!({ "title": "Looping", "harness": "a-harness", "project": project }));
    let mut agent = connect_thread(&hub, &pill_proto::ThreadId::parse(&thread).unwrap(), now);

    // One sandbox, the thread's job's, until it is destroyed; each `list` noted.
    let (calls, left) = (scratch.dir.join("lists"), scratch.dir.join("left"));
    std::fs::write(&left, "").unwrap();
    let plugin = scratch.dir.join("pill-sandbox-counted");
    let text = r#"#!/bin/sh
c="$1"; shift
case "$c" in
  describe) echo '{"api":1,"name":"Counted","fields":{"live_sandboxes":true,"owning_thread":true,"stop_action":true},"secrets":[]}' ;;
  list) echo list >> "CALLS"; s=""; if [ -f "LEFT" ]; then s='{"id":"bx_left","name":"pill-THREAD","thread":"THREAD","kind":"job"}'; fi; echo "{\"sandboxes\":[$s],\"next\":null}" ;;
  status) echo "{\"id\":\"$2\",\"state\":\"running\"}" ;;
  destroy) rm -f "LEFT"; echo "{\"id\":\"$2\",\"state\":\"destroyed\"}" ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;
    std::fs::write(&plugin, text.replace("CALLS", &calls.display().to_string()).replace("LEFT", &left.display().to_string()).replace("THREAD", &thread)).unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let added = member.ask(json!({ "do": "command", "name": "sandbox_provider.add", "args": { "kind": "custom", "plugin": plugin.to_str().unwrap(), "name": "Counted" } }));
    assert_eq!(added["ok"], true, "{added}");

    let listed = || std::fs::read_to_string(&calls).map(|t| t.lines().count()).unwrap_or(0);
    let before = listed();
    let mut destroy = |id: &str| agent.ask(json!({ "do": "read", "name": "sandbox.destroy", "args": { "sandbox": id } }));
    let began = std::time::Instant::now();
    for n in 0..12 {
        let id = format!("bx_none_{n}");
        let said = destroy(&id);
        assert_eq!((said["ok"].as_bool(), refusal(&said)), (Some(false), format!("no sandbox a job of yours kept is `{id}` (`sandbox`, as its job said: `kept <id>`)")), "{said}");
        if n == 0 {
            assert_eq!(listed() - before, 1, "none kept: read once, and not again for the one it does not show");
        }
    }
    // Two within the 10 s a list is kept; two more for each 10 s it took.
    let most = 2 * (1 + began.elapsed().as_secs() as usize / 10);
    let asked = listed() - before;
    assert!((1..=most).contains(&asked), "{asked} lists for 12 unknown ids in {:?}", began.elapsed());
    let said = destroy("bx_left");
    assert_eq!((said["result"]["destroyed"].as_bool(), said["result"]["orphaned"].as_bool()), (Some(true), Some(true)), "{said}");
    assert!(!left.exists());
    let most = 2 * (1 + began.elapsed().as_secs() as usize / 10);
    assert!(listed() - before <= most, "found in the list it had");
    hub.stop().await;
}

/// A hub `pill-watchdog` runs is handed the folder of binaries it swaps
/// (`PILL_HUB_INSTALL_DIR`), never `PILL_HUB_INSTALL`: adding a machine and
/// a move still hand out the install command, not a folder on this one.
#[test]
fn a_hub_the_watchdog_runs_still_hands_out_the_install_command() {
    let scratch = Scratch::new("places-watchdog-install");
    let folder = "/Applications/Pill.app/Contents/MacOS";
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_INSTALL_DIR", folder), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = hub.client();

    let joining = client.done("node.join_token", json!({}))["output"].clone();
    let install = joining["install"].as_str().expect("the install command");
    assert!(install.contains("pill.dev/install.sh") && install.ends_with("| bash -s -- --cli-only") && !install.contains("--verify") && !install.contains("| sh"), "{joining}");
    assert!(!install.contains(folder), "{joining}");

    let moving = client.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } }))["output"].clone();
    let install = moving["install"].as_str().expect("the install command");
    assert!(install.contains("pill.dev/install.sh") && install.ends_with("| bash -s -- --cli-only") && !install.contains("--verify") && !install.contains("| sh"), "{moving}");
    assert!(!install.contains(folder), "{moving}");
}

/// A paired node's skill kept, by a hub from before credentials were
/// refused, with a user name, token or password in its address: once the
/// hub starts again, `places.list`, the node's row and the record's own
/// copy say it with the user part cut, and a clean address beside it as it
/// was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_skill_address_kept_with_credentials_is_cut_when_the_hub_starts() {
    let scratch = Scratch::new("places-skill-userinfo");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let (laptop, _) = hub.pair("My laptop");
    hub.stop();
    let kept = json!([
        { "name": "private-kit", "from": "https://user:s3cret-hub-a@github.com/org/repo.git", "on": true },
        { "name": "slashes-kit", "from": "https:///user:s3cret-hub-b@git.example/repo.git", "on": true },
        { "name": "clean-kit", "from": "https://github.com/org/repo.git", "on": true },
        { "name": "local-kit", "from": "/local/path", "on": true },
    ]);
    let db_path = hub.data.join("record.db");
    {
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.execute("UPDATE r_node SET body = json_set(body, '$.skills', json(?1)) WHERE id = ?2", rusqlite::params![kept.to_string(), laptop]).unwrap();
        // A place that runs its threads on the node is that machine's one
        // row in `places.list`, with its own skills: kept the same way.
        db.execute("UPDATE r_place SET body = json_set(body, '$.skills', json(?1)) WHERE json_extract(body, '$.node') = ?2", rusqlite::params![kept.to_string(), laptop]).unwrap();
    }
    hub.start_again();
    let mut client = hub.client();
    let secrets = ["s3cret-hub-a", "s3cret-hub-b"];
    let row = wait("the kept address cut", QUICK, || {
        let row = client.get("row", json!({ "kind": "node", "id": laptop }))["row"].clone();
        (row["skills"][0]["from"] == "https://***@github.com/org/repo.git").then_some(row)
    });
    let froms: Vec<&str> = row["skills"].as_array().unwrap().iter().map(|s| s["from"].as_str().unwrap()).collect();
    assert_eq!(froms, ["https://***@github.com/org/repo.git", "https:///***@git.example/repo.git", "https://github.com/org/repo.git", "/local/path"], "{row}");
    let places = client.get("read", json!({ "name": "places.list" })).to_string();
    assert!(places.contains("https://***@github.com/org/repo.git") && places.contains("https://github.com/org/repo.git"), "{places}");
    let db = rusqlite::Connection::open(&db_path).unwrap();
    let mut stored: String = db.query_row("SELECT body FROM r_node WHERE id = ?1", [laptop.as_str()], |r| r.get(0)).unwrap();
    let places_kept: Vec<String> = db.prepare("SELECT body FROM r_place").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    stored.extend(places_kept);
    for secret in secrets {
        assert!(!row.to_string().contains(secret), "{secret} in the node's row");
        assert!(!places.contains(secret), "{secret} in places.list");
        assert!(!stored.contains(secret), "{secret} kept in the record");
    }
}

/// A screen that shows `token`: its first answer, paired at once or why
/// not. A wait for an approval is no answer here.
async fn pair_at_once(address: &str, token: &str, hub_key: &str, name: &str) -> Result<pill_proto::client::Paired, String> {
    let mut feed = Feed::dial(address).await;
    feed.say(json!({ "t": "pair", "token": token, "name": name, "hub_key": hub_key, "os": "iPadOS 26", "client": "Pill" })).await;
    match feed.next().await {
        Some(FeedFrame::Paired(paired)) => Ok(paired),
        Some(FeedFrame::Bye(bye)) => Err(bye.reason),
        Some(FeedFrame::PairWaiting(_)) => Err("waits for an approval".into()),
        other => panic!("not an answer to pairing: {other:?}"),
    }
}

/// A hub in review mode (`PILL_HUB_REVIEW_MODE=1`) lets the screens that
/// show its reviewer link in at once, as a member who is no owner, up to
/// the link's uses; a plain link there still waits fifteen minutes at most
/// for an approval. Started again as a normal hub on the same folder, the
/// reviewer link is revoked at start with the screens it let in (their
/// tokens refused at hello), every screen showing it refused, a plain link
/// is single-use and waits for its member, and one address's pairing
/// tries are bounded, as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_hub_pairs_reviewers_at_once_and_a_normal_hub_refuses_its_link() {
    const TOKEN: &str = "pd_0123456789abcdef0123456789abcdef0123";
    let scratch = Scratch::new("places-review");
    let review = [("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_REVIEW_MODE", "1"), ("PILL_HUB_REVIEW_TOKEN", TOKEN), ("PILL_HUB_REVIEW_MAX_USES", "2")];
    let mut hub = HubProcess::start(&scratch.dir, &review);
    let mut client = hub.client();
    let address = client.get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();
    let key = client.done("device.pair_link", json!({}))["output"]["hub_key"].as_str().unwrap().to_owned();
    assert!(!hub.log_tail().contains(TOKEN), "the token is never in the hub's log");

    let ws = workspace(&mut client);
    let reviewer_links: Vec<&Value> = ws["enrollments"].as_array().unwrap().iter().filter(|e| e["review"] == true).collect();
    assert_eq!(reviewer_links.len(), 1, "{ws}");
    let made = reviewer_links[0]["made_at"].as_i64().unwrap();
    assert_eq!(reviewer_links[0]["expires_at"].as_i64().unwrap() - made, 30 * pill_proto::DAY_MS, "30 days unless said");
    let members = client.get("rows", json!({ "kind": "member" }));
    let reviewer = members.as_array().unwrap().iter().map(|r| &r["row"]).find(|m| m["name"] == "App Review").expect("the reviewer").clone();
    assert_eq!(reviewer["role"], "member", "{reviewer}");

    // Two screens, each paired at once as the reviewer, then no more.
    let iphone = pair_at_once(&address, TOKEN, &key, "iPhone").await.expect("paired at once");
    let ipad = pair_at_once(&address, TOKEN, &key, "iPad").await.expect("paired at once");
    for paired in [&iphone, &ipad] {
        assert_eq!(paired.member.as_str(), reviewer["id"].as_str().unwrap());
        assert_ne!(paired.member.as_str(), hub.owner);
    }
    let third = pair_at_once(&address, TOKEN, &key, "Pixel").await.expect_err("past its uses");
    assert!(third.contains("expired or was used"), "{third}");
    let mut feed = Feed::dial(&address).await;
    feed.say(json!({ "t": "hello", "token": iphone.token })).await;
    let welcome = feed.until("a welcome", |f| match f {
        FeedFrame::Welcome(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(welcome.device.as_deref(), Some(iphone.device.as_str()));
    drop(feed);

    // A plain link on the review hub still waits for its member.
    let plain = client.done("device.pair_link", json!({}))["output"].clone();
    assert!(plain["expires_at"].as_i64().unwrap() - now_ms() <= pill_proto::JOIN_TOKEN_MS, "{plain}");
    let waits = pair_at_once(&address, plain["token"].as_str().unwrap(), &key, "Laptop").await.expect_err("it waits");
    assert_eq!(waits, "waits for an approval");

    // The same folder, as a normal hub: the reviewer link is revoked at
    // start and refused, and the screens it let in go with it.
    hub.stop();
    drop(client);
    let normal = HubProcess::start_on(&scratch.dir, hub.data.clone(), &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = normal.client();
    let address = client.get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();
    let ws = workspace(&mut client);
    assert!(ws["enrollments"].as_array().unwrap().iter().filter(|e| e["review"] == true).all(|e| e["revoked"] == true), "{ws}");
    let refused = pair_at_once(&address, TOKEN, &key, "Pixel").await.expect_err("a normal hub refuses it");
    assert!(refused.contains("expired or was used"), "{refused}");
    let devices = client.get("rows", json!({ "kind": "device" }));
    for paired in [&iphone, &ipad] {
        let row = devices.as_array().unwrap().iter().map(|r| &r["row"]).find(|d| d["id"] == paired.device.as_str()).unwrap_or_else(|| panic!("{devices}"));
        assert_eq!(row["revoked"], true, "{row}");
        let mut feed = Feed::dial(&address).await;
        feed.say(json!({ "t": "hello", "token": paired.token })).await;
        let said = feed.until("the answer to its hello", |f| match f {
            FeedFrame::Welcome(_) => Some(None),
            FeedFrame::Bye(bye) => Some(Some(bye.clone())),
            _ => None,
        })
        .await;
        assert!(said.as_ref().is_some_and(|bye| bye.why == ByeWhy::Token), "a reviewer's screen is let in no more: {said:?}");
    }
    let plain = client.done("device.pair_link", json!({}))["output"].clone();
    let (mut feed, waiting) = Feed::show(&address, plain["token"].as_str().unwrap(), &key).await.expect("it waits");
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    let paired = feed.answer().await.expect("approved");
    assert_eq!(paired.member.as_str(), normal.owner);
    let spent = pair_at_once(&address, plain["token"].as_str().unwrap(), &key, "Again").await.expect_err("single-use");
    assert!(spent.contains("expired or was used"), "{spent}");

    // One address's pairing tries are bounded on a normal hub: with the
    // tries above, the thirty-first in a minute from here is refused.
    let mut bounded = None;
    for n in 0..31 {
        let tried = pair_at_once(&address, &format!("pd_{n:0>36}"), &key, "Junk").await.expect_err("no such link");
        if tried.contains("too many pairing tries") {
            bounded = Some(n);
            break;
        }
    }
    assert!(bounded.is_some(), "one address's tries are bounded on a normal hub");
}

/// A review hub is reached through one front, so every screen comes from
/// one address: its pairing tries are counted by token alone (many made-up
/// tokens from that address never shut the reviewers out, while one token
/// tried past its bound is refused). A reviewer link its owner revokes
/// takes the screens it let in with it: their open lines end at once, told
/// why, and their tokens are refused at hello.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_hub_counts_pairing_tries_by_token_and_a_revoked_reviewer_link_cuts_its_lines() {
    const TOKEN: &str = "pd_fedcba9876543210fedcba9876543210fedc";
    let scratch = Scratch::new("places-review-cut");
    let review = [("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_REVIEW_MODE", "1"), ("PILL_HUB_REVIEW_TOKEN", TOKEN)];
    let hub = HubProcess::start(&scratch.dir, &review);
    let mut client = hub.client();
    let address = client.get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();
    let key = client.done("device.pair_link", json!({}))["output"]["hub_key"].as_str().unwrap().to_owned();

    // Forty made-up tokens from the one address, past a normal hub's
    // thirty a minute: each refused as no link, never as too many tries.
    for n in 0..40 {
        let tried = pair_at_once(&address, &format!("pd_{n:0>36}"), &key, "Junk").await.expect_err("no such link");
        assert!(tried.contains("expired or was used"), "try {n}: {tried}");
    }
    // One made-up token tried past its five is refused for that.
    let mut said = Vec::new();
    for _ in 0..6 {
        said.push(pair_at_once(&address, "pd_000000000000000000000000000000000077", &key, "Junk").await.expect_err("no such link"));
    }
    assert!(said[..5].iter().all(|s| s.contains("expired or was used")) && said[5].contains("too many pairing tries"), "{said:?}");

    // The reviewer's screen still pairs from that address, at once.
    let phone = pair_at_once(&address, TOKEN, &key, "iPhone").await.expect("paired at once");
    let mut line = Feed::dial(&address).await;
    line.say(json!({ "t": "hello", "token": phone.token })).await;
    line.until("a welcome", |f| matches!(f, FeedFrame::Welcome(_)).then_some(())).await;

    // Its owner revokes the reviewer link: the line it let in ends now.
    let ws = workspace(&mut client);
    let link = ws["enrollments"].as_array().unwrap().iter().find(|e| e["review"] == true).expect("the reviewer link")["id"].clone();
    client.done("token.revoke", json!({ "enrollment": link }));
    let (mut told, mut closed) = (None, false);
    for _ in 0..200 {
        match line.next().await {
            None => {
                closed = true;
                break;
            }
            Some(FeedFrame::Bye(bye)) => told = Some(bye),
            Some(_) => {}
        }
    }
    assert!(closed, "the reviewer's open line was closed");
    let bye = told.expect("told why");
    assert!(bye.why == ByeWhy::Token && bye.reason.contains("revoked"), "{bye:?}");
    let mut again = Feed::dial(&address).await;
    again.say(json!({ "t": "hello", "token": phone.token })).await;
    let said = again.next().await;
    assert!(matches!(&said, Some(FeedFrame::Bye(bye)) if bye.why == ByeWhy::Token), "{said:?}");
}

/// A review hub that moved leaves a demoted copy whose reviewer link is
/// still live in its record: that copy, started again as a normal hub,
/// starts cleanly. It never tries to end the link itself (its record takes
/// nothing that joins or runs; the hub it moved to ends the link), so the
/// start never fails closed on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_demoted_copy_of_a_review_hub_starts_without_ending_its_reviewer_link() {
    const TOKEN: &str = "pd_00112233445566778899aabbccddeeff0011";
    let scratch = Scratch::new("places-review-demoted");
    let review = [("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_REVIEW_MODE", "1"), ("PILL_HUB_REVIEW_TOKEN", TOKEN)];
    let mut hub = HubProcess::start(&scratch.dir, &review);
    let mut client = hub.client();
    // `revoked` is left out of an enrollment while it is false.
    let live = |ws: &Value| ws["enrollments"].as_array().unwrap().iter().any(|e| e["review"] == true && e["revoked"] != true);
    assert!(live(&workspace(&mut client)), "the review hub made its reviewer link");

    // The hub moves: its copy here is demoted with the link still live.
    let dest = json!({ "kind": "new", "mode": "standalone" });
    client.done("workspace.move_hub", json!({ "dest": dest }));
    let snapshot = scratch.dir.join("snapshot");
    let exported = hub.cli(&["snapshot", "export", snapshot.to_str().unwrap()]);
    assert_eq!(exported["ok"], true, "{exported}");
    let ws = workspace(&mut client);
    assert_eq!(ws["moved_to"].as_str(), Some("a new machine"), "{ws}");
    assert!(live(&ws), "the demoted copy keeps its record as it was: {ws}");
    hub.stop();
    drop(client);

    // Started again as a normal hub: it keeps running, and never tries to
    // revoke the link it left.
    let normal = [("PILL_HUB_LOCAL_NODE", "off")];
    let ran = HubProcess::run_briefly(&hub.data, &normal, Duration::from_secs(10));
    let log = std::fs::read_to_string(hub.data.with_extension("run.log")).unwrap_or_default();
    assert!(ran.is_none(), "the demoted copy starts and keeps running: {ran:?}");
    assert!(log.contains("this hub moved to"), "{log}");
    assert!(!log.contains("reviewer pairing"), "no reviewer link is touched on a demoted copy: {log}");
    let mut left = HubProcess::start_on(&scratch.dir, hub.data.clone(), &normal);
    let mut client = left.client();
    let ws = workspace(&mut client);
    assert_eq!(ws["moved_to"].as_str(), Some("a new machine"), "{ws}");
    assert!(live(&ws), "nothing was written to the copy: {ws}");
    left.stop();
}

/// A review hub given no token makes one in its folder, its owner's alone,
/// keeps it across starts, and `pill-hub review-link` prints the link;
/// a review setting on a hub not in review mode stops it at start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_hub_keeps_the_token_it_made_and_a_stray_review_setting_stops_a_normal_hub() {
    let scratch = Scratch::new("places-review-token");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_REVIEW_MODE", "1")]);
    let file = hub.data.join("review-token");
    let token = std::fs::read_to_string(&file).expect("made").trim().to_owned();
    assert!(token.starts_with("pd_") && token.len() == 51, "{token}");
    #[cfg(unix)]
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    #[cfg(windows)]
    {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        OsStorage.check_private(&file).unwrap();
    }
    let link = hub.cli(&["review-link", "--url", "https://review-hub.example/"]);
    let key = link["hub_key"].as_str().unwrap();
    assert_eq!(link["url"], format!("https://review-hub.example/#k={key}&t={token}"));
    hub.client().done("workspace.set_connection", json!({ "custom": "https://review-hub.example" }));
    assert_eq!(hub.cli(&["review-link"])["url"], link["url"], "from the workspace's own address");

    hub.stop();
    hub.start_again();
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), token, "kept across starts");
    let ws = workspace(&mut hub.client());
    assert_eq!(ws["enrollments"].as_array().unwrap().iter().filter(|e| e["review"] == true).count(), 1, "one link: {ws}");
    hub.stop();

    let stray = HubProcess::run_briefly(&hub.data, &[("PILL_HUB_REVIEW_TOKEN", "pd_0123456789abcdef0123456789abcdef")], Duration::from_secs(30)).expect("it stops");
    assert!(!stray.0 && stray.1.contains("PILL_HUB_REVIEW_MODE is off"), "{stray:?}");
}

/// TEAR-W8-FU1 P1-1: the copy cannot be put in place after the hub was
/// demoted (something was written into the folder meanwhile). The export
/// fails, but the hub is the hub no longer: its nodes are told it moved, as
/// on a success, and the staged copy and its marker are kept for its next
/// start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_not_put_in_place_after_the_demotion_still_demotes_the_hub() {
    let scratch = Scratch::new("places-move-unplaced");
    let pause = scratch.dir.join("hold-before-place");
    std::fs::write(&pause, b"").unwrap();
    let old = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_TEST_PAUSE_BEFORE_PLACE", pause.to_str().unwrap())]);
    let mut client = old.client();
    let token = client.done("node.join_token", json!({}))["output"]["token"].as_str().unwrap().to_owned();
    let mut held = join_and_hold(&old.address(), &token, "Worker").await;
    client.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } }));

    // The export, held between the demotion and the copy being put in place.
    let snapshot = scratch.dir.join("snapshot");
    let exporting = {
        let (data, snapshot) = (old.data.clone(), snapshot.clone());
        std::thread::spawn(move || {
            let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_pill-hub"));
            for (name, _) in std::env::vars() {
                if name.starts_with("PILL_") {
                    command.env_remove(name);
                }
            }
            // A lowered stack is for this test's threads, not the hub's.
            command.env_remove("RUST_MIN_STACK");
            let out = command.args(["snapshot", "export", snapshot.to_str().unwrap(), "--data", data.to_str().unwrap()]).output().expect("the hub's program runs");
            serde_json::from_slice::<Value>(&out.stdout).unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&out.stderr)))
        })
    };
    wait("the hub left to be demoted", QUICK, || workspace(&mut client)["moved_to"].as_str().map(str::to_owned));
    // Meanwhile something is written where the copy goes.
    std::fs::create_dir_all(&snapshot).unwrap();
    std::fs::write(snapshot.join("theirs"), b"x").unwrap();
    std::fs::remove_file(&pause).unwrap();
    let exported = exporting.join().expect("the export answers");
    assert_eq!(exported["ok"], false, "{exported}");
    assert!(exported.to_string().contains("this hub is demoted"), "{exported}");

    // Demoted all the same: its nodes are told the hub moved.
    assert!(closed_with(&mut held).await.contains("hub_moved"));
    assert!(old.data.join("pending-export.json").exists(), "the marker is kept for the next start");
    assert_eq!(std::fs::read(snapshot.join("theirs")).unwrap(), b"x", "what was written there is left");
    let staged = std::fs::read_dir(&scratch.dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".snapshot.partial-")).count();
    assert_eq!(staged, 1, "the staged copy is kept");
}

/// A row written into the hub's record as it is given, there or not.
#[cfg(unix)]
fn put_row<T: pill_record::Stored>(hub: &pill_hub::Hub, row: &T) {
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    let sql = format!("INSERT INTO r_{} (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, 0, ?2) ON CONFLICT(id) DO UPDATE SET body = excluded.body", T::KIND.as_str());
    raw.execute(&sql, rusqlite::params![row.key(), serde_json::to_string(row).unwrap()]).unwrap();
}

/// A thread's `places.list` fits in one tool result (10,240 bytes, past
/// which a harness spills it to a file) with two places of 35 skills each, a
/// machine that says its computer use and eight sandbox providers, and leaves
/// out where each skill comes from and where the computer-use driver was
/// found. The member's and the hub's are whole, to the byte.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_places_list_is_slim_and_the_members_and_hubs_are_whole() {
    const SPILLS_AT: usize = 10_240;
    const DRIVER: &str = "/Applications/Pill.app/Contents/Resources/cua-driver/bin/cua-driver";
    const MOST_READS: usize = 100;
    let scratch = Scratch::new("places-list-slim");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let now = 1_900_000_000_000;
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now));
    let config = pill_hub::Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Engineering" }));
    let thread = member.created("thread.create", json!({ "title": "Looks around", "harness": "a-harness", "project": project }));
    for n in 0..8 {
        let plugin = scratch.dir.join(format!("pill-sandbox-{n}"));
        let text = r#"#!/bin/sh
case "$1" in
  describe) echo '{"api":1,"name":"Lab","create":["ttl"],"fields":{"live_sandboxes":true}}' ;;
  list) echo '{"sandboxes":[],"next":null}' ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;
        std::fs::write(&plugin, text).unwrap();
        std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
        member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin.to_str().unwrap(), "name": format!("Provider {n}") }));
    }

    // Two places with skills kept in folders, one on a machine.
    let (mac, free) = (format!("nod_01M9A5T4XQ0S44Q5BAK8E{:05}", 1), format!("nod_01M9A5T4XQ0S44Q5BAK8E{:05}", 2));
    let skills = |of: &str| -> Value {
        let all = (0..35).map(|n| {
            let name = format!("{of}-skill-{n:02}");
            let mut skill = json!({ "name": name, "from": format!("/Users/someone/Library/Application Support/Pill/skills/checked-out/{name}"), "on": n != 3 });
            if n == 5 {
                skill["projects"] = json!([project]);
            }
            skill
        });
        all.collect()
    };
    let everywhere = json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } });
    let place = |n: u32, name: &str, at: &str, node: Option<&String>| {
        let row = json!({
            "id": format!("plc_01M9A5T4XQ0S44Q5BAK8E{n:05}"), "name": name, "kind": "node", "where": at,
            "at_once": 4, "when_full": { "then": "queue" }, "state": "on", "node": node, "skills": skills(name.split(' ').next().unwrap()), "reach": everywhere, "rev": 1, "created_rev": 1,
        });
        serde_json::from_value::<pill_proto::Place>(row).unwrap()
    };
    put_row(&hub, &place(1, "MacBook Pro", "away", Some(&mac)));
    put_row(&hub, &place(2, "Build box", "away", None));
    let machine = |id: &str, name: &str, runs_with: Value, skills: Value| {
        let row = json!({
            "id": id, "name": name, "public_key": "a-public-key", "os": "macOS 26.1", "skills": skills,
            "computer_use": {
                "available": true, "running": true, "binary": DRIVER, "driver_version": "0.87.0", "bundle_identity": "dev.pill.app", "host_app_name": "Pill",
                "generation": 3, "settings": runs_with,
            },
            "rev": 1, "created_rev": 1,
        });
        serde_json::from_value::<pill_proto::Node>(row).unwrap()
    };
    put_row(&hub, &machine(&mac, "MacBook Pro", json!({}), json!([])));

    let whole = |list: &Value, name: &str| list[name].as_array().unwrap_or_else(|| panic!("no {name}: {list}")).clone();
    let with = |places| pill_hub::registry::ReadWith { now, transcripts: None, past: None, places, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let (full, bare) = (with(Some(hub.places.as_ref())), with(None));
    let read = async |actor: &pill_proto::Actor| pill_hub::board::read(&hub.record, &full, actor, "places.list", json!({})).await.unwrap();
    let (me, agent) = (pill_proto::Actor::Member { member: owner }, pill_proto::Actor::Thread { thread: pill_proto::ThreadId::parse(&thread).unwrap() });

    // In one tool result, where the whole of it would not be.
    let told = read(&agent).await;
    let said = told.to_string();
    assert_eq!((whole(&told, "places").len(), whole(&told, "machines").len(), whole(&told["sandbox_jobs"], "providers").len()), (2, 1, 8), "{told}");
    assert!(said.len() < SPILLS_AT, "{} bytes: {told}", said.len());
    let members = read(&me).await.to_string().len();
    assert!(members > SPILLS_AT, "the premise: whole, it spills: {members} bytes");
    eprintln!("places.list: {} bytes to a thread, {members} to the member", said.len());

    // One of them on the hub's own machine (`hub_node` too), and a machine
    // that no place runs on, under other settings than it was set to.
    put_row(&hub, &place(2, "Build box", "here", None));
    put_row(&hub, &machine(&free, "Spare Mac", json!({ "enabled": false }), skills("Spare")));
    let told = read(&agent).await;
    let said = told.to_string();
    for path in ["/Users/", DRIVER, "\"from\"", "\"binary\""] {
        assert!(!said.contains(path), "{path} told to a thread: {told}");
    }
    let rows = [whole(&told, "places"), whole(&told, "nodes"), vec![told["hub_node"].clone()]].concat();
    assert_eq!(rows.len(), 4, "{told}");
    for row in rows {
        let skills = whole(&row, "skills");
        assert_eq!(skills.len(), 35, "{row}");
        for (n, skill) in skills.iter().enumerate() {
            let mut kept = json!({ "name": skill["name"].as_str().expect("its name"), "on": n != 3 });
            if n == 5 {
                kept["projects"] = json!([project]);
            }
            assert_eq!(*skill, kept, "{row}");
        }
    }
    let computer_use = |list: &Value, id: &str| whole(list, "machines").into_iter().find(|m| m["id"] == id).unwrap_or_else(|| panic!("no {id}: {list}"))["computer_use"].clone();
    let same = computer_use(&told, &mac);
    assert!(same["status"].get("settings").is_none(), "as it was set, said once: {same}");
    assert_eq!((&same["settings"]["enabled"], &same["status"]["available"], &same["status"]["driver_version"]), (&json!(true), &json!(true), &json!("0.87.0")), "{same}");
    let differs = computer_use(&told, &free);
    assert_eq!((&differs["settings"]["enabled"], &differs["status"]["settings"]["enabled"]), (&json!(true), &json!(false)), "both, where they differ: {differs}");
    assert!(told.as_object().unwrap().values().all(|v| !v.is_null()), "{told}");
    for provider in whole(&told["sandbox_jobs"], "providers") {
        assert!(provider.as_object().unwrap().values().all(|v| !v.is_null()), "{provider}");
        assert_eq!((&provider["over_budget"], &provider["running"]), (&json!(false), &json!(0)), "what is false or none is said: {provider}");
    }

    // The member and the hub: every byte the record's own read gives, and
    // the sandbox jobs with what is unset.
    for actor in [&me, &pill_proto::Actor::Hub] {
        // Read of one revision: the hub may write a row of its own between,
        // but one that never stops writing fails here rather than hangs.
        let mut reads = 0;
        let (mut kept, plain, list) = loop {
            reads += 1;
            assert!(reads <= MOST_READS, "{actor:?}: the record moved on between the reads, {MOST_READS} times over");
            let mut kept = pill_hub::upkeep::read(&hub.record, "places.list", actor, now).await.unwrap();
            kept["agent_managed_sandboxes"] = json!([]);
            let plain = pill_hub::board::read(&hub.record, &bare, actor, "places.list", json!({})).await.unwrap();
            let list = read(actor).await;
            if kept["rev"] == list["rev"] {
                break (kept, plain, list);
            }
        };
        assert_eq!(plain.to_string(), kept.to_string(), "{actor:?}");
        // Each machine's version is said on top, to everyone.
        hub.places.fleet.get().expect("the hub's fleet").annotate(&mut kept).await;
        for (key, value) in kept.as_object().unwrap() {
            assert_eq!(list.get(key), Some(value), "{actor:?}: {key}");
        }
        assert!(list.as_object().unwrap().values().any(Value::is_null), "what is unset is said: {list}");
        for row in [whole(&list, "places"), whole(&list, "nodes"), vec![list["hub_node"].clone()]].concat() {
            assert!(whole(&row, "skills").iter().all(|skill| skill["from"].as_str().is_some_and(|from| from.starts_with("/Users/someone/"))), "{row}");
        }
        for id in [&mac, &free] {
            let its = computer_use(&list, id);
            assert_eq!(its["status"]["binary"], DRIVER, "{its}");
            assert!(its["status"]["settings"].is_object(), "{its}");
        }
        for provider in whole(&list["sandbox_jobs"], "providers") {
            for unset in ["cooling_s", "daily_minutes", "monthly_minutes"] {
                assert_eq!(provider.get(unset), Some(&Value::Null), "{unset}: {provider}");
            }
        }
    }
    hub.stop().await;
}
