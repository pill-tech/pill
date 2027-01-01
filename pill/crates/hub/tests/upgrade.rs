//! The hub updating itself under `pill-watchdog`, for real: two builds of
//! `pill-hub` whose records differ by a real migration (this one at
//! schema 23, one built with `--features next-schema` at schema 24, whose
//! step backfills and indexes every event), the release signed and on a
//! mirror on disk, and four nodes of different versions on the node line
//! all through it: one of the new version, one of the version before that
//! cannot update itself, one of the version before that (a hello with no
//! handshake at all), and a sandbox's.
//!
//! Shown, with the real binaries: the hub finds the release, rolls it out
//! (the nodes skipped or current), then stages it, self-checks it, stops
//! with 76; the watchdog snapshots the databases, swaps, the new hub
//! migrates the record 23 → 24 and comes up; the clients' address answers
//! the holding page in between and never goes dark; every node is back on
//! the new hub; the rollout is done, and the watchdog keeps the new
//! version as the one seen healthy. Then a release that dies after it
//! migrated is put back: the old binary, the schema-23 record, the old hub
//! up again, and the record the failed release migrated kept aside. And a
//! hub that runs its machine's node from `PillNode.app`, as `install.sh` has
//! it on macOS, updates that app with itself: put back with the rest, left
//! alone by a release that leaves the node running, and a release whose app
//! holds no node that runs never swapped in at all. (On Linux, where no
//! signature is asked of it.)
//!
//! Unix only: its releases are `/bin/sh` wrappers, stopped by a `SIGTERM`.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::{free_port, wait, Client, Scratch};
use futures_util::{SinkExt, StreamExt};
use pill_proto::wire::{Carries, Hello, NodeFrame, WIRE_VERSION};
use pill_proto::NodeId;
use pill_release::slsa;
use pill_release::slsa::test::{require_provenance, signed_root, Provenance, Sigstore, ROTATED, SIGSTORE};
use pill_release::{Artifact, Manifest, ProtocolRange};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const FROM: &str = "0.1.0";
const TO: &str = "0.2.0";

fn cargo_build(args: &[&str], build_dir: Option<&Path>) {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut command = Command::new(cargo);
    // rustc's own threads overflow a lowered stack.
    command.args(["build", "-q"]).args(args).current_dir(env!("CARGO_MANIFEST_DIR")).env_remove("RUST_MIN_STACK");
    if let Some(dir) = build_dir {
        command.env("CARGO_BUILD_BUILD_DIR", dir);
    }
    // What cargo says of this package to its running tests. ring's build script
    // is run again when any of it changes, so with it here ring and all above
    // it, this build's hub too, would be built again now and by the next cargo.
    for (name, _) in std::env::vars_os() {
        let known = name.to_string_lossy();
        if known == "OUT_DIR" || ["CARGO_PKG_", "CARGO_MANIFEST_", "CARGO_BIN_EXE_"].iter().any(|of| known.starts_with(of)) {
            command.env_remove(&name);
        }
    }
    let built = command.status().expect("cargo runs");
    assert!(built.success(), "cargo build {args:?}");
}

/// Names a hub already built one schema step on, by its whole path, for a
/// run that made one beforehand: it is used as it is and nothing is built.
/// It has to be of this same source, built with `--features
/// next-schema,pill-release/test-fixtures`; the tests' own checks of the
/// schema it migrates to fail on this build's plain hub.
const NEXT_HUB: &str = "PILL_UPGRADE_TEST_HUB_BIN";

/// This build's hub, the watchdog beside it, and a hub one schema step on.
/// Worked out once for the tests of this process; under nextest, where each
/// has a process of its own, the second finds cargo's build of the first.
fn binaries() -> (PathBuf, PathBuf, PathBuf) {
    static BUILT: OnceLock<(PathBuf, PathBuf, PathBuf)> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let hub = PathBuf::from(env!("CARGO_BIN_EXE_pill-hub"));
            let watchdog = hub.with_file_name("pill-watchdog");
            if !watchdog.exists() {
                cargo_build(&["-p", "pill-watchdog"], None);
            }
            let next = match std::env::var_os(NEXT_HUB).filter(|at| !at.is_empty()) {
                Some(at) => {
                    let at = PathBuf::from(at);
                    // Never a quiet build in its place: whoever set it meant it.
                    assert!(at.is_absolute() && at.is_file(), "{NEXT_HUB} is not the whole path of a file: {}", at.display());
                    at
                }
                None => build_next(&hub),
            };
            (hub, watchdog, next)
        })
        .clone()
}

