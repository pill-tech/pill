//! A rollout over a real hub and 300 nodes on its node line.
//!
//! The release is a mirror on disk (`file://`), signed by a test key, as
//! `pill-release sign --test-key` signs one. The hub trusts the test keys
//! through its data folder's trust file (`pill_release::keys::test::seed_trust`),
//! whichever root the build pins. Each node does with the hub's order what
//! `pill-node` does: checks the manifest's signature itself, against the
//! same test keys' root, fetches its file
//! from the hub's relay with its key, checks the digest, says it is
//! staging, and comes back on the new version.
//!
//! What is shown: the hub finds the release by itself; it fetches the file
//! once for the whole fleet; the waves go in order; nodes too old to update
//! themselves are skipped; nodes away are queued and caught up when back;
//! a version that is not a verified release, or older than the hub, is
//! refused; a release that rolls back halts the rollout at its canary; a
//! hub already on the newest release offers the node build it names to the
//! machines behind it alone, and rolls it out without itself (never one
//! expired); and a thread reads the machines' updates but never a sandbox's
//! node, sealed work's or not, nor another project's Agent-Managed server.

use crate::common;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{connect_thread, wait, Client, HubProcess, Scratch};
use pill_hub::{Config, Hub, ManualClock};
use futures_util::{SinkExt, StreamExt};
use pill_proto::fleet::{NodeUpdateState, UpdateOrder, UpdateOutcome, UpdateProgress, UpdateReport, UpdateStage, CAP_SELF_UPDATE};
use pill_proto::wire::{Hello, HubFrame, NodeFrame, WIRE_VERSION};
use pill_proto::wire::Carries;
use pill_proto::{IdGen, NodeId, SandboxProviderId, ThreadId};
use pill_release::{Artifact, Check, Manifest, ProtocolRange, TrustState};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

const FROM: &str = "0.1.0";
const TO: &str = "0.2.0";
/// A cloud built-in an Agent-Managed server is attached through.
const CLOUD: &str = "hetzner-cloud";

/// Writes a signed release of `version` into the mirror.
fn publish(mirror: &Path, version: &str, seq: u64) -> String {
    publish_to(mirror, version, seq, true)
}

/// The same, naming it the channel's newest only when `newest`.
fn publish_to(mirror: &Path, version: &str, seq: u64, newest: bool) -> String {
    publish_as(mirror, version, seq, newest, Published::default())
}

/// What a manifest published says beyond its version: whether it
/// interrupts threads, the node build it names, and when it expires
/// (seconds from now).
struct Published {
    interrupts_threads: Option<bool>,
    node_version: &'static str,
    expires_in: i64,
}

impl Default for Published {
    fn default() -> Published {
        Published { interrupts_threads: None, node_version: "", expires_in: 30 * 86_400 }
    }
}

