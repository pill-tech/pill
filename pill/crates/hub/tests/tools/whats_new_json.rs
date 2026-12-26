//! A real hub's `/whats-new.json`: the What's New of the channel the
//! workspace follows, fetched from the mirror beside each release check and
//! verified by that channel's own key, read from any origin, never cached.
//! A feed whose signature is not its channel's is never shown, and the last
//! good one stays; switching the workspace to `redpill` answers Redpill's.
//! A member's app on the sync line (through a relay, with no address of
//! the hub's to fetch from) reads the same with `release.whats_new`, which
//! is no thread's tool.

use crate::common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

use common::{free_port, wait, HubProcess, Scratch};
use serde_json::{json, Value};

/// What `address` answers `GET path`: its head (lower case) and its body.
fn get(address: &str, path: &str) -> Option<(String, String)> {
    let mut stream = TcpStream::connect_timeout(&address.parse().ok()?, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let request = format!("GET {path} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\nconnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    let text = String::from_utf8_lossy(&all).into_owned();
    let (head, body) = text.split_once("\r\n\r\n")?;
    Some((head.to_ascii_lowercase(), body.to_owned()))
}

fn whats_new(address: &str) -> Option<Value> {
    let (head, body) = get(address, "/whats-new.json")?;
    assert!(head.starts_with("http/1.1 200 "), "{head}");
    assert!(head.split("\r\n").any(|l| l == "access-control-allow-origin: *"), "{head}");
    assert!(head.split("\r\n").any(|l| l == "cache-control: no-store"), "{head}");
    assert!(!head.contains("access-control-allow-credentials"), "{head}");
    serde_json::from_str(&body).ok()
}

fn versions(feed: &Value) -> Vec<String> {
    feed["releases"].as_array().map(|r| r.iter().map(|r| r["version"].as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default()
}

/// Publishes `channel`'s feed of `versions` on the mirror, signed by `key`.
fn publish(mirror: &Path, channel: &str, versions: &[&str], key: &str) {
    let releases: Vec<Value> = versions
        .iter()
        .map(|v| json!({ "version": v, "released_at": "2026-12-09", "title": format!("Release {v}"), "summary": "Plain words.", "highlights": [{ "id": "fast", "title": "Fast", "description": "Quicker to open." }] }))
        .collect();
    let bytes = serde_json::to_vec(&json!({ "schema": 1, "channel": channel, "releases": releases })).unwrap();
    let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::by_name(key).unwrap(), &bytes, pill_release::WHATS_NEW_NAMESPACE);
    let dir = mirror.join("channels");
    std::fs::create_dir_all(&dir).unwrap();
    // The signature first, as a CDN may hand out the two from different publishes.
    std::fs::write(dir.join(format!("{channel}-whats-new.json.sig")), sig).unwrap();
    std::fs::write(dir.join(format!("{channel}-whats-new.json")), bytes).unwrap();
}

/// Publishes a signed stable release of `version` as the channel's newest.
fn publish_release(mirror: &Path, version: &str) {
    use pill_release::{Artifact, Manifest, ProtocolRange};
    let now = common::now_ms() as u64 / 1000;
    let name = pill_release::manifest::tarball_name(version, "linux", "x86_64");
    let manifest = Manifest {
        schema: 1,
        channel: "stable".into(),
        version: version.into(),
        manifest_seq: 1,
        published_at: now,
        expires_at: now + 30 * 86_400,
        root_version: 1,
        commit: "0".repeat(40),
        protocol_range: ProtocolRange { min: 1, max: pill_proto::wire::WIRE_VERSION },
        min_node_version: "0.1.0".into(),
        min_native_version: None,
        interrupts_threads: None,
        node_version: String::new(),
        schema_version: 0,
        notes: String::new(),
        artifacts: vec![Artifact {
            name: name.clone(),
            os: "linux".into(),
            arch: "x86_64".into(),
            kind: "cli".into(),
            sha256: "0".repeat(64),
            size: 1,
            url: format!("file://{}", mirror.join(&name).display()),
            mirrors: Vec::new(),
        }],
    };
    let text = manifest.render();
    let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
    std::fs::create_dir_all(mirror.join("channels")).unwrap();
    std::fs::write(mirror.join("channels/stable.json"), &text).unwrap();
    std::fs::write(mirror.join("channels/stable.json.sig"), &sig).unwrap();
}

fn env<'a>(clients: &'a str, base: &'a str, check_ms: &'a str) -> [(&'a str, &'a str); 6] {
    [
        ("PILL_APP_VERSION", "0.4.0"),
        ("PILL_HUB_CLIENTS", clients),
        ("PILL_RELEASE_URL", base),
        ("PILL_RELEASE_GITHUB", "off"),
        ("PILL_HUB_RELEASE_CHECK_MS", check_ms),
        ("PILL_HUB_LOCAL_NODE", "off"),
    ]
}

#[test]
fn whats_new_json_answers_the_verified_feed_of_the_workspaces_channel() {
    let scratch = Scratch::new("whats-new-json");
    let mirror = scratch.dir.join("mirror");
    publish(&mirror, "stable", &["0.5.0", "0.4.0"], "primary");
    publish(&mirror, "redpill", &["0.5.0-redpill.2", "0.5.0-redpill.1"], "redpill-primary");
    pill_release::keys::test::seed_trust(&scratch.dir.join("hub")).unwrap();
    let base = format!("file://{}", mirror.display());

    // Checks every 200 ms: what each check takes, and what it never does.
    let clients = format!("127.0.0.1:{}", free_port());
    let mut hub = HubProcess::start(&scratch.dir, &env(&clients, &base, "200"));
    wait("the clients' address", Duration::from_secs(30), || get(&clients, "/healthz"));

    // Stable's feed, found by the hub's own check.
    let feed = wait("stable's What's New", Duration::from_secs(30), || whats_new(&clients).filter(|f| !versions(f).is_empty()));
    assert_eq!(feed["schema"], 1);
    assert_eq!(feed["channel"], "stable");
    assert_eq!(feed["current_version"], "0.4.0");
    assert_eq!(versions(&feed), ["0.5.0", "0.4.0"]);

    // A newer feed signed by the Redpill key is never stable's: the last
    // good one stays.
    publish(&mirror, "stable", &["0.6.0", "0.5.0", "0.4.0"], "redpill-primary");
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(versions(&whats_new(&clients).unwrap()), ["0.5.0", "0.4.0"]);
    // Signed by stable's key, it is taken.
    publish(&mirror, "stable", &["0.6.0", "0.5.0", "0.4.0"], "primary");
    wait("the newer feed", Duration::from_secs(30), || whats_new(&clients).filter(|f| versions(f).len() == 3));
    hub.stop();
    drop(hub);

    // Started again with a check every hour: after the one at start,
    // nothing but the switch of tracks looks again.
    publish_release(&mirror, "0.5.0");
    let clients = format!("127.0.0.1:{}", free_port());
    let hub = HubProcess::start_on(&scratch.dir, scratch.dir.join("hub"), &env(&clients, &base, "3600000"));
    wait("the clients' address", Duration::from_secs(30), || get(&clients, "/healthz"));
    let mut client = hub.client();
    let status = |client: &mut common::Client| client.get("read", json!({ "name": "fleet.status", "args": {} }));
    wait("stable's release found at start", Duration::from_secs(30), || (status(&mut client)["available"]["version"] == "0.5.0").then_some(()));
    assert_eq!(versions(&whats_new(&clients).unwrap()), ["0.6.0", "0.5.0", "0.4.0"], "kept, and checked again at start");

    // The workspace switches to Redpill: its feed, verified by its own key,
    // within seconds, by the check the switch runs.
    client.cmd("workspace.set_release_channel", json!({ "release_channel": "redpill" })).expect("switched");
    let feed = wait("Redpill's What's New", Duration::from_secs(15), || whats_new(&clients).filter(|f| f["channel"] == "redpill" && !versions(f).is_empty()));
    assert_eq!(versions(&feed), ["0.5.0-redpill.2", "0.5.0-redpill.1"]);
    assert!(!serde_json::to_string(&feed).unwrap().contains(&scratch.dir.display().to_string()), "no path of the hub's: {feed}");
    // Stable's release is never offered on Redpill.
    let now = status(&mut client);
    assert_eq!(now["channel"], "redpill");
    assert!(now["available"].is_null(), "{now}");
}

/// As little of a client as the test needs, on the sync line.
struct Line {
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
}

impl Line {
    async fn hello(address: &str, token: &str) -> Line {
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the line's port");
        let mut line = Line { line };
        line.say(json!({ "t": "hello", "token": token })).await;
        line.until("a welcome", |f| matches!(f, pill_proto::client::FeedFrame::Welcome(_)).then_some(())).await;
        line
    }

    async fn say(&mut self, frame: Value) {
        use futures_util::SinkExt;
        let frame: pill_proto::client::ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        let bytes = pill_sync::codec::encode(&frame, pill_sync::codec::Packing::default()).to_vec();
        self.line.send(tokio_tungstenite::tungstenite::Message::Binary(bytes)).await.expect("sent");
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&pill_proto::client::FeedFrame) -> Option<T>) -> T {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        loop {
            let frame = match tokio::time::timeout(Duration::from_secs(15), self.line.next()).await.expect("a frame in time") {
                Some(Ok(Message::Binary(bytes))) => pill_sync::codec::decode(&bytes, 64 << 20).expect("a feed frame"),
                Some(Ok(_)) => continue,
                other => panic!("the line closed waiting for {what}: {other:?}"),
            };
            if let Some(found) = wanted(&frame) {
                return found;
            }
        }
    }

    /// A read over the line: its answer, or why it was refused.
    async fn read(&mut self, req: u64, name: &str) -> Result<Value, String> {
        use pill_proto::client::FeedFrame;
        self.say(json!({ "t": "get", "req": req, "what": "read", "name": name, "args": {} })).await;
        self.until(name, |f| match f {
            FeedFrame::ReadGot(got) if got.req == req => Some(Ok(got.answer.clone())),
            FeedFrame::Failed(failed) if failed.req == req => Some(Err(failed.reason.clone())),
            _ => None,
        })
        .await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_app_reads_whats_new_over_its_line_as_whats_new_json_answers_it_and_no_thread_has_it_as_a_tool() {
    let scratch = Scratch::new("whats-new-line");
    let mirror = scratch.dir.join("mirror");
    publish(&mirror, "stable", &["0.5.0", "0.4.0"], "primary");
    pill_release::keys::test::seed_trust(&scratch.dir.join("hub")).unwrap();
    let base = format!("file://{}", mirror.display());
    let clients = format!("127.0.0.1:{}", free_port());
    let hub = HubProcess::start(&scratch.dir, &env(&clients, &base, "200"));
    wait("the clients' address", Duration::from_secs(30), || get(&clients, "/healthz"));
    let feed = wait("stable's What's New", Duration::from_secs(30), || whats_new(&clients).filter(|f| !versions(f).is_empty()));

    // A paired screen's line, as the relay carries it.
    let mut client = hub.client();
    let token = "a-phones-token-that-is-long-enough-to-be-one";
    client.created("device.pair", json!({ "name": "A phone", "public_key": pill_hub::keys::digest(token) }));
    let mut line = Line::hello(&clients, token).await;
    let read = line.read(9, "release.whats_new").await.expect("the read is answered");
    assert_eq!(read, feed, "the same answer as /whats-new.json");
    assert_eq!(read["schema"], 1);
    assert_eq!(read["channel"], "stable");
    assert_eq!(read["current_version"], "0.4.0");
    assert_eq!(versions(&read), ["0.5.0", "0.4.0"]);
    assert!(!read.to_string().contains(&scratch.dir.display().to_string()), "no path of the hub's: {read}");

    // The member's socket reads it too.
    assert_eq!(client.get("read", json!({ "name": "release.whats_new", "args": {} })), feed);

    // In the list of reads a thread's tools are made from since TP-2: a
    // lazy tool, in no tier's core list.
    let reads = client.get("reads", json!({}));
    assert!(reads.to_string().contains("release.whats_new"), "{reads}");
    assert_eq!(pill_proto::reads::read_core("release.whats_new"), None);
}