/// Builds the hub one schema step on. It is a program of its own, not this
/// build's hub again: `next-schema` changes the record and all that is built
/// on it. Everything below the record is the same, so cargo is pointed at
/// this build's own intermediates (`build-dir`), under the same profile, and
/// asked for this test's target, which gives the dependencies the features
/// they have here (dev-dependencies' included): it compiles only what differs.
/// The finished program goes to a folder of its own (`target-dir`), so this
/// build's `pill-hub`, which other tests run, is never replaced.
fn build_next(hub: &Path) -> PathBuf {
    let profile = hub.parent().unwrap();
    let target = profile.parent().unwrap();
    let next_target = target.join("next-schema");
    let next = next_target.join(profile.file_name().unwrap()).join("pill-hub");
    let dir = next_target.to_string_lossy().into_owned();
    // `cargo test`'s profile is `test` (its programs in debug/); any other has its folder's name.
    let as_here = match profile.file_name().unwrap().to_str().unwrap() {
        "debug" => "test",
        named => named,
    };
    cargo_build(&["-p", "pill-hub", "--test", "upgrade", "--features", "next-schema,pill-release/test-fixtures", "--profile", as_here, "--target-dir", &dir], Some(target));
    assert!(next.exists(), "{}", next.display());
    next
}

/// A `pill-hub` that is `real` at `version`.
fn wrapper(path: &Path, real: &Path, version: &str, dies_after_s: Option<u32>) {
    let run = match dies_after_s {
        // Comes up, migrates, then dies before its probation ends.
        Some(s) => format!("if [ \"$1\" = run ]; then \"{real}\" \"$@\" & p=$!; sleep {s}; kill -9 $p; exit 1; fi\nexec \"{real}\" \"$@\"\n", real = real.display()),
        None => format!("exec \"{}\" \"$@\"\n", real.display()),
    };
    std::fs::write(path, format!("#!/bin/sh\nexport PILL_APP_VERSION={version}\n{run}")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A release of `version` whose `pill-hub` is `real`, signed, on the mirror.
fn publish(mirror: &Path, version: &str, seq: u64, real: &Path, dies_after_s: Option<u32>, by: Sigstore) {
    publish_with(mirror, version, seq, real, dies_after_s, by, None, |_| {});
}

/// [`publish`], with a file of more in its folder, and its manifest as `says`
/// leaves it.
#[allow(clippy::too_many_arguments)]
fn publish_with(mirror: &Path, version: &str, seq: u64, real: &Path, dies_after_s: Option<u32>, by: Sigstore, more: Option<&dyn Fn(&Path)>, says: impl FnOnce(&mut Manifest)) {
    let (os, arch) = (pill_release::manifest::this_os(), pill_release::manifest::this_arch());
    let name = pill_release::manifest::tarball_name(version, os, arch);
    let dir = mirror.join(format!("v{version}"));
    let folder = dir.join(format!("pill-v{version}-{os}-{arch}"));
    std::fs::create_dir_all(&folder).unwrap();
    wrapper(&folder.join("pill-hub"), real, version, dies_after_s);
    if let Some(more) = more {
        more(&folder);
    }
    let made = Command::new("tar").arg("-czf").arg(dir.join(&name)).arg("-C").arg(&dir).arg(folder.file_name().unwrap()).status().unwrap();
    assert!(made.success());
    std::fs::remove_dir_all(&folder).unwrap();
    let bytes = std::fs::read(dir.join(&name)).unwrap();
    use sha2::Digest;
    let now = common::now_ms() as u64 / 1000;
    let mut manifest = Manifest {
        schema: 1,
        channel: "stable".into(),
        version: version.into(),
        manifest_seq: seq,
        published_at: now,
        expires_at: now + 86_400,
        root_version: 1,
        commit: "0".repeat(40),
        protocol_range: ProtocolRange { min: 1, max: WIRE_VERSION },
        min_node_version: "0.0.1".into(),
        min_native_version: None,
        interrupts_threads: None,
        node_version: String::new(),
        schema_version: 24,
        notes: String::new(),
        installers: Default::default(),
        artifacts: vec![Artifact {
            name: name.clone(),
            os: os.into(),
            arch: arch.into(),
            kind: "cli".into(),
            sha256: pill_release::trust::hex(&sha2::Sha256::digest(&bytes)),
            size: bytes.len() as u64,
            url: format!("file://{}", dir.join(&name).display()),
            mirrors: Vec::new(),
        }],
    };
    says(&mut manifest);
    let text = manifest.render();
    let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
    for at in [dir.join("manifest.json"), mirror.join("channels/stable.json")] {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, &text).unwrap();
        std::fs::write(at.with_extension("json.sig"), &sig).unwrap();
    }
    // Its provenance, by a Sigstore the hub knows, or one it does not yet:
    // then with the root that names it, signed by the release keys.
    std::fs::write(dir.join(slsa::BUNDLE), Provenance::of(&manifest, now).signed_by(by).bundle()).unwrap();
    if by != SIGSTORE {
        let root = by.root(2);
        std::fs::write(dir.join(slsa::ROOT_UPDATE), &root).unwrap();
        std::fs::write(dir.join(format!("{}.sig", slsa::ROOT_UPDATE)), signed_root(&root)).unwrap();
    }
}

/// A node on the node line, of a given kind, back after every restart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// On the new version already, and able to update itself.
    Current,
    /// The version before, from before self-update.
    Before,
    /// The version before that: a hello with no handshake.
    Legacy,
    Sandbox,
}