/// [`publish_to`], saying what `release` says.
fn publish_as(mirror: &Path, version: &str, seq: u64, newest: bool, release: Published) -> String {
    let name = pill_release::manifest::tarball_name(version, "linux", "x86_64");
    let dir = mirror.join(format!("v{version}"));
    std::fs::create_dir_all(&dir).unwrap();
    // Not a real build: the nodes here check its digest, not its insides.
    let bytes: Vec<u8> = (0..256 * 1024u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    std::fs::write(dir.join(&name), &bytes).unwrap();
    let now = common::now_ms() as u64 / 1000;
    let manifest = Manifest {
        schema: 1,
        channel: "stable".into(),
        version: version.into(),
        manifest_seq: seq,
        published_at: now,
        expires_at: now.saturating_add_signed(release.expires_in),
        root_version: 1,
        commit: "0".repeat(40),
        protocol_range: ProtocolRange { min: 1, max: WIRE_VERSION },
        min_node_version: FROM.into(),
        min_native_version: None,
        interrupts_threads: release.interrupts_threads,
        node_version: release.node_version.into(),
        schema_version: 0,
        notes: format!("{version} for the test"),
        installers: Default::default(),
        artifacts: vec![Artifact {
            name: name.clone(),
            os: "linux".into(),
            arch: "x86_64".into(),
            kind: "cli".into(),
            sha256: pill_release::trust::hex(&sha2_of(&bytes)),
            size: bytes.len() as u64,
            url: format!("file://{}", dir.join(&name).display()),
            mirrors: Vec::new(),
        }],
    };
    let text = manifest.render();
    let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
    std::fs::write(dir.join("manifest.json"), &text).unwrap();
    std::fs::write(dir.join("manifest.json.sig"), &sig).unwrap();
    if newest {
        std::fs::create_dir_all(mirror.join("channels")).unwrap();
        std::fs::write(mirror.join("channels/stable.json"), &text).unwrap();
        std::fs::write(mirror.join("channels/stable.json.sig"), &sig).unwrap();
    }
    name
}

/// The node build `version` published in `mirror`, re-signed under `seq`
/// to expire `expires_in` seconds from now, carried in `carrier`'s folder as
/// `pill-release publish` puts it (`v<carrier>/node-manifest.json`).
fn carry(mirror: &Path, carrier: &str, version: &str, seq: u64, expires_in: i64) {
    let own = std::fs::read(mirror.join(format!("v{version}/manifest.json"))).unwrap();
    let mut manifest = Manifest::parse(&own).unwrap();
    manifest.manifest_seq = seq;
    manifest.expires_at = (common::now_ms() as u64 / 1000).saturating_add_signed(expires_in);
    let text = manifest.render();
    let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
    let dir = mirror.join(format!("v{carrier}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("node-manifest.json"), &text).unwrap();
    std::fs::write(dir.join("node-manifest.json.sig"), &sig).unwrap();
}

fn sha2_of(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

/// What a node does when told to update.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Does {
    Update,
    RollBack,
}

#[derive(Default)]
struct Seen {
    /// Orders taken, in order: the node and when.
    orders: Vec<(String, Instant)>,
    verified: usize,
    refused: Vec<String>,
}

struct Fleet {
    seen: Arc<Mutex<Seen>>,
    connected: Arc<AtomicUsize>,
    runtime: tokio::runtime::Runtime,
}

impl Fleet {
    fn new() -> Fleet {
        Fleet {
            seen: Arc::default(),
            connected: Arc::default(),
            runtime: tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap(),
        }
    }

    fn start(&self, port: u16, id: String, key: String, capable: bool, does: Does) {
        let (seen, connected) = (self.seen.clone(), self.connected.clone());
        self.runtime.spawn(async move { node(port, id, key, capable, does, seen, connected).await });
    }
}

fn hello(id: &str, key: &str, version: &str, capable: bool, update: Option<UpdateOutcome>) -> Value {
    let hello = NodeFrame::Hello(Hello {
        microvm: None,
        computer_use: None,
        capacity: None,
        sandbox: None,
        binary_version: capable.then(|| version.to_owned()),
        protocol_version: capable.then_some(WIRE_VERSION),
        capabilities: if capable { vec![CAP_SELF_UPDATE.into()] } else { Vec::new() },
        arch: capable.then(|| "x86_64".into()),
        update,
        tool_catalogs: Vec::new(),
        boot_id: None,
        threads_dir: None,
        home: None,
        jobs: Vec::new(),
        wire: WIRE_VERSION,
        min_version: None,
        max_version: None,
        features: Vec::new(),
        node: NodeId::parse(id).unwrap(),
        key: key.into(),
        engine: "stand-in".into(),
        version: version.into(),
        carries: Carries::default(),
        live: None,
        sends_bodies: false,
        join: None,
        machine: None,
        os: Some("Ubuntu 24.04".into()),
    });
    serde_json::to_value(hello).unwrap()
}

/// One node: dials, says hello, and does what it is told with an update.
async fn node(port: u16, id: String, key: String, capable: bool, does: Does, seen: Arc<Mutex<Seen>>, connected: Arc<AtomicUsize>) {
    let mut version = FROM.to_owned();
    let mut outcome = None;
    let mut first = true;
    loop {
        let Ok((mut socket, _)) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}")).await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let said = hello(&id, &key, &version, capable, outcome.take());
        if socket.send(Message::Text(said.to_string())).await.is_err() {
            continue;
        }
        if first {
            connected.fetch_add(1, Ordering::SeqCst);
            first = false;
        }
        let mut order: Option<UpdateOrder> = None;
        while let Some(Ok(message)) = socket.next().await {
            let Message::Text(text) = message else { continue };
            if let Ok(HubFrame::Update(given)) = serde_json::from_str::<HubFrame>(&text) {
                order = Some(given);
                break;
            }
        }
        let Some(order) = order else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        seen.lock().unwrap().orders.push((id.clone(), Instant::now()));
        // The node's own checks, whatever the hub did.
        let now = common::now_ms() as u64 / 1000;
        let checked = TrustState::with_root(pill_release::keys::test::fixture_root()).verify(order.manifest.as_bytes(), &order.signatures, &Check { channel: "stable", now, current: Some(&version), allow_downgrade: false });
        let manifest = match checked {
            Ok(manifest) => manifest,
            Err(err) => {
                seen.lock().unwrap().refused.push(format!("{id}: {err}"));
                return;
            }
        };
        let artifact = manifest.artifacts.iter().find(|a| a.name == order.artifact).cloned().unwrap();
        let body = fetch(port, &order.artifact_url, &id, &key).await;
        if let Err(err) = body.as_deref().map_err(Clone::clone).and_then(|b| pill_release::verify_bytes(b, &artifact).map_err(|e| e.to_string())) {
            seen.lock().unwrap().refused.push(format!("{id}: {err}"));
            return;
        }
        seen.lock().unwrap().verified += 1;
        let staging = NodeFrame::UpdateState(UpdateReport { id: order.id.clone(), version: order.version.clone(), state: NodeUpdateState::Staging, error: None, code: None, progress: Some(UpdateProgress::at(UpdateStage::Unpacking)) });
        let _ = socket.send(Message::Text(serde_json::to_string(&staging).unwrap())).await;
        let _ = socket.close(None).await;
        // The swap: back on the new version, or on the old one.
        match does {
            Does::Update => {
                version = order.version.clone();
                outcome = Some(UpdateOutcome { id: order.id, to: order.version, state: NodeUpdateState::Done, error: None, code: None });
            }
            Does::RollBack => {
                outcome = Some(UpdateOutcome { id: order.id, to: order.version, state: NodeUpdateState::RolledBack, error: Some("the new version did not say healthy".into()), code: Some(pill_proto::fleet::FailureCode::StartFailed) });
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// `GET <path>` on the hub's node port, with the node's key.
async fn fetch(port: u16, path: &str, id: &str, key: &str) -> Result<Vec<u8>, String> {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.map_err(|e| e.to_string())?;
    let request = format!("GET {path} HTTP/1.1\r\nhost: hub\r\nauthorization: Pill-Node {id} {key}\r\nconnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut all = Vec::new();
    stream.read_to_end(&mut all).await.map_err(|e| e.to_string())?;
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no head")?;
    let head = String::from_utf8_lossy(&all[..end]).into_owned();
    if !head.starts_with("HTTP/1.1 200") {
        return Err(head.lines().next().unwrap_or_default().to_owned());
    }
    Ok(all[end + 4..].to_vec())
}

fn status(client: &mut Client) -> Value {
    client.get("read", json!({ "name": "fleet.status", "args": { "limit": 5000 } }))
}

fn hub_with_mirror(scratch: &Scratch, mirror: &Path) -> HubProcess {
    hub_with_mirror_and(scratch, mirror, &[])
}

/// The same, with more of the hub's environment.
fn hub_with_mirror_and(scratch: &Scratch, mirror: &Path, more: &[(&str, &str)]) -> HubProcess {
    hub_running(scratch, mirror, FROM, more)
}

/// The same, the hub running `running`.
fn hub_running(scratch: &Scratch, mirror: &Path, running: &str, more: &[(&str, &str)]) -> HubProcess {
    let base = format!("file://{}", mirror.display());
    // Before `init`, which leaves a folder's other files be: the hub takes
    // releases signed by the test keys.
    pill_release::keys::test::seed_trust(&scratch.dir.join("hub")).unwrap();
    let mut env = vec![
        ("PILL_APP_VERSION", running),
        ("PILL_RELEASE_URL", base.as_str()),
        ("PILL_RELEASE_GITHUB", "off"),
        ("PILL_HUB_RELEASE_CHECK_MS", "200"),
        ("PILL_HUB_FLEET_TICK_MS", "50"),
        ("PILL_HUB_LOCAL_NODE", "off"),
    ];
    env.extend_from_slice(more);
    HubProcess::start(&scratch.dir, &env)
}

#[test]
fn three_hundred_nodes_take_one_fetch_in_waves_and_those_away_catch_up() {
    let scratch = Scratch::new("fleet-300");
    let mirror = scratch.dir.join("mirror");
    let artifact = publish(&mirror, TO, 7);
    let hub = hub_with_mirror(&scratch, &mirror);
    let mut client = hub.client();

    // 300 nodes: 287 that update themselves, 3 of a version that cannot,
    // and 10 away until the rollout is done.
    let paired: Vec<(String, String)> = (0..300).map(|i| hub.pair(&format!("node-{i:03}"))).collect();
    let fleet = Fleet::new();
    for (i, (id, key)) in paired.iter().enumerate() {
        if (290..300).contains(&i) {
            continue;
        }
        fleet.start(hub.port, id.clone(), key.clone(), !(287..290).contains(&i), Does::Update);
    }
    wait("290 nodes connected", Duration::from_secs(60), || (fleet.connected.load(Ordering::SeqCst) >= 290).then_some(()));

    // The hub found the release by itself.
    let found = wait("the release found", Duration::from_secs(30), || {
        let s = status(&mut client);
        (s["available"]["version"] == TO).then_some(s)
    });
    assert_eq!(found["running"], FROM);

    // Not a verified release, and older than the hub: refused.
    let bogus = client.cmd("fleet.update_start", json!({ "version": "9.9.9", "include_hub": false })).expect_err("not a release");
    assert!(bogus.to_string().contains("9.9.9"), "{bogus}");
    // A signed release older than the hub (and below the newest seq seen).
    publish_to(&mirror, "0.0.9", 8, false);
    let older = client.cmd("fleet.update_start", json!({ "version": "0.0.9", "include_hub": false })).expect_err("older than the hub");
    assert!(older.to_string().contains("older"), "{older}");

    // The rollout, without the hub (it is not under a watchdog here).
    client.cmd("fleet.update_start", json!({ "include_hub": false })).expect("the rollout starts");
    let done = wait("the rollout done", Duration::from_secs(240), || {
        let s = status(&mut client);
        (s["rollout"]["state"] == "done").then_some(s)
    });
    let nodes = done["nodes"].as_array().unwrap();
    let state_of = |state: &str| nodes.iter().filter(|n| n["state"] == state).count();
    assert_eq!(state_of("done"), 287, "{}", done["rollout"]);
    assert_eq!(state_of("skipped"), 3);
    assert_eq!(state_of("queued_offline"), 10, "the waves went on without the nodes away");
    let old = nodes.iter().find(|n| n["state"] == "skipped").unwrap();
    assert_eq!(old["code"], "unsupported", "{old}");
    // Codes only: never a node's or the hub's own words.
    assert!(nodes.iter().all(|n| n.get("error").is_none()), "{old}");
    assert!(done.get("check_error").is_none() && done["hub"].get("error").is_none(), "{done}");

    // The waves went in order: every order of a wave was sent after every
    // order of the wave before.
    let wave_of: HashMap<String, u64> = nodes.iter().map(|n| (n["node"].as_str().unwrap().to_owned(), n["wave"].as_u64().unwrap())).collect();
    {
        let seen = fleet.seen.lock().unwrap();
        let waves: Vec<u64> = seen.orders.iter().map(|(id, _)| wave_of[id]).collect();
        assert!(waves.windows(2).all(|p| p[0] <= p[1]), "{waves:?}");
        assert_eq!(waves.iter().filter(|w| **w == 0).count(), 2, "a canary of two");
        assert_eq!(seen.verified, 287, "{:?}", seen.refused);
        assert!(seen.refused.is_empty(), "{:?}", seen.refused);
    }

    // The ten come back, and are caught up.
    for (id, key) in &paired[290..300] {
        fleet.start(hub.port, id.clone(), key.clone(), true, Does::Update);
    }
    let caught = wait("the nodes away caught up", Duration::from_secs(60), || {
        let s = status(&mut client);
        (s["nodes"].as_array().unwrap().iter().filter(|n| n["state"] == "done").count() == 297).then_some(s)
    });
    // One fetch from where it is published, for the whole fleet.
    assert_eq!(caught["artifacts"]["fetches"][&artifact], 1, "{}", caught["artifacts"]);
    assert_eq!(fleet.seen.lock().unwrap().verified, 297);

    // Each machine's version beside places.list.
    let places = client.get("read", json!({ "name": "places.list", "args": {} }));
    assert_eq!(places["hub_version"], FROM);
}

#[test]
fn a_release_that_rolls_back_halts_at_its_canary() {
    let scratch = Scratch::new("fleet-breaker");
    let mirror = scratch.dir.join("mirror");
    publish(&mirror, TO, 3);
    let hub = hub_with_mirror(&scratch, &mirror);
    let mut client = hub.client();
    let fleet = Fleet::new();
    for i in 0..20 {
        let (id, key) = hub.pair(&format!("node-{i:02}"));
        fleet.start(hub.port, id, key, true, Does::RollBack);
    }
    wait("20 nodes connected", Duration::from_secs(30), || (fleet.connected.load(Ordering::SeqCst) >= 20).then_some(()));
    wait("the release found", Duration::from_secs(30), || (status(&mut client)["available"]["version"] == TO).then_some(()));
    client.cmd("fleet.update_start", json!({ "include_hub": false })).expect("the rollout starts");
    let halted = wait("the rollout halted", Duration::from_secs(60), || {
        let s = status(&mut client);
        (s["rollout"]["state"] == "halted").then_some(s)
    });
    assert_eq!(halted["rollout"]["wave"], 0);
    assert!(halted["rollout"]["halted"].as_str().unwrap().contains("5%"), "{}", halted["rollout"]);
    assert_eq!(halted["rollout"]["halted_code"], "too_many_failed");
    let canary = halted["nodes"].as_array().unwrap().iter().find(|n| n["state"] == "rolled_back").expect("the canary rolled back");
    assert_eq!(canary["code"], "start_failed", "{canary}");
    assert!(!halted.to_string().contains("did not say healthy"), "the node's own words stay in the hub's log");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(fleet.seen.lock().unwrap().orders.len(), 1, "nothing past the canary was told");

    // Cancelled: nothing more is sent, ever.
    client.cmd("fleet.update_cancel", json!({})).expect("cancelled");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(status(&mut client)["rollout"]["state"], "cancelled");
    assert_eq!(fleet.seen.lock().unwrap().orders.len(), 1);
}

/// The hub runs the newest release already, a hub-only one naming an older
/// node build (`node_version`) its machines are behind: that release is
/// offered to the machines alone, and rolled out with the hub left out, the
/// machines taking the build it names, though the hub took a newer seq than
/// the build's. The hub stays as it is, the machines on the build are shown
/// on the hub's release (their own version kept beside it), and once they
/// run it nothing is offered. An older version is refused, the hub left
/// out or not.
#[test]
fn machines_behind_the_node_build_the_hubs_release_names_catch_up_without_the_hub() {
    const NODE_BUILD: &str = "0.1.5";
    let scratch = Scratch::new("fleet-node-catch-up");
    let mirror = scratch.dir.join("mirror");
    let artifact = publish_to(&mirror, NODE_BUILD, 5, false);
    // The hub's release carries 0.1.5's node binaries unchanged.
    publish_as(&mirror, TO, 6, true, Published { interrupts_threads: Some(false), node_version: NODE_BUILD, ..Published::default() });
    publish_to(&mirror, "0.0.9", 1, false);
    let hub = hub_running(&scratch, &mirror, TO, &[]);
    let mut client = hub.client();
    let fleet = Fleet::new();
    for i in 0..3 {
        let (id, key) = hub.pair(&format!("node-{i}"));
        fleet.start(hub.port, id, key, true, Does::Update);
    }
    wait("3 nodes connected", Duration::from_secs(30), || (fleet.connected.load(Ordering::SeqCst) >= 3).then_some(()));
    // Each counts itself as it says hello: what it runs shows only once the
    // hub has welcomed it.
    wait("3 nodes shown connected", Duration::from_secs(30), || (status(&mut client)["nodes"].as_array().unwrap().iter().filter(|n| n["connected"] == true).count() == 3).then_some(()));

    // The hub's own release, offered to the machines alone, as interrupting their threads.
    let offered = wait("the catch-up offered", Duration::from_secs(30), || {
        let s = status(&mut client);
        (s["available"]["updates_hub"] == false).then_some(s)
    });
    let available = &offered["available"];
    assert_eq!((&available["version"], &available["updates_nodes"], &available["interrupts_threads"]), (&json!(TO), &json!(true), &json!(true)), "{available}");
    assert_eq!(offered["running"], TO);
    assert!(offered["nodes"].as_array().unwrap().iter().all(|n| n["version"] == FROM && n.get("display_version").is_none()), "behind the build: shown as they run");
    // Each one the catch-up reaches, by the hub's own test.
    assert!(offered["nodes"].as_array().unwrap().iter().all(|n| n["update_available"] == true), "{}", offered["nodes"]);
    // `fleet.status` offers it live from the release held; the record has it
    // once the next look tells it, which a start naming no version reads.
    wait("the catch-up in the record", Duration::from_secs(30), || (client.get("read", json!({ "name": "fleet.check", "args": {} }))["available"]["updates_hub"] == false).then_some(()));

    // Older, with the hub or without it: refused.
    for (version, include_hub) in [(NODE_BUILD, false), (NODE_BUILD, true), ("0.0.9", false)] {
        let refused = client.cmd("fleet.update_start", json!({ "version": version, "include_hub": include_hub })).expect_err("older than the hub");
        assert!(refused.to_string().contains("older"), "{version} {include_hub}: {refused}");
    }

    // The machines alone.
    client.cmd("fleet.update_start", json!({ "include_hub": false })).expect("the catch-up starts");
    let done = wait("the catch-up done", Duration::from_secs(60), || {
        let s = status(&mut client);
        (s["rollout"]["state"] == "done" && s["nodes"].as_array().unwrap().iter().all(|n| n["version"] == NODE_BUILD)).then_some(s)
    });
    assert_eq!((&done["rollout"]["target_version"], &done["rollout"]["include_hub"]), (&json!(TO), &json!(false)));
    let nodes = done["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 3, "{nodes:?}");
    assert!(nodes.iter().all(|n| n["state"] == "done"), "{nodes:?}");
    // On the build the hub's release certifies: shown on that release, their own version kept.
    assert!(nodes.iter().all(|n| n["display_version"] == TO), "{nodes:?}");
    assert!(nodes.iter().all(|n| n.get("update_available").is_none()), "none behind once caught up: {nodes:?}");
    assert_eq!(done["running"], TO, "the hub is left as it is");
    assert!(done["hub"]["state"] != "staging" && done["hub"]["state"] != "swapping", "{}", done["hub"]);
    {
        let seen = fleet.seen.lock().unwrap();
        assert_eq!(seen.verified, 3, "each node took the signed build: {:?}", seen.refused);
    }
    assert_eq!(done["artifacts"]["fetches"][&artifact], 1, "{}", done["artifacts"]);
    // Nothing more to offer, live and in the record.
    wait("nothing offered", Duration::from_secs(30), || status(&mut client)["available"].is_null().then_some(()));
    wait("nothing offered in the record", Duration::from_secs(30), || client.get("read", json!({ "name": "fleet.check", "args": {} }))["available"].is_null().then_some(()));
    // Places says the same.
    let places = client.get("read", json!({ "name": "places.list", "args": {} }));
    let rows: Vec<&Value> = ["machines", "nodes"].iter().filter_map(|k| places[*k].as_array()).flatten().filter(|r| r["version"] == NODE_BUILD).collect();
    assert!(!rows.is_empty() && rows.iter().all(|r| r["display_version"] == TO), "{places}");
}

/// The node build the newest release names, expired: never offered, and a
/// catch-up of the machines refused.
#[test]
fn an_expired_node_build_is_never_offered_nor_rolled_out() {
    const NODE_BUILD: &str = "0.1.5";
    let scratch = Scratch::new("fleet-node-expired");
    let mirror = scratch.dir.join("mirror");
    publish_as(&mirror, NODE_BUILD, 5, false, Published { expires_in: -60, ..Published::default() });
    publish_as(&mirror, TO, 6, true, Published { interrupts_threads: Some(false), node_version: NODE_BUILD, ..Published::default() });
    let hub = hub_running(&scratch, &mirror, TO, &[]);
    let mut client = hub.client();
    let fleet = Fleet::new();
    let (id, key) = hub.pair("node-0");
    fleet.start(hub.port, id, key, true, Does::Update);
    wait("the node connected", Duration::from_secs(30), || (fleet.connected.load(Ordering::SeqCst) >= 1).then_some(()));
    wait("a look made", Duration::from_secs(30), || (!status(&mut client)["checked_at"].is_null()).then_some(()));
    std::thread::sleep(Duration::from_millis(500));
    assert!(status(&mut client)["available"].is_null());
    let expired = client.cmd("fleet.update_start", json!({ "version": TO, "include_hub": false })).expect_err("expired");
    assert!(expired.to_string().contains("expired"), "{expired}");
    assert!(fleet.seen.lock().unwrap().orders.is_empty());
}

/// The node build the newest release names, its own manifest expired, but
/// carried by that release re-signed (under a later seq, to expire with
/// it): offered, and the machines caught up on the carried copy, which
/// each checks as it checks any release.
#[test]
fn machines_catch_up_on_the_copy_the_hubs_release_carries_once_the_builds_own_expired() {
    const NODE_BUILD: &str = "0.1.5";
    let scratch = Scratch::new("fleet-node-carried");
    let mirror = scratch.dir.join("mirror");
    let artifact = publish_as(&mirror, NODE_BUILD, 5, false, Published { expires_in: -60, ..Published::default() });
    publish_as(&mirror, TO, 7, true, Published { interrupts_threads: Some(false), node_version: NODE_BUILD, ..Published::default() });
    carry(&mirror, TO, NODE_BUILD, 6, 30 * 86_400);
    let hub = hub_running(&scratch, &mirror, TO, &[]);
    let mut client = hub.client();
    let fleet = Fleet::new();
    for i in 0..2 {
        let (id, key) = hub.pair(&format!("node-{i}"));
        fleet.start(hub.port, id, key, true, Does::Update);
    }
    wait("2 nodes connected", Duration::from_secs(30), || (fleet.connected.load(Ordering::SeqCst) >= 2).then_some(()));
    let offered = wait("the catch-up offered", Duration::from_secs(30), || {
        let s = status(&mut client);
        (s["available"]["updates_hub"] == false).then_some(s)
    });
    assert_eq!(offered["available"]["version"], TO, "{}", offered["available"]);
    // The record has it once the next look tells it, which a start naming no version reads.
    wait("the catch-up in the record", Duration::from_secs(30), || (client.get("read", json!({ "name": "fleet.check", "args": {} }))["available"]["updates_hub"] == false).then_some(()));
    client.cmd("fleet.update_start", json!({ "include_hub": false })).expect("the catch-up starts");
    let done = wait("the catch-up done", Duration::from_secs(60), || {
        let s = status(&mut client);
        (s["rollout"]["state"] == "done" && s["nodes"].as_array().unwrap().iter().all(|n| n["version"] == NODE_BUILD)).then_some(s)
    });
    assert!(done["nodes"].as_array().unwrap().iter().all(|n| n["state"] == "done"), "{}", done["nodes"]);
    {
        let seen = fleet.seen.lock().unwrap();
        assert_eq!(seen.verified, 2, "each node took the carried copy, unexpired: {:?}", seen.refused);
        assert!(seen.refused.is_empty(), "{:?}", seen.refused);
    }
    assert_eq!(done["artifacts"]["fetches"][&artifact], 1, "{}", done["artifacts"]);
    // The hub keeps the carried copy as the build's.
    let kept = Manifest::parse(&std::fs::read(scratch.dir.join(format!("hub/releases/v{NODE_BUILD}/manifest.json"))).unwrap()).unwrap();
    assert_eq!(kept.manifest_seq, 6);
}

/// A client speaking as a thread, with the token the hub gave it.
fn as_thread(hub: &Hub, thread: &str) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), common::now_ms())
}

/// Dials the hub's node line and says hello, as a sandbox's node when a
/// provider is named, and stays on the line.
async fn on_the_line(address: &str, id: &NodeId, key: &str, sandbox: Option<&SandboxProviderId>) -> tokio::task::JoinHandle<()> {
    let mut socket = welcomed(address, id, key, sandbox).await;
    tokio::spawn(async move { while let Some(Ok(_)) = socket.next().await {} })
}

/// [`on_the_line`], its line given back once the hub welcomed it.
async fn welcomed(address: &str, id: &NodeId, key: &str, sandbox: Option<&SandboxProviderId>) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    let (mut socket, _) = tokio_tungstenite::connect_async(address).await.expect("the hub's node line");
    let mut said = hello(id.as_str(), key, FROM, true, None);
    if let Some(provider) = sandbox {
        said["sandbox"] = json!(provider.to_string());
    }
    socket.send(Message::Text(said.to_string())).await.expect("the hello is sent");
    loop {
        let Some(Ok(Message::Text(text))) = tokio::time::timeout(Duration::from_secs(20), socket.next()).await.expect("an answer to the hello") else { continue };
        if matches!(serde_json::from_str::<HubFrame>(&text), Ok(HubFrame::Welcome(_))) {
            break;
        }
    }
    socket
}

/// A thread reads the versions and updates of the machines its work
/// reaches, as `places.list` shows it them: a sealed compartment's thread
/// none of a machine no place gives it. Never a sandbox's node: not one a
/// sealed compartment's work runs on, not even to that compartment's own
/// thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_never_sees_a_sandbox_node_sealed_work_runs_on() {
    let scratch = Scratch::new("fleet-sight");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(common::now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let open = member.created("thread.create", json!({ "title": "Gateway pick", "short_desc": "Restricting gateway pick.", "project": engineering }));
    let audit = member.created("thread.create", json!({ "title": "Client A audit", "short_desc": "Auditing invoices for client A.", "project": client_a }));

    // A machine, and a sandbox's node the sealed audit's work runs on.
    let mut ids = IdGen::new();
    let (office, sandboxed): (NodeId, NodeId) = (ids.id(1), ids.id(2));
    let provider: SandboxProviderId = ids.id(3);
    member.done("node.pair", json!({ "id": office, "name": "office", "public_key": pill_hub::keys::digest("office-key") }));
    member.done("node.pair", json!({ "id": sandboxed, "name": "client-a-audit-sandbox", "public_key": pill_hub::keys::digest("sandbox-key") }));
    let address = format!("ws://{}", hub.node_address());
    let _office = on_the_line(&address, &office, "office-key", None).await;
    let _sandbox = on_the_line(&address, &sandboxed, "sandbox-key", Some(&provider)).await;

    // The member sees both, the sandbox's as never updated in place.
    let seen = wait("both nodes seen", Duration::from_secs(20), || {
        let s = status(&mut member);
        let nodes = s["nodes"].as_array().unwrap().clone();
        let sandbox = nodes.iter().find(|n| n["node"] == sandboxed.as_str()).cloned();
        (nodes.len() == 2 && sandbox.as_ref().is_some_and(|n| n["state"] == "skipped")).then_some(s)
    });
    assert!(seen.to_string().contains("client-a-audit-sandbox"));

    // An open thread: the machine; the sealed audit itself: none, as no
    // place gives it one. Neither the sandbox's node.
    for (thread, reached) in [(&open, true), (&audit, false)] {
        let mut client = as_thread(&hub, thread);
        let read = status(&mut client);
        let nodes = read["nodes"].as_array().unwrap();
        assert_eq!(nodes.iter().map(|n| n["node"].as_str().unwrap()).collect::<Vec<_>>(), reached.then_some(office.as_str()).into_iter().collect::<Vec<_>>(), "{read}");
        assert_eq!(read["total"], u8::from(reached));
        assert_eq!(read.to_string().contains(office.as_str()), reached, "{read}");
        assert!(!read.to_string().contains(sandboxed.as_str()) && !read.to_string().contains("client-a-audit-sandbox"), "{read}");
        // Nor through the filter for skipped nodes.
        let skipped = client.get("read", json!({ "name": "fleet.status", "args": { "state": "skipped" } }));
        assert_eq!(skipped["nodes"], json!([]), "{skipped}");
    }
}

/// Attaches an Agent-Managed server as `thread` through the cloud
/// integration's `Work` profile, on the member's yes, and joins it: its
/// node, `n` of the ids made here.
async fn attached(hub: &Hub, member: &mut Client, thread: &str, label: &str, n: i64) -> NodeId {
    let sent = as_thread(hub, thread).done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": label, "transport": "outbound_join", "purpose": "Serve the project" }));
    let ask = &sent["output"]["ask"];
    let (id, part) = (ask["id"].as_str().unwrap_or_else(|| panic!("no ask was raised: {sent}")), &ask["parts"][0]["id"]);
    let answered = member.done("ask.answer", json!({ "ask": id, "part": part, "value": { "kind": "yes" } }));
    let token = answered["output"]["token"].as_str().unwrap_or_else(|| panic!("no token: {answered}"));
    let node: NodeId = IdGen::new().id(n);
    let mut said = hello(node.as_str(), &format!("{}{n:016}", "k".repeat(24)), FROM, true, None);
    said["join"] = json!(token);
    said["machine"] = json!("ubuntu-4gb");
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{}", hub.node_address())).await.expect("the hub's node line");
    socket.send(Message::Text(said.to_string())).await.expect("the hello is sent");
    loop {
        match tokio::time::timeout(Duration::from_secs(20), socket.next()).await.expect("an answer to the join") {
            Some(Ok(Message::Text(text))) => {
                assert!(matches!(serde_json::from_str::<HubFrame>(&text), Ok(HubFrame::Welcome(_))), "{label} did not join: {text}");
                return node;
            }
            Some(Ok(_)) => continue,
            other => panic!("{label} did not join: {other:?}"),
        }
    }
}

/// An Agent-Managed server is told of in `fleet.status` to the member and
/// to its own project's threads alone: never to another project's, to a
/// Home thread, nor across a sealed wall, either way. The workspace's own
/// machine stays told to every thread whose work reaches it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_sees_its_own_projects_agent_managed_servers_alone() {
    let scratch = Scratch::new("fleet-agent-managed");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(common::now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    member.done("integration.connect", json!({ "integration_id": CLOUD }));
    member.created("integration.profile_add", json!({ "integration_id": CLOUD, "name": "Work" }));

    let shop = member.created("project.create", json!({ "name": "Shop" }));
    let other = member.created("project.create", json!({ "name": "Other" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let ops = member.created("thread.create", json!({ "title": "Ops", "harness": "a-harness", "project": shop }));
    let elsewhere = member.created("thread.create", json!({ "title": "Elsewhere", "harness": "a-harness", "project": other }));
    let audit = member.created("thread.create", json!({ "title": "Audit", "harness": "a-harness", "project": client_a }));
    let home = member.created("thread.create", json!({ "title": "Errands", "harness": "a-harness" }));

    // The workspace's own machine, an open project's server and a sealed
    // project's.
    let office: NodeId = IdGen::new().id(1);
    member.done("node.pair", json!({ "id": office, "name": "office", "public_key": pill_hub::keys::digest("office-key") }));
    let shop_box = attached(&hub, &mut member, &ops, "Shop box", 2).await;
    let audit_box = attached(&hub, &mut member, &audit, "Audit box", 3).await;
    for (node, project) in [(&shop_box, &shop), (&audit_box, &client_a)] {
        let row = member.get("row", json!({ "kind": "node", "id": node }))["row"].clone();
        assert_eq!(row["agent_managed"]["owner_project"], project.as_str(), "the premise: {row}");
    }

    let every = [(&office, "office"), (&shop_box, "Shop box"), (&audit_box, "Audit box")];
    let told = |client: &mut Client, who: &str, wanted: &[&NodeId]| {
        let read = status(client);
        let mut listed: Vec<&str> = read["nodes"].as_array().unwrap().iter().map(|n| n["node"].as_str().unwrap()).collect();
        let mut wanted: Vec<&str> = wanted.iter().map(|n| n.as_str()).collect();
        listed.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(listed, wanted, "{who}: {read}");
        assert_eq!(read["total"], wanted.len(), "{who}: {read}");
        // Nor anywhere else in the answer, by id or by name.
        let said = read.to_string();
        for (node, name) in every.iter().filter(|(node, _)| !wanted.contains(&node.as_str())) {
            assert!(!said.contains(node.as_str()) && !said.contains(name), "{who} is told of {name}: {read}");
        }
    };
    told(&mut member, "the member", &[&office, &shop_box, &audit_box]);
    told(&mut as_thread(&hub, &ops), "the Shop's thread", &[&office, &shop_box]);
    told(&mut as_thread(&hub, &elsewhere), "another project's thread", &[&office]);
    told(&mut as_thread(&hub, &home), "a Home thread", &[&office]);
    told(&mut as_thread(&hub, &audit), "the sealed project's thread", &[&audit_box]);
}

/// A machine taking an update says so in `hub.status` and in its row of
/// `record.rows`, where it reads as running and connected all the while it
/// refuses commands from elsewhere: its state, the version, how far it is,
/// never its own words for a failure. One with none under way says nothing
/// of it, and a thread hears it of the machines its work reaches alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hub_status_and_the_nodes_rows_say_an_update_under_way() {
    let scratch = Scratch::new("fleet-nodes-update");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(common::now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let open = member.created("thread.create", json!({ "title": "Gateway pick", "short_desc": "Restricting gateway pick.", "project": engineering }));
    let audit = member.created("thread.create", json!({ "title": "Client A audit", "short_desc": "Auditing invoices for client A.", "project": client_a }));

    let mut ids = IdGen::new();
    let (office, idle): (NodeId, NodeId) = (ids.id(1), ids.id(2));
    member.done("node.pair", json!({ "id": office, "name": "office", "public_key": pill_hub::keys::digest("office-key") }));
    member.done("node.pair", json!({ "id": idle, "name": "idle", "public_key": pill_hub::keys::digest("idle-key") }));
    let address = format!("ws://{}", hub.node_address());
    let mut line = welcomed(&address, &office, "office-key", None).await;
    let _idle = on_the_line(&address, &idle, "idle-key", None).await;

    // What `hub.status` and the row say of `node`'s update: None when the
    // key is not there at all.
    let in_status = |client: &mut Client, node: &NodeId| {
        let status = client.get("read", json!({ "name": "hub.status", "args": {} }));
        let each = status["nodes"]["each"].as_array().unwrap().iter().find(|n| n["id"] == node.as_str()).cloned();
        each.unwrap_or_else(|| panic!("{node} not in {status}")).get("update").cloned()
    };
    let rows = |client: &mut Client, more: Value| {
        let mut args = json!({ "collection": "nodes" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        client.get("read", json!({ "name": "record.rows", "args": args }))
    };
    let in_rows = |client: &mut Client, more: Value, node: &NodeId| {
        let read = rows(client, more);
        let row = read["rows"].as_array().unwrap().iter().find(|n| n["id"] == node.as_str()).cloned();
        row.unwrap_or_else(|| panic!("{node} not in {read}")).get("update").cloned()
    };

    for node in [&office, &idle] {
        assert_eq!(in_status(&mut member, node), None);
        assert_eq!(in_rows(&mut member, json!({}), node), None);
    }

    let word = |state: NodeUpdateState, progress: Option<UpdateProgress>, error: Option<&str>| {
        let report = UpdateReport { id: "upd-1".into(), version: TO.into(), state, error: error.map(str::to_owned), code: None, progress };
        Message::Text(serde_json::to_string(&NodeFrame::UpdateState(report)).unwrap())
    };
    let shown = [
        (NodeUpdateState::Staging, Some(UpdateProgress::at(UpdateStage::Unpacking)), None, json!({ "state": "staging", "version": TO, "progress": { "stage": "unpacking" } })),
        (NodeUpdateState::Swapping, None, None, json!({ "state": "swapping", "version": TO })),
        (NodeUpdateState::Failed, None, Some("no room in /home/ana"), json!({ "state": "failed", "version": TO })),
        (NodeUpdateState::RolledBack, None, None, json!({ "state": "rolled_back", "version": TO })),
        (NodeUpdateState::Draining, Some(UpdateProgress::draining(Some(2))), None, json!({ "state": "draining", "version": TO, "progress": { "stage": "draining", "active_turns": 2 } })),
    ];
    for (state, progress, error, want) in shown {
        line.send(word(state, progress, error)).await.unwrap();
        wait("the update told in hub.status", Duration::from_secs(20), || (in_status(&mut member, &office).as_ref() == Some(&want)).then_some(()));
        assert_eq!(in_rows(&mut member, json!({}), &office), Some(want));
    }

    // Draining now: in every shape of the row, to the member and to a
    // thread whose work reaches the machine; the other machine says none.
    let draining = json!({ "state": "draining", "version": TO, "progress": { "stage": "draining", "active_turns": 2 } });
    let mut worker = as_thread(&hub, &open);
    for client in [&mut member, &mut worker] {
        assert_eq!(in_status(client, &office), Some(draining.clone()));
        assert_eq!(in_status(client, &idle), None);
        for more in [json!({}), json!({ "id": office }), json!({ "view": "brief" }), json!({ "view": "full" }), json!({ "fields": ["id", "update"] })] {
            assert_eq!(in_rows(client, more.clone(), &office), Some(draining.clone()), "{more}");
        }
        // Asked for by name where there is none: no unknown key, and none.
        let read = rows(client, json!({ "id": idle, "fields": ["id", "update"] }));
        assert_eq!((&read["rows"], read.get("unknown_fields")), (&json!([{ "id": idle }]), None), "{read}");
        // Not asked for: left out.
        assert_eq!(rows(client, json!({ "id": office, "fields": ["id"] }))["rows"], json!([{ "id": office }]));
    }
    let mut sealed_off = as_thread(&hub, &audit);
    let read = rows(&mut sealed_off, json!({}));
    assert_eq!(read["rows"], json!([]), "{read}");
    let status = sealed_off.get("read", json!({ "name": "hub.status", "args": {} }));
    assert_eq!(status["nodes"]["each"], json!([]), "{status}");

    // Over, or never under way: nothing said again.
    for state in [NodeUpdateState::Current, NodeUpdateState::Done, NodeUpdateState::Skipped] {
        line.send(word(NodeUpdateState::Draining, None, None)).await.unwrap();
        wait("the update told again", Duration::from_secs(20), || in_status(&mut member, &office).map(drop));
        line.send(word(state, None, None)).await.unwrap();
        wait("the update no longer told", Duration::from_secs(20), || in_status(&mut member, &office).is_none().then_some(()));
        assert_eq!(in_rows(&mut member, json!({}), &office), None, "{state:?}");
    }

    // Away: what it staged or drained may have stopped since, so neither is
    // said, while one that went as it swapped is restarting onto the version.
    let connected = |client: &mut Client| {
        let status = client.get("read", json!({ "name": "hub.status", "args": {} }));
        status["nodes"]["each"].as_array().unwrap().iter().find(|n| n["id"] == office.as_str()).unwrap()["connected"] == true
    };
    let swapping = json!({ "state": "swapping", "version": TO });
    for (state, away) in [(NodeUpdateState::Staging, None), (NodeUpdateState::Draining, None), (NodeUpdateState::Swapping, Some(swapping.clone()))] {
        line.send(word(state, None, None)).await.unwrap();
        wait("the update told while connected", Duration::from_secs(20), || in_status(&mut member, &office).filter(|told| told["state"] == json!(state)));
        line.close(None).await.unwrap();
        wait("the machine away", Duration::from_secs(20), || (!connected(&mut member)).then_some(()));
        wait("what is said of it away", Duration::from_secs(20), || (in_status(&mut member, &office) == away).then_some(()));
        assert_eq!(in_rows(&mut member, json!({}), &office), away, "{state:?}");
        // Back: nothing is said until it speaks of one again.
        line = welcomed(&address, &office, "office-key", None).await;
        wait("the machine back, nothing said of it", Duration::from_secs(20), || (connected(&mut member) && in_status(&mut member, &office).is_none()).then_some(()));
    }

    // Let go of as it swapped, which is said of one away: no longer in
    // `hub.status`, and its row says nothing of an update.
    line.send(word(NodeUpdateState::Swapping, None, None)).await.unwrap();
    wait("the swap told", Duration::from_secs(20), || (in_rows(&mut member, json!({}), &office).as_ref() == Some(&swapping)).then_some(()));
    member.done("node.revoke", json!({ "node": office }));
    let read = rows(&mut member, json!({ "id": office }));
    assert_eq!(read["rows"][0]["revoked"], true, "{read}");
    assert_eq!(read["rows"][0].get("update"), None, "{read}");
    let status = member.get("read", json!({ "name": "hub.status", "args": {} }));
    assert!(status["nodes"]["each"].as_array().unwrap().iter().all(|n| n["id"] != office.as_str()), "{status}");
}

/// The hub started with `redpill_enabled` (as `PILL_HUB_REDPILL` sets it)
/// says so in `fleet.status`, to the member and to a thread alike; one
/// started as any other says it does not. The flag is the config's, set
/// here directly: no environment is touched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fleet_status_says_the_redpill_track_as_the_hub_was_started() {
    for enabled in [true, false] {
        let scratch = Scratch::new(if enabled { "fleet-redpill-on" } else { "fleet-redpill-off" });
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(common::now_ms()));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        assert!(!config.redpill_enabled, "off unless the hub is told");
        config.redpill_enabled = enabled;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        let read = status(&mut member);
        assert_eq!(read["redpill_enabled"], json!(enabled), "{read}");
        assert_eq!(read["channel"], "stable", "{read}");

        let project = member.created("project.create", json!({ "name": "Engineering" }));
        let thread = member.created("thread.create", json!({ "title": "Release check", "short_desc": "Reading the release track.", "project": project }));
        let read = status(&mut as_thread(&hub, &thread));
        assert_eq!(read["redpill_enabled"], json!(enabled), "{read}");
    }
}

// --- [B105] a cancelled rollout ------------------------------------------------

/// What a stand-in node does with a cancel of the order it drains.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OnCancel {
    /// Stops before its swap and says `current`, as `pill-node` does now.
    Stops,
    /// Knows no cancel (a node from before it): swaps all the same, and
    /// comes back done on the target, or on its old version rolled back.
    SwapsAnyway(NodeUpdateState),
    /// Knows no cancel and drains on, saying so every half second.
    DrainsOn,
}

/// What every stand-in node heard: the orders and the cancels, by node.
#[derive(Default)]
struct Heard {
    orders: Vec<(String, String)>,
    cancels: Vec<(String, String)>,
}

fn update_state(order: &UpdateOrder, state: NodeUpdateState) -> Message {
    Message::Text(serde_json::to_string(&NodeFrame::UpdateState(UpdateReport { id: order.id.clone(), version: order.version.clone(), state, error: None, code: None, progress: None })).unwrap())
}

/// A node that stages and drains an order (as if turns ran on it), and
/// does with a cancel what `on_cancel` says.
async fn draining_node(port: u16, id: String, key: String, on_cancel: OnCancel, heard: Arc<Mutex<Heard>>, connected: Arc<AtomicUsize>) {
    let mut version = FROM.to_owned();
    let mut outcome = None;
    let mut first = true;
    loop {
        let Ok((mut socket, _)) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}")).await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        if socket.send(Message::Text(hello(&id, &key, &version, true, outcome.take()).to_string())).await.is_err() {
            continue;
        }
        if first {
            connected.fetch_add(1, Ordering::SeqCst);
            first = false;
        }
        let mut draining: Option<UpdateOrder> = None;
        let mut every = tokio::time::interval(Duration::from_millis(500));
        let mut swapped = false;
        loop {
            tokio::select! {
                message = socket.next() => {
                    let Some(Ok(message)) = message else { break };
                    let Message::Text(text) = message else { continue };
                    match serde_json::from_str::<HubFrame>(&text) {
                        Ok(HubFrame::Update(order)) => {
                            heard.lock().unwrap().orders.push((id.clone(), order.id.clone()));
                            let _ = socket.send(update_state(&order, NodeUpdateState::Staging)).await;
                            let _ = socket.send(update_state(&order, NodeUpdateState::Draining)).await;
                            draining = Some(order);
                        }
                        Ok(HubFrame::UpdateCancel(cancel)) => {
                            heard.lock().unwrap().cancels.push((id.clone(), cancel.id.clone()));
                            let Some(order) = draining.clone().filter(|o| o.id == cancel.id) else { continue };
                            match on_cancel {
                                OnCancel::Stops => {
                                    let _ = socket.send(update_state(&order, NodeUpdateState::Current)).await;
                                    draining = None;
                                }
                                OnCancel::SwapsAnyway(back) => {
                                    let _ = socket.send(update_state(&order, NodeUpdateState::Swapping)).await;
                                    let _ = socket.close(None).await;
                                    if back == NodeUpdateState::Done {
                                        version = order.version.clone();
                                    }
                                    let code = (back == NodeUpdateState::RolledBack).then_some(pill_proto::fleet::FailureCode::StartFailed);
                                    outcome = Some(UpdateOutcome { id: order.id.clone(), to: order.version.clone(), state: back, error: None, code });
                                    swapped = true;
                                    break;
                                }
                                OnCancel::DrainsOn => {}
                            }
                        }
                        _ => {}
                    }
                }
                _ = every.tick() => {
                    if let Some(order) = draining.as_ref() {
                        let _ = socket.send(update_state(order, NodeUpdateState::Draining)).await;
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(if swapped { 200 } else { 100 })).await;
    }
}

/// The `update` badge and version `places.list` shows for a machine.
fn place_of(client: &mut Client, node: &str) -> Value {
    let places = client.get("read", json!({ "name": "places.list", "args": {} }));
    let row = places["machines"].as_array().unwrap().iter().find(|m| m["id"] == node).cloned();
    row.unwrap_or_else(|| panic!("{node} not in places.list: {places}"))
}

fn node_in(status: &Value, node: &str) -> Value {
    status["nodes"].as_array().unwrap().iter().find(|n| n["node"] == node).cloned().unwrap_or_else(|| panic!("{node} not in {status}"))
}

/// Starts a rollout on a hub with a release of `TO`, with `nodes` draining
/// nodes, and waits for the canary to drain: the hub, its client, what the
/// nodes heard, their ids, and the canary's.
struct Rollout {
    // Dropped in this order: the nodes, then the hub, then its folder.
    runtime: tokio::runtime::Runtime,
    client: Client,
    _hub: HubProcess,
    _scratch: Scratch,
    heard: Arc<Mutex<Heard>>,
    ids: Vec<String>,
    canary: String,
}

fn draining_rollout(name: &str, nodes: &[(&str, OnCancel)], more: &[(&str, &str)]) -> Rollout {
    let scratch = Scratch::new(name);
    let mirror = scratch.dir.join("mirror");
    publish(&mirror, TO, 5);
    let hub = hub_with_mirror_and(&scratch, &mirror, more);
    let mut client = hub.client();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let heard: Arc<Mutex<Heard>> = Arc::default();
    let connected: Arc<AtomicUsize> = Arc::default();
    let mut ids = Vec::new();
    for (name, on_cancel) in nodes {
        let (id, key) = hub.pair(name);
        ids.push(id.clone());
        runtime.spawn(draining_node(hub.port, id, key, *on_cancel, heard.clone(), connected.clone()));
    }
    wait("the nodes connected", Duration::from_secs(30), || (connected.load(Ordering::SeqCst) >= nodes.len()).then_some(()));
    wait("the release found", Duration::from_secs(30), || (status(&mut client)["available"]["version"] == TO).then_some(()));
    client.cmd("fleet.update_start", json!({ "include_hub": false })).expect("the rollout starts");
    let canary = wait("the canary draining", Duration::from_secs(30), || {
        let s = status(&mut client);
        s["nodes"].as_array().unwrap().iter().find(|n| n["state"] == "draining").map(|n| n["node"].as_str().unwrap().to_owned())
    });
    let row = place_of(&mut client, &canary);
    assert_eq!(row["update"]["state"], "draining", "{row}");
    Rollout { runtime, client, _hub: hub, _scratch: scratch, heard, ids, canary }
}

/// Called off mid-drain: the draining node alone is told (never the one
/// still waiting), stops and says `current`; the counts no longer say
/// anything is updating, and `fleet.status` and `places.list` show every
/// node settled.
#[test]
fn a_cancelled_rollout_calls_off_the_draining_node_and_settles_clean() {
    let Rollout { runtime: _runtime, mut client, _hub, _scratch, heard, ids, canary } = draining_rollout("fleet-cancel-drain", &[("node-a", OnCancel::Stops), ("node-b", OnCancel::Stops)], &[]);
    assert_eq!(heard.lock().unwrap().orders.len(), 1, "the canary alone was told");
    client.cmd("fleet.update_cancel", json!({})).expect("cancelled");
    let settled = wait("the rollout settled", Duration::from_secs(30), || {
        let s = status(&mut client);
        let counts = &s["rollout"]["counts"];
        (s["rollout"]["state"] == "cancelled" && counts["updating"] == 0 && counts["waiting"] == 0).then_some(s)
    });
    {
        let heard = heard.lock().unwrap();
        let order = heard.orders[0].1.clone();
        assert_eq!(heard.cancels, [(canary.clone(), order)], "the draining node alone is told, once");
    }
    for id in &ids {
        let node = node_in(&settled, id);
        assert_eq!(node["state"], "current", "{node}");
        assert_eq!(node["version"], FROM, "{node}");
        assert_eq!(node["connected"], true, "{node}");
        let place = place_of(&mut client, id);
        assert_eq!(place["update"]["state"], "current", "{place}");
        assert_eq!(place["version"], FROM, "{place}");
    }
    assert_eq!(settled["rollout"]["counts"]["queued_offline"], 0, "{}", settled["rollout"]);
    // Nothing more is sent, ever.
    std::thread::sleep(Duration::from_millis(500));
    let heard = heard.lock().unwrap();
    assert_eq!((heard.orders.len(), heard.cancels.len()), (1, 1));
}

/// A node too old to know the cancel swaps anyway: it is settled by what
/// it comes back on, done on the target or rolled back, in the book, the
/// counts, `fleet.status` (with the version it runs now, never `swapping`)
/// and `places.list`.
fn a_node_that_swaps_anyway_is_settled(back: NodeUpdateState) {
    let name = if back == NodeUpdateState::Done { "fleet-cancel-swapped" } else { "fleet-cancel-rolled-back" };
    let Rollout { runtime: _runtime, mut client, _hub, _scratch, heard, canary, .. } = draining_rollout(name, &[("node-old", OnCancel::SwapsAnyway(back))], &[]);
    client.cmd("fleet.update_cancel", json!({})).expect("cancelled");
    let (state, version) = if back == NodeUpdateState::Done { ("done", TO) } else { ("rolled_back", FROM) };
    let settled = wait("the node settled", Duration::from_secs(30), || {
        let s = status(&mut client);
        (node_in(&s, &canary)["state"] == state && s["rollout"]["counts"]["updating"] == 0).then_some(s)
    });
    assert_eq!(heard.lock().unwrap().cancels.len(), 1, "it was told, and swapped all the same");
    let node = node_in(&settled, &canary);
    assert_eq!(node["version"], version, "{node}");
    assert_eq!(node["connected"], true, "{node}");
    let counts = &settled["rollout"]["counts"];
    assert_eq!(settled["rollout"]["state"], "cancelled");
    if back == NodeUpdateState::Done {
        assert_eq!(counts["done"], 1, "{counts}");
    } else {
        assert_eq!(counts["rolled_back"], 1, "{counts}");
        assert_eq!(node["code"], "start_failed", "{node}");
    }
    let place = place_of(&mut client, &canary);
    assert_eq!(place["update"]["state"], state, "{place}");
    assert_eq!(place["version"], version, "{place}");
}

#[test]
fn a_node_that_swaps_anyway_after_the_cancel_is_done_on_the_target() {
    a_node_that_swaps_anyway_is_settled(NodeUpdateState::Done);
}

#[test]
fn a_node_that_swaps_anyway_after_the_cancel_and_rolls_back_is_rolled_back() {
    a_node_that_swaps_anyway_is_settled(NodeUpdateState::RolledBack);
}

/// A node too old to know the cancel that drains on, saying so every half
/// second, is failed a deadline after the cancel: nothing stays updating.
#[test]
fn a_node_that_ignores_the_cancel_and_drains_on_fails_at_the_deadline() {
    let Rollout { runtime: _runtime, mut client, _hub, _scratch, heard, canary, .. } = draining_rollout("fleet-cancel-ignored", &[("node-old", OnCancel::DrainsOn)], &[("PILL_HUB_FLEET_DEADLINE_MS", "3000")]);
    // Each word of its drain puts the rollout's own deadline off.
    std::thread::sleep(Duration::from_millis(3_500));
    assert_eq!(node_in(&status(&mut client), &canary)["state"], "draining");
    client.cmd("fleet.update_cancel", json!({})).expect("cancelled");
    let settled = wait("the node failed", Duration::from_secs(30), || {
        let s = status(&mut client);
        (node_in(&s, &canary)["state"] == "failed").then_some(s)
    });
    assert!(!heard.lock().unwrap().cancels.is_empty(), "it was told");
    assert_eq!(node_in(&settled, &canary)["code"], "timed_out");
    wait("the counts settled", Duration::from_secs(10), || {
        let s = status(&mut client);
        (s["rollout"]["counts"]["updating"] == 0 && s["rollout"]["counts"]["failed"] == 1).then_some(())
    });
    assert_eq!(place_of(&mut client, &canary)["update"]["state"], "failed");
}

/// [B105 follow-up] The canary is revoked while it drains: its part
/// settles `skipped` (not connected), nothing is left updating for it, the
/// breaker never counts it, and the next wave goes out.
#[test]
fn a_node_revoked_while_it_drains_is_skipped_and_the_next_wave_goes_out() {
    let Rollout { runtime: _runtime, mut client, _hub, _scratch, heard, ids, canary } = draining_rollout("fleet-revoked-drain", &[("node-a", OnCancel::Stops), ("node-b", OnCancel::Stops)], &[]);
    let other = ids.iter().find(|id| **id != canary).unwrap().clone();
    client.done("node.revoke", json!({ "node": canary }));
    let settled = wait("the revoked canary settled and the next wave told", Duration::from_secs(30), || {
        let s = status(&mut client);
        (node_in(&s, &canary)["state"] == "skipped" && node_in(&s, &other)["state"] == "draining").then_some(s)
    });
    let gone = node_in(&settled, &canary);
    assert_eq!(gone["connected"], false, "{gone}");
    assert!(gone.get("code").is_none_or(Value::is_null), "{gone}");
    let rollout = &settled["rollout"];
    assert_eq!(rollout["state"], "rolling", "{rollout}");
    wait("the counts settled", Duration::from_secs(10), || {
        let c = status(&mut client)["rollout"]["counts"].clone();
        (c["skipped"] == 1 && c["updating"] == 1 && c["failed"] == 0 && c["rolled_back"] == 0).then_some(())
    });
    let heard = heard.lock().unwrap();
    assert_eq!(heard.orders.iter().filter(|(id, _)| *id == other).count(), 1, "the next wave was told");
    assert!(heard.cancels.is_empty(), "{:?}", heard.cancels);
}