fn hello(kind: Kind, id: &str, key: &str) -> Value {
    let (binary, caps, version) = match kind {
        Kind::Current => (Some(TO), vec![pill_proto::fleet::CAP_SELF_UPDATE.to_owned()], TO),
        Kind::Before => (Some(FROM), Vec::new(), FROM),
        Kind::Legacy => (None, Vec::new(), "0.0.9"),
        Kind::Sandbox => (Some(FROM), Vec::new(), FROM),
    };
    let hello = NodeFrame::Hello(Hello {
        microvm: None,
        computer_use: None,
        capacity: None,
        sandbox: (kind == Kind::Sandbox).then(|| "sbx_01JX0000000000000000000000".into()),
        binary_version: binary.map(str::to_owned),
        protocol_version: binary.map(|_| WIRE_VERSION),
        capabilities: caps,
        arch: binary.map(|_| "x86_64".into()),
        update: None,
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
    let mut value = serde_json::to_value(hello).unwrap();
    if kind == Kind::Legacy {
        // As a node from before the handshake writes it.
        for field in ["binary_version", "protocol_version", "capabilities", "arch", "update"] {
            value["Hello"].as_object_mut().map(|o| o.remove(field));
            value.as_object_mut().map(|o| o.remove(field));
        }
    }
    value
}

async fn node(port: u16, kind: Kind, id: String, key: String, welcomes: Arc<AtomicUsize>) {
    loop {
        let Ok((mut socket, _)) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}")).await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        if socket.send(Message::Text(hello(kind, &id, &key).to_string())).await.is_err() {
            continue;
        }
        let mut welcomed = false;
        while let Some(Ok(message)) = socket.next().await {
            if let Message::Text(text) = message {
                if !welcomed && matches!(serde_json::from_str::<pill_proto::wire::HubFrame>(&text), Ok(pill_proto::wire::HubFrame::Welcome(_))) {
                    welcomed = true;
                    welcomes.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn get(address: &str, path: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect_timeout(&address.parse().ok()?, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    stream.write_all(format!("GET {path} HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").as_bytes()).ok()?;
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    let text = String::from_utf8_lossy(&all).into_owned();
    let (head, body) = text.split_once("\r\n\r\n")?;
    Some((head.split_whitespace().nth(1)?.parse().ok()?, body.to_owned()))
}

fn schema(data: &Path) -> u32 {
    let conn = rusqlite::Connection::open_with_flags(data.join("record.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)).unwrap()
}

struct Lane {
    dir: PathBuf,
    data: PathBuf,
    install: PathBuf,
    clients: String,
    nodes_port: u16,
    owner: String,
    watchdog: Child,
}

impl Drop for Lane {
    fn drop(&mut self) {
        // SAFETY: a signal to our own child.
        unsafe {
            libc::kill(self.watchdog.id() as i32, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && self.watchdog.try_wait().ok().flatten().is_none() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.watchdog.kill();
        let _ = self.watchdog.wait();
    }
}

impl Lane {
    fn start(scratch: &Scratch, hub: &Path, watchdog: &Path, mirror: &Path) -> Lane {
        Lane::start_with_node(scratch, hub, watchdog, mirror, Path::new("off"))
    }

    /// [`Lane::start`], its hub running this machine's node as `node`.
    fn start_with_node(scratch: &Scratch, hub: &Path, watchdog: &Path, mirror: &Path, node: &Path) -> Lane {
        let dir = scratch.dir.clone();
        let (data, install) = (dir.join("hub"), dir.join("bin"));
        std::fs::create_dir_all(&install).unwrap();
        // The hub takes releases signed by the test keys, whichever root
        // the build pins, and only with their provenance.
        let mut trust = pill_release::keys::test::seeded_trust();
        require_provenance(&mut trust);
        trust.save(&data.join(pill_release::trust::TRUST_FILE)).unwrap();
        wrapper(&install.join("pill-hub"), hub, FROM, None);
        let made = clean(Command::new(install.join("pill-hub")))
            .args(["init", "--workspace", "A workspace", "--owner", "Its owner", "--timezone=UTC", "--data"])
            .arg(&data)
            .output()
            .unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let owner = serde_json::from_slice::<Value>(&made.stdout).unwrap()["owner"].as_str().unwrap().to_owned();
        let (clients, nodes_port) = (format!("127.0.0.1:{}", free_port()), free_port());
        let log = std::fs::File::create(dir.join("watchdog.log")).unwrap();
        let watchdog = clean(Command::new(watchdog))
            .arg("--data")
            .arg(&data)
            .args(["--clients", &clients])
            .env("PILL_WATCHDOG_INSTALL", &install)
            .env("PILL_WATCHDOG_PROBATION_MS", "4000")
            .env("PILL_HUB_NODES", format!("127.0.0.1:{nodes_port}"))
            .env("PILL_HUB_GATEWAY", "off")
            .env("PILL_HUB_HARNESSES", "off")
            .env("PILL_HUB_LOCAL_NODE", node)
            .env("PILL_RELEASE_URL", format!("file://{}", mirror.display()))
            .env("PILL_RELEASE_GITHUB", "off")
            .env(slsa::MODE_VAR, "enforce")
            .env("PILL_HUB_RELEASE_CHECK_MS", "300")
            .env("PILL_HUB_INTEGRATION_RECONCILE", "off")
            .env("PILL_HUB_FLEET_TICK_MS", "50")
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let lane = Lane { dir, data, install, clients, nodes_port, owner, watchdog };
        lane.healthy(FROM, Duration::from_secs(60));
        lane
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("watchdog.log")).unwrap_or_default()
    }

    fn healthy(&self, version: &str, within: Duration) -> Value {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if let Some((200, body)) = get(&self.clients, "/healthz") {
                let said: Value = serde_json::from_str(&body).unwrap_or_default();
                if said["version"].as_str().is_some_and(|v| v.starts_with(version)) {
                    return said;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the hub at {version} not healthy in {within:?}\n{}", self.log());
    }

    fn client(&self) -> Client {
        let key = std::fs::read_to_string(self.data.join("local.key")).unwrap();
        Client::connect(&self.data.join("hub.sock"), json!({ "kind": "member", "member": self.owner, "key": key.trim() }))
    }

    fn pair(&self, name: &str) -> (String, String) {
        let out = clean(Command::new(self.install.join("pill-hub"))).args(["pair", name, "--data"]).arg(&self.data).output().unwrap();
        let answer: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
        (answer["node"].as_str().unwrap().to_owned(), answer["key"].as_str().unwrap().to_owned())
    }

    fn last(&self, after: i64) -> Value {
        wait("the watchdog's last word", Duration::from_secs(120), || {
            let value: Value = serde_json::from_slice(&std::fs::read(self.data.join("upgrade/last.json")).ok()?).ok()?;
            (value["at"].as_i64().unwrap_or(0) > after).then_some(value)
        })
    }
}

fn clean(mut command: Command) -> Command {
    for (name, _) in std::env::vars() {
        if name.starts_with("PILL_") {
            command.env_remove(name);
        }
    }
    // A lowered stack is for this test's threads, not the hub's or the
    // watchdog's.
    command.env_remove("RUST_MIN_STACK");
    command
}

/// Watches the clients' address through a swap: never dark, and the
/// holding page seen. Ends once `version` is healthy.
fn through_the_swap(lane: &Lane, version: &str, within: Duration) -> (bool, bool) {
    let deadline = Instant::now() + within;
    let (mut held, mut dark) = (false, false);
    while Instant::now() < deadline {
        // Dark is an address nobody takes a connection on; an answer cut
        // short by a hub stopping is not.
        dark |= TcpStream::connect_timeout(&lane.clients.parse().unwrap(), Duration::from_secs(2)).is_err();
        if let Some((503, body)) = get(&lane.clients, "/") {
            held |= body.contains("Hub is restarting…");
        }
        if let Some((200, body)) = get(&lane.clients, "/healthz") {
            if serde_json::from_str::<Value>(&body).unwrap_or_default()["version"].as_str().is_some_and(|v| v.starts_with(version)) {
                return (held, dark);
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("{version} not up in {within:?}\n{}", lane.log());
}

#[test]
fn the_hub_updates_itself_with_a_real_migration_while_nodes_of_every_age_stay_on() {
    let (hub, watchdog, next) = binaries();
    let scratch = Scratch::new("upgrade-real");
    let mirror = scratch.dir.join("mirror");
    // Sigstore changed its keys since the hub was built.
    publish(&mirror, TO, 5, &next, None, ROTATED);
    let lane = Lane::start(&scratch, &hub, &watchdog, &mirror);
    assert_eq!(schema(&lane.data), 23);

    // Four nodes, of every age, on the node line.
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let mut welcomes = Vec::new();
    for (i, kind) in [Kind::Current, Kind::Before, Kind::Legacy, Kind::Sandbox].into_iter().enumerate() {
        let (id, key) = lane.pair(&format!("node-{i}"));
        let count = Arc::new(AtomicUsize::new(0));
        welcomes.push((kind, count.clone()));
        runtime.spawn(node(lane.nodes_port, kind, id, key, count));
    }
    wait("every node welcomed", Duration::from_secs(30), || welcomes.iter().all(|(_, c)| c.load(Ordering::SeqCst) >= 1).then_some(()));

    let mut client = lane.client();
    wait("the release found", Duration::from_secs(30), || {
        (client.get("read", json!({ "name": "fleet.status", "args": {} }))["available"]["version"] == TO).then_some(())
    });
    let asked = common::now_ms();
    client.cmd("fleet.update_start", json!({})).expect("the rollout starts");
    drop(client);

    let (held, dark) = through_the_swap(&lane, TO, Duration::from_secs(180));
    assert!(held, "the holding page was served while the hub swapped");
    assert!(!dark, "the clients' address went dark\n{}", lane.log());
    let last = lane.last(asked);
    assert_eq!(last["result"], "done", "{last}\n{}", lane.log());
    assert_eq!(schema(&lane.data), 24, "the new hub migrated the record");
    assert!(lane.data.join(format!("backups/pre-{TO}/record.db")).exists());
    assert!(lane.data.join(format!("backups/pre-{TO}/keys.db")).exists());
    assert!(lane.install.join("pill-hub.prev").exists());
    let healthy: Value = serde_json::from_slice(&std::fs::read(lane.data.join("upgrade/healthy.json")).unwrap()).unwrap();
    assert!(healthy["version"].as_str().unwrap().starts_with(TO), "{healthy}");
    // Held to its provenance, by the Sigstore root it brought.
    let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(lane.data.join(pill_release::trust::TRUST_FILE)).unwrap()).unwrap();
    assert_eq!(trust.sigstore_root().sigstore_version, 2);
    assert!(lane.data.join(format!("releases/v{TO}/{}", slsa::BUNDLE)).exists());

    // Every node is back, on the new hub.
    wait("every node back on the new hub", Duration::from_secs(30), || welcomes.iter().all(|(_, c)| c.load(Ordering::SeqCst) >= 2).then_some(()));
    let mut client = lane.client();
    let done = wait("the rollout done", Duration::from_secs(30), || {
        let s = client.get("read", json!({ "name": "fleet.status", "args": {} }));
        (s["rollout"]["state"] == "done").then_some(s)
    });
    assert!(done["running"].as_str().unwrap().starts_with(TO), "{done}");
    assert_eq!(done["hub"]["state"], "done", "{done}");
    let nodes = done["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 4, "{done}");
    assert!(nodes.iter().all(|n| n["connected"] == true), "{done}");
    let state = |name: &str| nodes.iter().find(|n| n["name"] == name).unwrap()["state"].clone();
    assert_eq!(state("node-0"), "current");
    assert_eq!(state("node-1"), "skipped");
    assert_eq!(state("node-2"), "skipped");
    assert_eq!(state("node-3"), "skipped");
}

#[test]
fn a_release_that_dies_after_it_migrated_is_put_back_with_the_old_record() {
    let (hub, watchdog, next) = binaries();
    let scratch = Scratch::new("upgrade-rollback");
    let mirror = scratch.dir.join("mirror");
    // It comes up and migrates the record to 24, then dies in its probation.
    publish(&mirror, TO, 5, &next, Some(3), SIGSTORE);
    let lane = Lane::start(&scratch, &hub, &watchdog, &mirror);
    let mut client = lane.client();
    wait("the release found", Duration::from_secs(30), || {
        (client.get("read", json!({ "name": "fleet.status", "args": {} }))["available"]["version"] == TO).then_some(())
    });
    let asked = common::now_ms();
    client.cmd("fleet.update_start", json!({})).expect("the rollout starts");
    drop(client);
    let last = lane.last(asked);
    assert_eq!(last["result"], "rolled_back", "{last}\n{}", lane.log());
    assert_eq!(last["problems"], json!([]), "{last}");
    lane.healthy(FROM, Duration::from_secs(60));
    assert_eq!(schema(&lane.data), 23, "the record is the one from before the migration");
    assert!(!lane.install.join("pill-hub.prev").exists());
    // What the failed release wrote is kept, not overwritten.
    let kept = PathBuf::from(last["kept"].as_str().unwrap_or_else(|| panic!("{last}")));
    assert_eq!(schema(&kept), 24, "the migrated record is kept in {}", kept.display());
    assert!(last["from"].as_str().is_some_and(|v| v.trim_start_matches('v').starts_with(FROM)) && last["to"] == TO, "{last}");

    // The old hub says so, and holds the rollout.
    let mut client = lane.client();
    let halted = wait("the rollout halted", Duration::from_secs(30), || {
        let s = client.get("read", json!({ "name": "fleet.status", "args": {} }));
        (s["rollout"]["state"] == "halted").then_some(s)
    });
    assert_eq!(halted["hub"]["state"], "rolled_back", "{halted}");
    assert!(halted["rollout"]["halted"].as_str().unwrap().contains("rolled back"), "{halted}");
}

/// A `PillNode.app` in `dir` whose node writes `says` down beside `dir`'s
/// lane each time it starts, then runs until its hub is gone; asked its
/// version, it does `version` (shell), and is not taken as started. A link in
/// it, as the real one has.
#[cfg(target_os = "linux")]
fn node_app(dir: &Path, started: &Path, says: &str, version: &str) -> PathBuf {
    let app = dir.join("PillNode.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
    let node = app.join("Contents/MacOS/pill-node");
    std::fs::write(&node, format!("#!/bin/sh\n# {says}\nif [ \"$1\" = --version ]; then {version}; exit; fi\necho {says} >>'{}'\nexec cat >/dev/null\n", started.display())).unwrap();
    std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("../MacOS/pill-node", app.join("Contents/Resources/node")).unwrap();
    app
}

/// Which the app at `app` is, read through its link.
#[cfg(target_os = "linux")]
fn node_of(app: &Path) -> Option<String> {
    let text = std::fs::read_to_string(app.join("Contents/Resources/node")).ok()?;
    Some(text.lines().nth(1)?.trim_start_matches("# ").to_owned())
}

/// An update of a hub that runs its node from `PillNode.app`, once it is over.
#[cfg(target_os = "linux")]
struct WithNodeApp {
    /// The watchdog's last word.
    last: Value,
    /// Which nodes were started since it was asked.
    nodes: Vec<String>,
    /// Stopped before its folder goes.
    lane: Lane,
    share: PathBuf,
    _scratch: Scratch,
}

/// A hub that runs its node from `PillNode.app`, and has found a release.
#[cfg(target_os = "linux")]
struct FoundWithNodeApp {
    /// Stopped before its folder goes.
    lane: Lane,
    share: PathBuf,
    started: PathBuf,
    scratch: Scratch,
}

#[cfg(target_os = "linux")]
impl FoundWithNodeApp {
    /// The release's app has a node that does `version` when asked for it
    /// ([`node_app`]), or there is none in it; its hub dies after
    /// `dies_after_s` or not at all, and its manifest is as `says` leaves it.
    fn new(
        name: &str,
        dies_after_s: Option<u32>,
        version: Option<&str>,
        says: impl FnOnce(&mut Manifest),
    ) -> Self {
        let (hub, watchdog, next) = binaries();
        let scratch = Scratch::new(name);
        let (mirror, share, started) = (
            scratch.dir.join("mirror"),
            scratch.dir.join("share/pill"),
            scratch.dir.join("started"),
        );
        let app = node_app(&share, &started, "old", &format!("echo pill-node {FROM}"));
        let more = |folder: &Path| {
            if let Some(version) = version {
                node_app(folder, &started, "new", version);
            }
        };
        publish_with(
            &mirror,
            TO,
            5,
            &next,
            dies_after_s,
            SIGSTORE,
            Some(&more),
            says,
        );
        let lane = Lane::start_with_node(
            &scratch,
            &hub,
            &watchdog,
            &mirror,
            &app.join("Contents/MacOS/pill-node"),
        );
        let found = FoundWithNodeApp {
            lane,
            share,
            started,
            scratch,
        };
        wait("the old node", Duration::from_secs(30), || {
            found.nodes().contains(&"old".to_owned()).then_some(())
        });
        let mut client = found.lane.client();
        wait("the release found", Duration::from_secs(30), || {
            (client.get("read", json!({ "name": "fleet.status", "args": {} }))["available"]
                ["version"]
                == TO)
                .then_some(())
        });
        found
    }

    /// The nodes started so far, in turn.
    fn nodes(&self) -> Vec<String> {
        std::fs::read_to_string(&self.started)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// A release whose app's node does `version`, taken. Over once the node
/// started last is `then`.
#[cfg(target_os = "linux")]
fn update_with_node_app(
    name: &str,
    dies_after_s: Option<u32>,
    version: &str,
    says: impl FnOnce(&mut Manifest),
    then: &str,
) -> WithNodeApp {
    let found = FoundWithNodeApp::new(name, dies_after_s, Some(version), says);
    let (asked, before) = (common::now_ms(), found.nodes().len());
    found
        .lane
        .client()
        .cmd("fleet.update_start", json!({}))
        .expect("the rollout starts");
    let last = found.lane.last(asked);
    found.lane.healthy(
        if dies_after_s.is_some() { FROM } else { TO },
        Duration::from_secs(60),
    );
    // The hub that stays runs the node that is in place.
    let nodes = wait("the node after it", Duration::from_secs(60), || Some(found.nodes().split_off(before)).filter(|nodes| nodes.last().is_some_and(|node| node == then)));
    let FoundWithNodeApp { lane, share, scratch, .. } = found;
    WithNodeApp { last, nodes, lane, share, _scratch: scratch }
}

/// The names in `dir`, in order.
#[cfg(target_os = "linux")]
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[cfg(target_os = "linux")]
#[test]
fn the_nodes_app_is_updated_with_the_hub() {
    let WithNodeApp {
        last,
        nodes,
        lane,
        share,
        _scratch,
    } = &update_with_node_app(
        "upgrade-node-app",
        None,
        "echo pill-node 0.2.0",
        |_| {},
        "new",
    );
    assert_eq!(last["result"], "done", "{last}\n{}", lane.log());
    assert_eq!(*nodes, ["new"], "the new hub runs the new node alone\n{}", lane.log());
    assert_eq!(node_of(&share.join("PillNode.app")).as_deref(), Some("new"));
    assert_eq!(node_of(&share.join("PillNode.app.prev")).as_deref(), Some("old"));
}

#[cfg(target_os = "linux")]
#[test]
fn the_nodes_app_is_put_back_with_the_hub() {
    let WithNodeApp { last, lane, share, .. } = &update_with_node_app("upgrade-node-app-back", Some(3), "echo pill-node 0.2.0", |_| {}, "old");
    assert_eq!((&last["result"], &last["problems"]), (&json!("rolled_back"), &json!([])), "{last}\n{}", lane.log());
    assert_eq!(node_of(&share.join("PillNode.app")).as_deref(), Some("old"));
    assert!(!share.join("PillNode.app.prev").exists());
    assert_eq!(node_of(&share.join("PillNode.app.failed")).as_deref(), Some("new"), "kept whole: its node may not have ended yet");
}

/// A release that is the hub's alone leaves this machine's node running, so
/// the app that node runs in is neither moved nor replaced, and the release's
/// is not looked at: here its node would not run.
#[cfg(target_os = "linux")]
#[test]
fn the_nodes_app_is_left_alone_by_a_release_that_is_the_hubs_alone() {
    let WithNodeApp {
        last, lane, share, ..
    } = &update_with_node_app(
        "upgrade-node-app-kept",
        None,
        "exit 3",
        |manifest| manifest.interrupts_threads = Some(false),
        "old",
    );
    assert_eq!(last["result"], "done", "{last}\n{}", lane.log());
    assert!(lane.log().contains("the hub alone: this machine's node runs on"), "the premise\n{}", lane.log());
    assert_eq!(node_of(&share.join("PillNode.app")).as_deref(), Some("old"));
    assert_eq!(names_in(share), ["PillNode.app"], "nothing beside it");
}

/// A release that stops this machine's node, and holds no app to start it from
/// again, fails before the swap: the hub and its node run on, untouched.
#[cfg(target_os = "linux")]
#[test]
fn a_release_whose_app_has_no_node_that_runs_is_never_swapped_in() {
    for (name, version, why) in [
        ("exits", Some("echo it broke >&2; exit 3"), "it broke"),
        ("other", Some("echo pill-node 0.1.9"), "not 0.2.0"),
        ("none", None, "the release holds no PillNode.app"),
    ] {
        let found =
            FoundWithNodeApp::new(&format!("upgrade-node-app-{name}"), None, version, |_| {});
        let (lane, before) = (&found.lane, found.nodes());
        let hub = std::fs::read(lane.install.join("pill-hub")).unwrap();
        let mut client = lane.client();
        client
            .cmd("fleet.update_start", json!({}))
            .expect("the rollout starts");
        let status = wait("the hub's part failed", Duration::from_secs(120), || {
            let status = client.get("read", json!({ "name": "fleet.status", "args": {} }));
            assert_ne!(
                status["hub"]["state"],
                "done",
                "{name}: {status}\n{}",
                lane.log()
            );
            (status["hub"]["state"] == "failed").then_some(status)
        });
        assert!(lane.log().contains(why), "{name}: {status}\n{}", lane.log());
        // Nothing was asked of the watchdog, and nothing moved.
        for file in ["upgrade/request.json", "upgrade/last.json"] {
            assert!(
                !lane.data.join(file).exists(),
                "{name}: {file}\n{}",
                lane.log()
            );
        }
        assert_eq!(
            std::fs::read(lane.install.join("pill-hub")).unwrap(),
            hub,
            "{name}"
        );
        assert!(!lane.install.join("pill-hub.prev").exists(), "{name}");
        assert_eq!(names_in(&found.share), ["PillNode.app"], "{name}");
        assert_eq!(
            node_of(&found.share.join("PillNode.app")).as_deref(),
            Some("old"),
            "{name}"
        );
        lane.healthy(FROM, Duration::from_secs(10));
        assert_eq!(
            found.nodes(),
            before,
            "{name}: the node was not started again"
        );
    }
}
