//! The node's update of itself: a release signed with the test keys,
//! fetched from a stand-in relay, checked, staged, swapped and, when the new
//! binary does not come up, rolled back. Each node's data folder trusts the
//! test keys from the start (`pill_release::keys::test::seed_trust`),
//! whichever root the build pins.
//!
//! Most of these drive `pill_node::update` in process, against an install
//! folder of their own: the restart is the test's (a child process and the
//! guard), never an `exec` of the test itself. The last two run the node as
//! a process against the stand-in hub, for what the line carries. A node in
//! `PillNode.app` is updated whole: the app staged, swapped, rolled back and
//! its `.prev` removed as one folder (`--- PillNode.app`), its signature
//! checked by a stand-in `codesign`.

// Unix only: the self-update as Unix does it (its guard, launchd, app bundles, file modes).
#![cfg(unix)]

mod common;

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Hub, NodeProcess, Scratch, free_port, write_executable};
use pill_node::update::{self, Boot, Ctx, RestartStrategy};
use pill_proto::fleet::{FailureCode, NodeUpdateState, UpdateOrder, UpdateProgress, UpdateStage};
use pill_proto::wire::HubFrame;
use pill_release::manifest::{tarball_name, this_arch, this_os};
use pill_release::{Artifact, Manifest, ProtocolRange};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The release an update goes to. The node under test runs the crate's own
/// version (`old`), so this stays above any it will have.
const NEW: &str = "99.2.0";

fn old() -> &'static str {
    update::version()
}

// --- a release ----------------------------------------------------------------

fn script(says: &str, otherwise: &str) -> Vec<u8> {
    format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo '{says}'; exit 0; fi\n{otherwise}\n").into_bytes()
}

struct Release {
    name: String,
    tarball: Vec<u8>,
    manifest: String,
}

fn release(version: &str, seq: u64, files: &[(&str, Vec<u8>)]) -> Release {
    release_with(version, seq, files, |_| {})
}

/// A release whose manifest `tweak` changes before it is rendered.
fn release_with(version: &str, seq: u64, files: &[(&str, Vec<u8>)], tweak: impl FnOnce(&mut Manifest)) -> Release {
    let name = tarball_name(version, this_os(), this_arch());
    let top = name.strip_suffix(".tar.gz").unwrap().to_owned();
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    let mut dir = tar::Header::new_gnu();
    dir.set_entry_type(tar::EntryType::Directory);
    dir.set_path(format!("{top}/")).unwrap();
    dir.set_mode(0o755);
    dir.set_size(0);
    dir.set_cksum();
    builder.append(&dir, std::io::empty()).unwrap();
    for (file, bytes) in files {
        let mut header = tar::Header::new_gnu();
        header.set_path(format!("{top}/{file}")).unwrap();
        header.set_mode(0o755);
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        builder.append(&header, bytes.as_slice()).unwrap();
    }
    let tarball = builder.into_inner().unwrap().finish().unwrap();
    release_of(version, seq, tarball, tweak)
}

/// The release `tarball` is, its manifest made for it and changed by `tweak`.
fn release_of(version: &str, seq: u64, tarball: Vec<u8>, tweak: impl FnOnce(&mut Manifest)) -> Release {
    let name = tarball_name(version, this_os(), this_arch());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut manifest = Manifest {
        schema: 1,
        channel: "stable".into(),
        version: version.into(),
        manifest_seq: seq,
        published_at: now,
        expires_at: now + 86_400,
        root_version: pill_release::keys::pinned_root().root_version,
        commit: "0".repeat(40),
        protocol_range: ProtocolRange { min: 1, max: 1 },
        min_node_version: "0.1.0".into(),
        min_native_version: None,
        interrupts_threads: None,
        node_version: String::new(),
        schema_version: 0,
        notes: String::new(),
        installers: Default::default(),
        artifacts: vec![Artifact {
            name: name.clone(),
            os: this_os().into(),
            arch: this_arch().into(),
            kind: "cli".into(),
            sha256: pill_release::trust::hex(&<sha2::Sha256 as sha2::Digest>::digest(&tarball)),
            size: tarball.len() as u64,
            url: String::new(),
            mirrors: Vec::new(),
        }],
    };
    tweak(&mut manifest);
    Release { name, tarball, manifest: manifest.render() }
}

/// Signed by one of the test keys, by name (`primary`, `backup`, `stranger`).
fn signed(manifest: &str, key: &str) -> Vec<String> {
    let key = pill_release::keys::test::by_name(key).expect("a test key");
    vec![pill_release::sshsig::sign_ed25519(&key, manifest.as_bytes(), pill_release::MANIFEST_NAMESPACE)]
}

fn order(id: &str, version: &str, release: &Release, signatures: Vec<String>, url: String) -> UpdateOrder {
    UpdateOrder {
        id: id.into(),
        version: version.into(),
        manifest: release.manifest.clone(),
        signatures,
        artifact: release.name.clone(),
        artifact_url: url,
        allow_downgrade: false,
    }
}

// --- the relay -----------------------------------------------------------------

/// A stand-in for the hub's relay: `GET <path>` with the right
/// `Authorization` gets the bytes, anything else a 4xx.
struct Relay {
    port: u16,
    asked: Arc<Mutex<Vec<Asked>>>,
}

/// One request to the relay: its path, and the `Authorization` it gave.
type Asked = (String, Option<String>);

async fn start_relay(files: HashMap<String, Vec<u8>>, auth: Option<String>) -> Relay {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (files, record) = (Arc::new(files), asked.clone());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (files, auth, record) = (files.clone(), auth.clone(), record.clone());
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && head.len() < 16 * 1024 {
                    if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_owned();
                let given = head.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("authorization").then(|| value.trim().to_owned())
                });
                record.lock().unwrap().push((path.clone(), given.clone()));
                let (status, body) = match files.get(&path) {
                    _ if auth.is_some() && given != auth => ("401 Unauthorized", Vec::new()),
                    Some(bytes) => ("200 OK", bytes.clone()),
                    None => ("404 Not Found", Vec::new()),
                };
                let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Relay { port, asked }
}

/// A relay that answers `path` with the head and the first half of
/// `bytes`, then holds the line open, saying nothing more: a fetch under
/// way for as long as the test wants.
async fn start_stalling_relay(path: String, bytes: Vec<u8>) -> Relay {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let record = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (path, bytes, record) = (path.clone(), bytes.clone(), record.clone());
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && head.len() < 16 * 1024 {
                    if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let asked = head.split_whitespace().nth(1).unwrap_or("").to_owned();
                record.lock().unwrap().push((asked.clone(), None));
                if asked != path {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    return;
                }
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.write_all(&bytes[..bytes.len() / 2]).await;
                let _ = stream.flush().await;
                // Held, never finished: the node's fetch waits on it.
                tokio::time::sleep(Duration::from_secs(600)).await;
            });
        }
    });
    Relay { port, asked }
}

// --- an install folder -----------------------------------------------------------

struct Install {
    _scratch: Scratch,
    dir: PathBuf,
    data: PathBuf,
}

impl Install {
    fn new(name: &str, node: Vec<u8>) -> Install {
        let scratch = Scratch::new(name);
        let dir = scratch.dir.join("bin");
        let data = scratch.dir.join("data");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let install = Install { _scratch: scratch, dir, data };
        install.put("pill-node", &node);
        install
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        let path = self.dir.join(name);
        write_executable(&path, bytes);
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir.join(name)).ok()
    }

    fn exe(&self) -> PathBuf {
        self.dir.join("pill-node")
    }

    fn ctx(&self, relay: &Relay) -> Ctx {
        Ctx {
            data: self.data.clone(),
            exe: self.exe(),
            version: old().into(),
            channel: "stable".into(),
            hub: format!("ws://127.0.0.1:{}/node", relay.port),
            node: "nod_test".into(),
            key: "the-node-key".into(),
            sandbox: false,
            argv: vec![self.exe().into_os_string(), "run".into()],
            secrets: Vec::new(),
            restart: RestartStrategy::ExecInPlace,
            codesign: None,
            slsa: pill_release::slsa::Mode::Enforce,
        }
    }

    /// Whether the trust file is still exactly as seeded (no manifest
    /// taken, no root changed): what a refused update leaves.
    fn trust_untouched(&self) -> bool {
        let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(self.data.join(update::TRUST_FILE)).unwrap()).unwrap();
        trust == pill_release::keys::test::seeded_trust()
    }

    /// Nothing staged is left beside the executable.
    fn no_staging(&self) -> bool {
        !std::fs::read_dir(&self.dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".pill-staging"))
    }
}

type Said = Vec<(NodeUpdateState, Option<update::Failure>)>;

/// One in-process update at a time: the node holds one update under way and
/// one drain flag, process-wide. It serializes within one test process (as
/// under `cargo test`); `cargo nextest` runs each test in its own process,
/// so it never spans tests there. The line's tests share the staging folder
/// beside the test binaries, so each looks only for its own node's staging
/// (`staging_of`), never another's.
async fn serial() -> tokio::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    ONE.get_or_init(|| tokio::sync::Mutex::new(())).lock().await
}

/// `order` run to its end. However it fails, while it stages or once it
/// committed (its trust state not saved, its swap failing), the node drains
/// no more by the time the hub hears so, nor after.
async fn run(ctx: &Ctx, order: &UpdateOrder) -> (Said, Option<update::Restart>) {
    let _one = serial().await;
    let said = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| {
        assert!(state != NodeUpdateState::Failed || !update::draining(), "said to have failed, still draining: {failure:?}");
        said.lock().unwrap().push((state, failure.cloned()));
    };
    let plan = update::run_order(ctx, order, &report, async {}).await;
    // Looked at before the next test's update may drain.
    assert!(!update::draining(), "ended: drains no more");
    (said.into_inner().unwrap(), plan)
}

fn states(said: &Said) -> Vec<NodeUpdateState> {
    said.iter().map(|(state, _)| *state).collect()
}

fn failed_with(said: &Said, code: &str) -> bool {
    said.last().is_some_and(|(state, failure)| *state == NodeUpdateState::Failed && failure.as_ref().is_some_and(|f| f.code == code))
}

/// The code the hub hears for the last state said.
fn last_kind(said: &Said) -> Option<FailureCode> {
    said.last().and_then(|(_, failure)| failure.as_ref().map(update::Failure::kind))
}

fn path(release: &Release) -> String {
    format!("/fleet/artifact/{}", release.name)
}

/// A release, its relay and an install of the current version.
async fn setup(name: &str, release: &Release, served: Option<Vec<u8>>) -> (Install, Relay) {
    let install = Install::new(name, script(&format!("pill-node {}", old()), "exit 0"));
    install.put("pill-shim", b"the old shim");
    let mut files = HashMap::new();
    files.insert(path(release), served.unwrap_or_else(|| release.tarball.clone()));
    let relay = start_relay(files, Some("Pill-Node nod_test the-node-key".into())).await;
    (install, relay)
}

fn good_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![("pill-node", script(&format!("pill-node {NEW} (engine test)"), "exit 0")), ("pill-shim", b"the new shim".to_vec()), ("pill-hub", b"a hub".to_vec())]
}

// --- in process --------------------------------------------------------------------

#[tokio::test]
async fn a_signed_release_is_staged_swapped_and_done_once_the_hub_welcomes_it() {
    let rel = release(NEW, 7, &good_files());
    let (install, relay) = setup("update-done", &rel, None).await;
    let ctx = install.ctx(&relay);
    let old_node = install.read("pill-node").unwrap();
    let (said, plan) = run(&ctx, &order("u1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    let plan = plan.expect("a restart");
    assert_eq!(plan.exe, install.exe());
    assert_eq!(plan.argv, [install.exe().into_os_string(), OsString::from("run")]);
    assert_eq!(plan.guard.as_ref().unwrap().program, install.dir.join("pill-node.prev"));
    assert!(!plan.guard.as_ref().unwrap().supervised, "an exec in place: the guard starts the old binary itself");

    // The key went to the hub's own relay, once.
    assert_eq!(*relay.asked.lock().unwrap(), [(path(&rel), Some("Pill-Node nod_test the-node-key".to_owned()))]);
    // Swapped: each binary beside the executable, the old kept; nothing else.
    assert_eq!(install.read("pill-node").unwrap(), good_files()[0].1);
    assert_eq!(install.read("pill-node.prev").unwrap(), old_node);
    assert_eq!(install.read("pill-shim").unwrap(), b"the new shim");
    assert_eq!(install.read("pill-shim.prev").unwrap(), b"the old shim");
    assert!(install.read("pill-hub").is_none(), "a binary this machine does not have is not added");
    assert!(install.no_staging());
    let pending = update::read_pending(&install.data).unwrap();
    assert_eq!((pending.id.as_str(), pending.from.as_str(), pending.to.as_str(), pending.boots), ("u1", old(), NEW, 0));
    assert_eq!(pending.binaries, ["pill-node", "pill-shim"]);
    let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(install.data.join(update::TRUST_FILE)).unwrap()).unwrap();
    assert_eq!(trust.seen["stable"].seq, 7, "the manifest was taken: an older one is refused from now on");

    // The new binary starts: on trial, then welcomed.
    let Boot::Trial(trial) = update::on_start(&install.data, NEW) else { panic!("a trial") };
    assert_eq!(trial.boots, 1);
    assert!(update::take_outcome(&install.data).is_none());
    // What it clears once is not marked done until it is past its trial.
    let cleared = ["jupyter", "quarto", "duckdb"].map(|tool| install.data.join("integrations").join(format!(".{tool}-profiles-cleared-v1")));
    pill_node::integrations::start(&install.data);
    assert!(cleared.iter().all(|mark| !mark.exists()));
    let report = update::welcomed(&install.data, NEW, None).expect("done");
    assert!(cleared.iter().all(|mark| mark.is_file()));
    assert_eq!((report.id.as_str(), report.state), ("u1", NodeUpdateState::Done));
    assert!(update::read_pending(&install.data).is_none());
    // The next hello says so, and once welcomed it is gone.
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.to.as_str(), outcome.state), ("u1", NEW, NodeUpdateState::Done));
    assert!(update::take_outcome(&install.data).is_some(), "kept until a hello carrying it is welcomed");
    assert!(update::welcomed(&install.data, NEW, Some(&outcome)).is_none());
    assert!(update::take_outcome(&install.data).is_none());
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Normal));
}

// --- its provenance --------------------------------------------------------------

/// An install that holds a stable release to its provenance, and a relay that
/// serves `files` of `/fleet/artifact/v<NEW>/` beside the release.
async fn held_setup(name: &str, rel: &Release, files: &[(&str, Vec<u8>)]) -> (Install, Relay) {
    held_setup_at(name, rel, files.iter().map(|(file, bytes)| (format!("v{NEW}/{file}"), bytes.clone())).collect()).await
}

/// [`held_setup`], the relay serving `files` by their whole name under
/// `/fleet/artifact/`: of any version.
async fn held_setup_at(name: &str, rel: &Release, files: Vec<(String, Vec<u8>)>) -> (Install, Relay) {
    let install = Install::new(name, script(&format!("pill-node {}", old()), "exit 0"));
    install.put("pill-shim", b"the old shim");
    let mut trust = pill_release::keys::test::seeded_trust();
    pill_release::slsa::test::require_provenance(&mut trust);
    trust.save(&install.data.join(update::TRUST_FILE)).unwrap();
    let mut served = HashMap::from([(path(rel), rel.tarball.clone())]);
    served.extend(files.into_iter().map(|(file, bytes)| (format!("/fleet/artifact/{file}"), bytes)));
    let relay = start_relay(served, Some("Pill-Node nod_test the-node-key".into())).await;
    (install, relay)
}

fn bundle_of(rel: &Release, by: pill_release::slsa::test::Sigstore) -> Vec<u8> {
    let manifest = Manifest::parse(rel.manifest.as_bytes()).unwrap();
    pill_release::slsa::test::Provenance::of(&manifest, 1_800_000_000).signed_by(by).bundle()
}

/// Its trust state now: which Sigstore root it holds, and the seq it has taken.
fn trusted(install: &Install) -> (u64, Option<u64>) {
    let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(install.data.join(update::TRUST_FILE)).unwrap()).unwrap();
    (trust.sigstore_root().sigstore_version, trust.seen.get("stable").map(|seen| seen.seq))
}

#[tokio::test]
async fn a_stable_release_is_taken_only_with_the_provenance_the_hub_hands_on() {
    use pill_release::slsa::{BUNDLE, Mode, test::{SIGSTORE, STRANGER}};
    let rel = release(NEW, 7, &good_files());
    let ordered = |id: &str| order(id, NEW, &rel, signed(&rel.manifest, "primary"), path(&rel));
    for (name, files, code, kind) in [
        ("update-unproven", vec![], "no_provenance", FailureCode::FetchFailed),
        ("update-badly-proven", vec![(BUNDLE, bundle_of(&rel, STRANGER))], "bad_provenance", FailureCode::VerifyFailed),
    ] {
        let (install, relay) = held_setup(name, &rel, &files).await;
        let before = install.read("pill-node").unwrap();
        let (said, plan) = run(&install.ctx(&relay), &ordered(name)).await;
        assert!(plan.is_none() && failed_with(&said, code), "{name}: {said:?}");
        assert_eq!(last_kind(&said), Some(kind));
        assert!(!relay.asked.lock().unwrap().iter().any(|(asked, _)| *asked == path(&rel)), "{name}: nothing of it was fetched");
        assert_eq!((install.read("pill-node").unwrap(), install.no_staging(), trusted(&install)), (before, true, (1, None)));

        // Only to be warned of: it goes on, on its signature.
        let (install, relay) = held_setup(&format!("{name}-warned"), &rel, &files).await;
        let ctx = Ctx { slsa: Mode::Warn, ..install.ctx(&relay) };
        assert!(run(&ctx, &ordered(&format!("{name}-warned"))).await.1.is_some(), "{name}");
    }
    let (install, relay) = held_setup("update-proven", &rel, &[(BUNDLE, bundle_of(&rel, SIGSTORE))]).await;
    let (said, plan) = run(&install.ctx(&relay), &ordered("update-proven")).await;
    assert!(plan.is_some(), "{said:?}");
    assert_eq!(trusted(&install), (1, Some(7)));
    assert!(relay.asked.lock().unwrap().iter().all(|(_, auth)| auth.as_deref() == Some("Pill-Node nod_test the-node-key")));
}

/// A hub older than this node hands on no provenance: it is had from where the
/// signed manifest says the file is published, and the node's key never is
/// sent there.
#[tokio::test]
async fn provenance_an_older_hub_has_none_of_is_had_where_the_release_is_published() {
    use pill_release::slsa::{BUNDLE, test::SIGSTORE};
    let bundle = bundle_of(&release(NEW, 7, &good_files()), SIGSTORE);
    let published = start_relay(HashMap::from([(format!("/v{NEW}/{BUNDLE}"), bundle)]), None).await;
    let rel = release_with(NEW, 7, &good_files(), |m| m.artifacts[0].url = format!("http://127.0.0.1:{}/v{NEW}/{}", published.port, m.artifacts[0].name));
    let (install, relay) = held_setup("update-published", &rel, &[]).await;
    let (said, plan) = run(&install.ctx(&relay), &order("published", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some(), "{said:?}");
    let asked = published.asked.lock().unwrap();
    assert!(!asked.is_empty() && asked.iter().all(|(_, auth)| auth.is_none()), "{asked:?}");
}

/// A lagging node ordered to the node build (`NEW`) that a newer hub-only
/// release carries: it asks the hub's relay for that build's provenance, never
/// the hub's own release's, and with that alone refuses, nothing fetched and
/// nothing changed.
#[tokio::test]
async fn a_carried_node_build_is_held_to_its_own_provenance_and_not_the_hubs() {
    use pill_release::slsa::{BUNDLE, test::SIGSTORE};
    const HUB: &str = "99.3.0";
    // As the hub carries it: signed again, to expire with the hub's release.
    let rel = release_with(NEW, 8, &good_files(), |m| m.node_version = NEW.into());
    let hub = release_with(HUB, 9, &[("pill-hub", b"a newer hub".to_vec())], |m| {
        m.commit = "1".repeat(40);
        m.interrupts_threads = Some(false);
        m.node_version = NEW.into();
    });
    assert!(Manifest::parse(hub.manifest.as_bytes()).unwrap().names_older_node_build());
    let (own, hubs) = (format!("v{NEW}/{BUNDLE}"), format!("v{HUB}/{BUNDLE}"));
    let asked = |relay: &Relay| -> Vec<String> { relay.asked.lock().unwrap().iter().map(|(asked, _)| asked.trim_start_matches("/fleet/artifact/").to_owned()).collect() };
    let hub_bundle = bundle_of(&hub, SIGSTORE);
    for (name, files, code, kind) in [
        ("update-carried-unproven", vec![(hubs.clone(), hub_bundle.clone())], "no_provenance", FailureCode::FetchFailed),
        // Served as the build's own, it attests another commit and file.
        ("update-carried-misproven", vec![(hubs.clone(), hub_bundle.clone()), (own.clone(), hub_bundle.clone())], "bad_provenance", FailureCode::VerifyFailed),
    ] {
        let (install, relay) = held_setup_at(name, &rel, files).await;
        let before = install.read("pill-node").unwrap();
        let (said, plan) = run(&install.ctx(&relay), &order(name, NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
        assert!(plan.is_none() && failed_with(&said, code), "{name}: {said:?}");
        assert_eq!(last_kind(&said), Some(kind));
        let asked = asked(&relay);
        assert!(asked.contains(&own) && !asked.contains(&hubs) && !asked.contains(&rel.name), "{name}: {asked:?}");
        assert_eq!((install.read("pill-node").unwrap(), install.no_staging(), trusted(&install)), (before, true, (1, None)));
    }

    let (install, relay) = held_setup_at("update-carried", &rel, vec![(hubs.clone(), hub_bundle), (own.clone(), bundle_of(&rel, SIGSTORE))]).await;
    let (said, plan) = run(&install.ctx(&relay), &order("carried", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some(), "{said:?}");
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping]);
    let asked = asked(&relay);
    assert!(asked.contains(&own) && asked.contains(&rel.name) && !asked.contains(&hubs), "{asked:?}");
    assert_eq!((install.read("pill-node").unwrap(), install.no_staging(), trusted(&install)), (good_files()[0].1.clone(), true, (1, Some(8))));
    let Boot::Trial(_) = update::on_start(&install.data, NEW) else { panic!("a trial") };
    assert_eq!(update::welcomed(&install.data, NEW, None).expect("done").state, NodeUpdateState::Done);
}

/// Sigstore changed its keys since this node was built: the hub hands on the
/// root signed by the release keys, and the node keeps it once it commits.
#[tokio::test]
async fn a_node_older_than_sigstores_keys_takes_the_release_that_brings_the_new() {
    use pill_release::slsa::{BUNDLE, ROOT_UPDATE, test::{ROTATED, signed_root}};
    let rel = release(NEW, 7, &good_files());
    let next = ROTATED.root(3);
    let signature = format!("{ROOT_UPDATE}.sig");
    let files = [(BUNDLE, bundle_of(&rel, ROTATED)), (ROOT_UPDATE, next.clone().into_bytes()), (signature.as_str(), signed_root(&next).into_bytes())];
    let (install, relay) = held_setup("update-rotated", &rel, &files).await;
    let (said, plan) = run(&install.ctx(&relay), &order("rotated", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some(), "{said:?}");
    assert_eq!(trusted(&install), (3, Some(7)));
}

type Progressed = Vec<(NodeUpdateState, UpdateProgress)>;

/// An update run with its progress heard too: the states it said, and each
/// word of progress.
async fn run_saying(ctx: &Ctx, order: &UpdateOrder) -> (Said, Progressed, Option<update::Restart>) {
    let _one = serial().await;
    let said = Mutex::new(Vec::new());
    let progressed = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| said.lock().unwrap().push((state, failure.cloned()));
    let progress = |state: NodeUpdateState, progress: &UpdateProgress| progressed.lock().unwrap().push((state, progress.clone()));
    let plan = update::run_cancellable_saying(ctx, order, &report, &progress, async {}, &update::Cancel::new()).await;
    (said.into_inner().unwrap(), progressed.into_inner().unwrap(), plan)
}

/// Each stage once, in order, with the download's runs of bytes collapsed.
fn stages(progressed: &Progressed) -> Vec<(NodeUpdateState, UpdateStage)> {
    let mut out: Vec<(NodeUpdateState, UpdateStage)> = Vec::new();
    for (state, progress) in progressed {
        let stage = progress.stage.expect("every word names its stage");
        if out.last() != Some(&(*state, stage)) {
            out.push((*state, stage));
        }
    }
    out
}

#[tokio::test]
async fn an_update_says_each_stage_and_how_far_its_download_has_come_beside_its_states() {
    let rel = release(NEW, 21, &good_files());
    let (install, relay) = setup("update-progress", &rel, None).await;
    let ctx = install.ctx(&relay);
    let (said, progressed, plan) = run_saying(&ctx, &order("p1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    // The states are said as ever: the progress goes beside them.
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    assert!(plan.is_some(), "swapped");
    assert_eq!(
        stages(&progressed),
        [
            (NodeUpdateState::Staging, UpdateStage::FetchingManifest),
            (NodeUpdateState::Staging, UpdateStage::Downloading),
            (NodeUpdateState::Staging, UpdateStage::Verifying),
            (NodeUpdateState::Staging, UpdateStage::Unpacking),
            (NodeUpdateState::Staging, UpdateStage::Verifying),
            (NodeUpdateState::Draining, UpdateStage::Draining),
            (NodeUpdateState::Swapping, UpdateStage::Restarting),
        ],
        "{progressed:?}"
    );
    // The download: from nothing to every byte, of the length the relay
    // said, never going back, and never a byte past it.
    let size = rel.tarball.len() as u64;
    let bytes: Vec<(u64, Option<u64>)> = progressed.iter().filter(|(_, p)| p.stage == Some(UpdateStage::Downloading)).map(|(_, p)| (p.bytes_done.unwrap(), p.bytes_total)).collect();
    assert_eq!(bytes.first(), Some(&(0, Some(size))), "{bytes:?}");
    assert_eq!(bytes.last(), Some(&(size, Some(size))), "{bytes:?}");
    assert!(bytes.windows(2).all(|w| w[0].0 < w[1].0), "each word says more than the last, never the same twice: {bytes:?}");
    assert!(bytes.len() <= 22, "throttled: {} words", bytes.len());
    // Only the drain and the restart say more than a stage; none of the rest
    // carries bytes or turns.
    assert!(progressed.iter().filter(|(_, p)| p.stage != Some(UpdateStage::Downloading)).all(|(_, p)| p.bytes_done.is_none() && p.bytes_total.is_none() && p.active_turns.is_none()));
    update::end("p1");
}

#[tokio::test]
async fn a_download_that_does_not_check_stops_at_its_verifying_and_never_unpacks() {
    let rel = release(NEW, 22, &good_files());
    let mut tampered = rel.tarball.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xff;
    let (install, relay) = setup("update-progress-tampered", &rel, Some(tampered)).await;
    let ctx = install.ctx(&relay);
    let (said, progressed, plan) = run_saying(&ctx, &order("p2", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Failed], "{said:?}");
    assert_eq!(said[1].1.as_ref().map(update::Failure::kind), Some(FailureCode::VerifyFailed));
    assert_eq!(
        stages(&progressed),
        [(NodeUpdateState::Staging, UpdateStage::FetchingManifest), (NodeUpdateState::Staging, UpdateStage::Downloading), (NodeUpdateState::Staging, UpdateStage::Verifying)],
        "{progressed:?}"
    );
    assert!(install.no_staging());
    update::end("p2");
}

#[tokio::test]
async fn a_tampered_artifact_is_refused_and_nothing_changes() {
    let rel = release(NEW, 1, &good_files());
    let mut tampered = rel.tarball.clone();
    let at = tampered.len() / 2;
    tampered[at] ^= 0xff;
    let (install, relay) = setup("update-tampered", &rel, Some(tampered)).await;
    let before = install.read("pill-node").unwrap();
    let (said, plan) = run(&install.ctx(&relay), &order("u2", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "hash_mismatch"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::VerifyFailed));
    assert_eq!(install.read("pill-node").unwrap(), before);
    assert!(install.read("pill-node.prev").is_none() && install.no_staging());
    assert!(update::read_pending(&install.data).is_none());
    assert!(install.trust_untouched(), "the manifest was not taken");
}

/// [#44028] Swapped, the node still drains for as long as the update holds
/// it, until the restart has closed the node: no remote command comes in
/// between the drain and the stop (any other job may, and is cut by the
/// restart). Refused, it never drains past its end.
#[tokio::test]
async fn the_node_still_drains_once_swapped_until_its_hold_is_let_go() {
    let _one = serial().await;
    let report = |_: NodeUpdateState, _: Option<&update::Failure>| {};
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-drain-held", &rel, None).await;
    let held = update::run_cancellable_holding(&install.ctx(&relay), &order("d1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel)), &report, &|_, _| {}, async {}, &update::Cancel::new()).await;
    let (_plan, draining) = held.expect("swapped");
    assert!(update::draining(), "swapped: still draining while held");
    assert_eq!(update::draining_detail(1, 0, 0), Some(format!("swapping to {NEW}; restarting momentarily")));
    drop(draining);
    assert!(!update::draining(), "let go: drains no more");
    let mut tampered = rel.tarball.clone();
    let at = tampered.len() / 2;
    tampered[at] ^= 0xff;
    let (install, relay) = setup("update-drain-held-refused", &rel, Some(tampered)).await;
    let held = update::run_cancellable_holding(&install.ctx(&relay), &order("d2", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel)), &report, &|_, _| {}, async {}, &update::Cancel::new()).await;
    assert!(held.is_none());
    assert!(!update::draining(), "refused: never left draining");
    // Called off while it drains: no longer draining once it returns.
    let (install, relay) = setup("update-drain-held-called-off", &rel, None).await;
    let cancel = update::Cancel::new();
    let drain = async {
        assert!(update::draining());
        let said = update::draining_detail(1, 2, 0).expect("how the drain stands");
        assert!(said.starts_with(&format!("draining for {NEW} (waiting on 1 active turn, 2 jobs; up to ~")), "{said}");
        assert!(cancel.cancel(), "called off before it committed");
        std::future::pending::<()>().await
    };
    let held = update::run_cancellable_holding(&install.ctx(&relay), &order("d3", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel)), &report, &|_, _| {}, drain, &cancel).await;
    assert!(held.is_none());
    assert!(!update::draining(), "called off: drains no more");
}

#[tokio::test]
async fn a_release_signed_by_another_key_is_refused_before_a_byte_is_fetched() {
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-stranger", &rel, None).await;
    let (said, plan) = run(&install.ctx(&relay), &order("u3", NEW, &rel, signed(&rel.manifest, "stranger"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "unknown_key"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::VerifyFailed));
    assert!(relay.asked.lock().unwrap().is_empty(), "nothing was fetched");
    assert!(install.read("pill-node.prev").is_none() && install.no_staging());
}

#[tokio::test]
async fn a_downgrade_is_never_installed_even_when_the_order_asks_for_it() {
    let rel = release("0.0.9", 1, &[("pill-node", script("pill-node 0.0.9", "exit 0"))]);
    let (install, relay) = setup("update-downgrade", &rel, None).await;
    let sigs = signed(&rel.manifest, "backup");
    // Asked for in so many words: refused, as not for this node.
    let mut asked = order("u4", "0.0.9", &rel, sigs.clone(), path(&rel));
    asked.allow_downgrade = true;
    let (said, plan) = run(&install.ctx(&relay), &asked).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "downgrade"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::Incompatible));
    // Not asked for: the node runs newer than the order already.
    let (said, plan) = run(&install.ctx(&relay), &order("u5", "0.0.9", &rel, sigs, path(&rel))).await;
    assert!(plan.is_none());
    assert_eq!(states(&said), [NodeUpdateState::Current], "{said:?}");
    // The version it runs: current, nothing to do.
    let same = release(old(), 2, &[("pill-node", script(&format!("pill-node {}", old()), "exit 0"))]);
    let (said, plan) = run(&install.ctx(&relay), &order("u5b", old(), &same, signed(&same.manifest, "primary"), path(&same))).await;
    assert!(plan.is_none());
    assert_eq!(states(&said), [NodeUpdateState::Current], "{said:?}");
    assert!(relay.asked.lock().unwrap().is_empty(), "nothing was fetched");
    assert!(install.read("pill-node.prev").is_none() && install.no_staging());
    assert!(install.trust_untouched(), "no manifest was taken");
}

#[tokio::test]
async fn a_manifest_of_another_channel_than_the_nodes_own_is_refused() {
    // Signed and well formed, but for `beta`: the node follows `stable`,
    // whatever the hub that relays it follows.
    let rel = release_with(NEW, 1, &good_files(), |m| m.channel = "beta".into());
    let (install, relay) = setup("update-channel", &rel, None).await;
    let (said, plan) = run(&install.ctx(&relay), &order("u11", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "wrong_channel"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::Incompatible));
    assert!(relay.asked.lock().unwrap().is_empty(), "nothing was fetched");

    // A node on `redpill` refuses a `stable` one: signed by a stable key, it
    // fails redpill's root outright (each channel has its own keys, the test
    // fixtures too); signed by the Redpill key, its channel still says
    // `stable`.
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-channel-pinned", &rel, None).await;
    let mut ctx = install.ctx(&relay);
    ctx.channel = "redpill".into();
    let (said, _) = run(&ctx, &order("u12", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(failed_with(&said, "unknown_key"), "{said:?}");
    let (said, _) = run(&ctx, &order("u12b", NEW, &rel, signed(&rel.manifest, "redpill-primary"), path(&rel))).await;
    assert!(failed_with(&said, "wrong_channel"), "{said:?}");
    assert!(install.read("pill-node.prev").is_none() && install.trust_untouched());

    // A node set to a channel with no release root (`beta`) takes nothing:
    // refused before any root is tried, never given another channel's.
    ctx.channel = "beta".into();
    let (said, _) = run(&ctx, &order("u13", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(failed_with(&said, "unknown_channel"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::Incompatible));
    assert!(install.read("pill-node.prev").is_none() && install.trust_untouched());
}

#[tokio::test]
async fn a_redpill_node_takes_a_redpill_release_by_its_key_alone_and_a_stable_node_never_does() {
    const RED: &str = "99.2.0-redpill.1";
    let files = vec![("pill-node", script(&format!("pill-node {RED} (engine test)"), "exit 0")), ("pill-shim", b"the new shim".to_vec())];
    let rel = release_with(RED, 3, &files, |m| m.channel = "redpill".into());

    // A stable node: a Redpill release is never its own, by either key.
    let (install, relay) = setup("update-redpill-on-stable", &rel, None).await;
    let ctx = install.ctx(&relay);
    let (said, _) = run(&ctx, &order("r1", RED, &rel, signed(&rel.manifest, "redpill-primary"), path(&rel))).await;
    assert!(failed_with(&said, "unknown_key"), "stable's root names no Redpill key: {said:?}");
    let (said, _) = run(&ctx, &order("r2", RED, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(failed_with(&said, "wrong_channel"), "{said:?}");
    assert!(relay.asked.lock().unwrap().is_empty(), "nothing was fetched");
    assert!(install.read("pill-node.prev").is_none() && install.trust_untouched());

    // A Redpill node: a stable key never signs for it.
    let (install, relay) = setup("update-redpill-on-redpill", &rel, None).await;
    let mut ctx = install.ctx(&relay);
    ctx.channel = "redpill".into();
    let (said, _) = run(&ctx, &order("r3", RED, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(failed_with(&said, "unknown_key"), "{said:?}");
    assert!(install.trust_untouched());
    // Signed by the Redpill key: staged and swapped, and taken under
    // redpill's floor alone.
    let (said, plan) = run(&ctx, &order("r4", RED, &rel, signed(&rel.manifest, "redpill-primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    assert!(plan.is_some());
    assert_eq!(install.read("pill-node").unwrap(), files[0].1);
    let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(install.data.join(update::TRUST_FILE)).unwrap()).unwrap();
    assert_eq!(trust.seen["redpill"].seq, 3);
    assert!(!trust.seen.contains_key("stable"), "stable's floor is untouched");
    assert_eq!(trust.root, pill_release::keys::test::seeded_trust().root, "stable's root is untouched");
}

#[tokio::test]
async fn a_release_that_does_not_take_this_node_is_refused() {
    let too_new = release_with(NEW, 1, &good_files(), |m| m.min_node_version = "99.1.9".into());
    let (install, relay) = setup("update-min-node", &too_new, None).await;
    let (said, plan) = run(&install.ctx(&relay), &order("u13", NEW, &too_new, signed(&too_new.manifest, "primary"), path(&too_new))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "incompatible"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::Incompatible));
    assert!(relay.asked.lock().unwrap().is_empty());

    let other_frames = release_with(NEW, 1, &good_files(), |m| m.protocol_range = ProtocolRange { min: 90, max: 99 });
    let (install, relay) = setup("update-protocol", &other_frames, None).await;
    let (said, plan) = run(&install.ctx(&relay), &order("u14", NEW, &other_frames, signed(&other_frames.manifest, "primary"), path(&other_frames))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "incompatible"), "{said:?}");
    assert!(relay.asked.lock().unwrap().is_empty() && install.read("pill-node.prev").is_none());
}

#[tokio::test]
async fn a_binary_that_fails_its_self_check_is_refused() {
    let rel = release(NEW, 1, &[("pill-node", script("pill-node 0.1.9", "exit 0"))]);
    let (install, relay) = setup("update-selfcheck", &rel, None).await;
    let before = install.read("pill-node").unwrap();
    let (said, plan) = run(&install.ctx(&relay), &order("u6", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "self_check"), "{said:?}");
    assert_eq!(install.read("pill-node").unwrap(), before);
    assert!(install.read("pill-node.prev").is_none() && install.no_staging());
    assert!(install.trust_untouched());
}

#[tokio::test]
async fn a_path_outside_the_release_folder_is_refused() {
    let name = tarball_name(NEW, this_os(), this_arch());
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    let mut header = tar::Header::new_gnu();
    header.set_path("elsewhere/pill-node").unwrap();
    header.set_size(1);
    header.set_mode(0o755);
    header.set_cksum();
    builder.append(&header, &b"x"[..]).unwrap();
    let scratch = Scratch::new("update-unpack");
    let tarball = scratch.dir.join("t.tar.gz");
    std::fs::write(&tarball, builder.into_inner().unwrap().finish().unwrap()).unwrap();
    let err = update::unpack(&tarball, name.strip_suffix(".tar.gz").unwrap(), &scratch.dir.join("out")).unwrap_err();
    assert_eq!(err.code, "unsafe_path");
}

#[tokio::test]
async fn a_sandbox_node_answers_skipped_and_never_swaps() {
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-sandbox", &rel, None).await;
    let mut ctx = install.ctx(&relay);
    ctx.sandbox = true;
    let (said, plan) = run(&ctx, &order("u7", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert_eq!(states(&said), [NodeUpdateState::Skipped]);
    assert!(relay.asked.lock().unwrap().is_empty() && install.read("pill-node.prev").is_none());
    assert!(!update::capabilities_for(true, true).iter().any(|c| c == pill_proto::fleet::CAP_SELF_UPDATE));
}

#[tokio::test]
async fn a_new_binary_that_never_reaches_the_hub_is_rolled_back_after_its_boots() {
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-boots", &rel, None).await;
    let old_node = install.read("pill-node").unwrap();
    let (_, plan) = run(&install.ctx(&relay), &order("u8", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    // Started by its supervisor again and again, never welcomed.
    for boot in 1..=update::MAX_BOOTS {
        let Boot::Trial(trial) = update::on_start(&install.data, NEW) else { panic!("boot {boot} is on trial") };
        assert_eq!(trial.boots, boot);
    }
    let Boot::Exec(back) = update::on_start(&install.data, NEW) else { panic!("rolled back") };
    assert_eq!(back.exe, install.exe());
    assert_eq!(install.read("pill-node").unwrap(), old_node, "the old binary is back");
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    assert!(install.read("pill-node.prev").is_none());
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.state, outcome.code), ("u8", NodeUpdateState::RolledBack, Some(FailureCode::StartFailed)));
    assert!(outcome.error.unwrap().contains("without reaching the hub"));
    assert!(update::read_pending(&install.data).is_none());

    // The deadline does the same for a binary that runs but is not welcomed.
    let rel = release("99.3.0", 2, &[("pill-node", script("pill-node 99.3.0", "exit 0"))]);
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let (_, plan) = run(&install.ctx(&relay), &order("u9", "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    assert!(matches!(update::on_start(&install.data, "99.3.0"), Boot::Trial(_)));
    assert!(update::trial_expired(&install.data, "u9", "99.3.0").is_some());
    assert_eq!(install.read("pill-node").unwrap(), old_node);
    assert_eq!(update::take_outcome(&install.data).unwrap().state, NodeUpdateState::RolledBack);
}

/// Threads' rows are written without their lists (the L4 contract step)
/// only on positive evidence that the binary is past its trial, since a
/// binary rolled back to reads a row alone: from the start of a node never
/// updated or past its trial; on trial, only once a welcome ends that
/// trial. A welcome that lands after the trial's deadline rolled it back
/// (the binary still running, and dialling, while it stops) never allows
/// it, nor does a start the rolled-back binary gets again.
#[tokio::test]
async fn rows_go_without_their_lists_only_once_a_binary_is_past_its_trial() {
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-contract-gate", &rel, None).await;
    assert!(update::contract_at_start(&install.data, old(), false), "a node never updated: from its start");

    // On trial: not from its start; from the welcome that ends the trial.
    let (_, plan) = run(&install.ctx(&relay), &order("uc1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    assert!(!update::contract_at_start(&install.data, NEW, true), "started on trial");
    assert!(!update::contract_at_start(&install.data, NEW, false), "an update to it is pending");
    assert!(!update::contract_after_welcome(None), "a welcome that ended no trial");
    let report = update::welcomed(&install.data, NEW, None);
    assert!(update::contract_after_welcome(report.as_ref()), "the welcome ended its trial");
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Normal));
    assert!(update::contract_at_start(&install.data, NEW, false), "past its trial: from its start");

    // A trial its deadline rolled back: a welcome after it allows nothing.
    let next = release("99.3.0", 2, &[("pill-node", script("pill-node 99.3.0", "exit 0"))]);
    let mut files = HashMap::new();
    files.insert(path(&next), next.tarball.clone());
    let relay = start_relay(files, None).await;
    let (_, plan) = run(&install.ctx(&relay), &order("uc2", "99.3.0", &next, signed(&next.manifest, "primary"), path(&next))).await;
    assert!(plan.is_some());
    assert!(matches!(update::on_start(&install.data, "99.3.0"), Boot::Trial(_)));
    assert!(update::trial_expired(&install.data, "uc2", "99.3.0").is_some(), "rolled back at the deadline");
    assert!(!update::on_trial(&install.data, "99.3.0"), "the rollback removed the pending update");
    let late = update::welcomed(&install.data, "99.3.0", None);
    assert!(late.is_none());
    assert!(!update::contract_after_welcome(late.as_ref()), "a welcome after the rollback");
    // Started again by a supervisor before the old binary is back: never
    // from its start while the outcome says it was rolled back.
    assert!(!update::contract_at_start(&install.data, "99.3.0", false), "the rolled-back binary");
    assert!(update::contract_at_start(&install.data, NEW, false), "the binary it went back to, past its own trial");
}

#[tokio::test]
async fn the_hubs_binaries_beside_the_node_are_never_touched_by_its_update_or_rollback() {
    // The node and the hub share a folder: the node's update swaps its
    // own binaries and the CLI only.
    let files = vec![
        ("pill", script(&format!("pill {NEW}"), "exit 0")),
        ("pill-gateway", b"a new gateway".to_vec()),
        ("pill-hub", b"a new hub".to_vec()),
        ("pill-node", script(&format!("pill-node {NEW}"), "exit 0")),
        ("pill-shim", b"the new shim".to_vec()),
        ("pill-watchdog", b"a new watchdog".to_vec()),
    ];
    let rel = release(NEW, 1, &files);
    let (install, relay) = setup("update-shared-folder", &rel, None).await;
    let hub_files = [("pill-hub", &b"the running hub"[..]), ("pill-hub.prev", b"the hub before it"), ("pill-watchdog", b"the watchdog"), ("pill-gateway", b"the gateway")];
    for (name, bytes) in hub_files {
        install.put(name, bytes);
    }
    install.put("pill", b"the old cli");
    let untouched = |when: &str| {
        for (name, bytes) in hub_files {
            assert_eq!(install.read(name).as_deref(), Some(bytes), "{name} {when}");
        }
        for name in ["pill-watchdog.prev", "pill-gateway.prev"] {
            assert!(install.read(name).is_none(), "{name} {when}");
        }
    };
    let old_node = install.read("pill-node").unwrap();

    let (said, plan) = run(&install.ctx(&relay), &order("u15", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    assert!(plan.is_some());
    untouched("after the update");
    assert_eq!(update::read_pending(&install.data).unwrap().binaries, ["pill", "pill-node", "pill-shim"]);
    assert_eq!(install.read("pill").unwrap(), files[0].1);
    assert_eq!(install.read("pill.prev").unwrap(), b"the old cli");
    assert!(install.no_staging());

    // Not welcomed in time: rolled back, and still the hub's are as they were.
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    assert!(update::trial_expired(&install.data, "u15", NEW).is_some());
    untouched("after the rollback");
    assert_eq!(install.read("pill-node").unwrap(), old_node);
    assert_eq!(install.read("pill").unwrap(), b"the old cli");
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.state, outcome.code), (NodeUpdateState::RolledBack, Some(FailureCode::StartFailed)));
}

#[tokio::test]
async fn a_reinstall_by_hand_after_the_swap_is_never_rolled_back() {
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-reinstalled", &rel, None).await;
    let (_, plan) = run(&install.ctx(&relay), &order("u16", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    let pending = update::read_pending(&install.data).unwrap();
    assert!(!pending.swapping && pending.placed.len() == 2, "{pending:?}");

    // `install.sh` puts the old version back by hand: another file, written
    // beside it and renamed over it.
    let reinstalled = install.read("pill-node.prev").unwrap();
    install.put("pill-node.new", &reinstalled);
    std::fs::rename(install.dir.join("pill-node.new"), install.exe()).unwrap();
    // The node starts on it: the pending update is dropped, nothing moved.
    assert!(matches!(update::on_start(&install.data, old()), Boot::Normal));
    assert!(update::read_pending(&install.data).is_none());
    assert!(update::take_outcome(&install.data).is_none(), "no rollback said");
    assert_eq!(install.read("pill-node").unwrap(), reinstalled);
    assert!(install.read("pill-node.prev").is_some(), "the .prev is left as it was");
    assert_eq!(install.read("pill-shim").unwrap(), b"the new shim", "the swap's shim is not undone either");

    // The same with the new version reinstalled by hand, at its trial's end.
    let rel = release("99.3.0", 2, &[("pill-node", script("pill-node 99.3.0", "exit 0"))]);
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let (_, plan) = run(&install.ctx(&relay), &order("u17", "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    assert!(matches!(update::on_start(&install.data, "99.3.0"), Boot::Trial(_)));
    // Written in place this time, over the swap's own file: its bytes differ.
    let by_hand = script("pill-node 99.3.0 (by hand)", "exit 0");
    install.put("pill-node", &by_hand);
    assert!(update::trial_expired(&install.data, "u17", "99.3.0").is_none(), "no restart on the old binary");
    assert_eq!(install.read("pill-node").unwrap(), by_hand);
    assert!(update::read_pending(&install.data).is_none());
}

#[tokio::test]
async fn a_swap_cut_short_is_put_back_at_the_next_start() {
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-cut-short", &rel, None).await;
    let old_node = install.read("pill-node").unwrap();
    let (_, plan) = run(&install.ctx(&relay), &order("u18", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    // As the disk would be had the node died between the shim's two
    // renames: the node swapped, the shim moved aside, the intent still set.
    let mut pending = update::read_pending(&install.data).unwrap();
    pending.swapping = true;
    std::fs::write(install.data.join(update::PENDING_FILE), serde_json::to_vec(&pending).unwrap()).unwrap();
    std::fs::remove_file(install.dir.join("pill-shim")).unwrap();

    // A supervisor starts what is at the executable's path: the new binary.
    let Boot::Exec(back) = update::on_start(&install.data, NEW) else { panic!("back to the old binary") };
    assert_eq!(back.exe, install.exe());
    assert_eq!(install.read("pill-node").unwrap(), old_node);
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    assert!(install.read("pill-node.prev").is_none() && install.read("pill-shim.prev").is_none());
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.state, outcome.code), ("u18", NodeUpdateState::RolledBack, Some(FailureCode::SwapFailed)));
    assert!(update::read_pending(&install.data).is_none());
}

// --- the node's whole runtime: the VM's helpers, libkrun, Cua Driver ---------------

/// A release as `package.sh` lays one out: the node, its shim and the CLI;
/// the Isolated VM's helpers and notices; libkrun in `lib/`; Cua Driver in
/// `cua/`; and the hub's binaries and other folders beside them.
fn runtime_files(version: &str) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("pill", script(&format!("pill {version}"), "exit 0")),
        ("pill-node", script(&format!("pill-node {version}"), "exit 0")),
        ("pill-shim", format!("shim {version}").into_bytes()),
        ("pill-vm-krun", format!("krun {version}").into_bytes()),
        ("pill-vm-darwin", format!("darwin {version}").into_bytes()),
        ("pill-vm-net", format!("net {version}").into_bytes()),
        ("LICENSES-pill-vm-net.txt", format!("net licences {version}").into_bytes()),
        ("lib/libkrun.so.1", format!("libkrun so {version}").into_bytes()),
        ("lib/libkrun.1.dylib", format!("libkrun dylib {version}").into_bytes()),
        ("lib/LICENSE-libkrun", format!("libkrun licence {version}").into_bytes()),
        ("lib/NOTICE-libkrun", format!("libkrun notice {version}").into_bytes()),
        ("cua/cua-driver", format!("cua-driver {version}").into_bytes()),
        ("cua/LICENSE-cua-driver", format!("cua licence {version}").into_bytes()),
        ("cua/THIRD_PARTY_NOTICES-cua-driver.md", format!("cua notices {version}").into_bytes()),
        // Never the node's to install.
        ("pill-hub", b"a new hub".to_vec()),
        ("pill-gateway", b"a new gateway".to_vec()),
        ("pill-watchdog", b"a new watchdog".to_vec()),
        ("pill-sandbox-boat", b"a new boat sandbox".to_vec()),
        ("pill-sandbox-instabox", b"a new instabox sandbox".to_vec()),
        ("pill-sandbox-daytona", b"a new daytona sandbox".to_vec()),
        ("pill-sandbox-e2b", b"a new e2b sandbox".to_vec()),
        ("pill-sandbox-boxd", b"a new boxd sandbox".to_vec()),
        ("pill-sandbox-sprites", b"a new sprites sandbox".to_vec()),
        ("pill-sandbox-modal", b"a new modal sandbox".to_vec()),
        ("pill-sandbox-blaxel", b"a new blaxel sandbox".to_vec()),
        ("pill-sandbox-morph", b"a new morph sandbox".to_vec()),
        ("pill-telegram", b"a new telegram plugin".to_vec()),
        ("lib/libkrun.so", b"not the runtime's".to_vec()),
        ("cua/extra-tool", b"not the runtime's".to_vec()),
        ("app/index.html", b"<html>".to_vec()),
        ("plugins/telegram/pill-plugin.json", b"{}".to_vec()),
        ("LICENSE", b"licence".to_vec()),
    ]
}

/// The runtime's files [`runtime_files`] puts beside `pill-node` and under
/// it, by their path in the release, and where each goes for `install`.
const RUNTIME: &[&str] = &[
    "pill-node",
    "pill-shim",
    "pill-vm-krun",
    "pill-vm-darwin",
    "pill-vm-net",
    "LICENSES-pill-vm-net.txt",
    "lib/libkrun.so.1",
    "lib/libkrun.1.dylib",
    "lib/LICENSE-libkrun",
    "lib/NOTICE-libkrun",
    "cua/cua-driver",
    "cua/LICENSE-cua-driver",
    "cua/THIRD_PARTY_NOTICES-cua-driver.md",
];

fn target(install: &Install, name: &str) -> PathBuf {
    update::runtime_target(&install.dir, name)
}

fn file(install: &Install, name: &str) -> Option<Vec<u8>> {
    std::fs::read(target(install, name)).ok()
}

fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Every `.pill-new` (a file brought beside its place, not moved in) under
/// the install's prefix.
fn incoming_left(install: &Install) -> Vec<String> {
    let root = install.dir.parent().unwrap();
    let mut left = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.to_string_lossy().ends_with(".pill-new") {
                left.push(path.display().to_string());
            }
        }
    }
    left
}

/// A node of the old version with only `pill-node` and `pill-shim` (as
/// every node before the VM's runtime shipped), and in `share/pill/cua/` a
/// Cua Driver of its own, older.
async fn runtime_setup(name: &str, rel: &Release) -> (Install, Relay) {
    let (install, relay) = setup(name, rel, None).await;
    let cua = install.dir.parent().unwrap().join("share/pill/cua");
    std::fs::create_dir_all(&cua).unwrap();
    std::fs::write(cua.join("cua-driver"), b"the old cua-driver").unwrap();
    (install, relay)
}

#[tokio::test]
async fn an_update_brings_the_vm_helpers_libkrun_and_cua_driver_to_a_node_that_never_had_them() {
    let rel = release(NEW, 1, &runtime_files(NEW));
    let (install, relay) = runtime_setup("update-runtime", &rel).await;
    // A sandbox provider's program the hub has already is the hub's too.
    let hub_files = [("pill-hub", &b"the running hub"[..]), ("pill-gateway", b"the gateway"), ("pill-watchdog", b"the watchdog"), ("pill-sandbox-modal", b"the hub's modal sandbox")];
    for (name, bytes) in hub_files {
        install.put(name, bytes);
    }
    let (said, plan) = run(&install.ctx(&relay), &order("u40", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    assert!(plan.is_some());

    // Every runtime file is in its place, the new release's, with its mode.
    let files: HashMap<&str, Vec<u8>> = runtime_files(NEW).into_iter().collect();
    for name in RUNTIME {
        assert_eq!(file(&install, name).as_ref(), Some(&files[name]), "{name}");
        let want = if name.contains("LICENSE") || name.contains("NOTICE") { 0o644 } else { 0o755 };
        assert_eq!(mode(&target(&install, name)), want, "{name}");
    }
    let root = install.dir.parent().unwrap();
    assert!(root.join("share/pill/cua/cua-driver").is_file(), "Cua Driver in share/pill/cua");
    assert!(!install.dir.join("cua-driver").exists() && !install.dir.join("cua").exists(), "never beside the node");
    assert!(install.dir.join("lib/libkrun.so.1").is_file(), "libkrun in lib/ beside pill-vm-krun");
    // The one there before is kept as .prev; the added ones have none.
    assert_eq!(std::fs::read(root.join("share/pill/cua/cua-driver.prev")).unwrap(), b"the old cua-driver");
    assert!(!exists(&install.dir.join("pill-vm-krun.prev")) && !exists(&install.dir.join("lib/libkrun.so.1.prev")));
    // The CLI only where it is; never the hub's, a plugin, or what the
    // runtime does not name.
    assert!(install.read("pill").is_none(), "the CLI is not added where there was none");
    for (name, bytes) in hub_files {
        assert_eq!(install.read(name).as_deref(), Some(bytes), "{name}");
    }
    for name in ["pill-sandbox-boat", "pill-sandbox-instabox", "pill-sandbox-daytona", "pill-sandbox-e2b", "pill-sandbox-boxd", "pill-sandbox-sprites", "pill-sandbox-blaxel", "pill-sandbox-morph", "pill-telegram", "lib/libkrun.so", "app", "plugins", "LICENSE", "pill-hub.prev", "pill-gateway.prev", "pill-watchdog.prev"] {
        assert!(!exists(&install.dir.join(name)), "{name}");
    }
    assert!(!exists(&root.join("share/pill/cua/extra-tool")));
    assert!(install.no_staging() && incoming_left(&install).is_empty(), "{:?}", incoming_left(&install));

    let pending = update::read_pending(&install.data).unwrap();
    let mut want: Vec<&str> = RUNTIME.to_vec();
    want.sort();
    assert_eq!(pending.binaries, want);
    let mut added: Vec<&str> = RUNTIME.iter().copied().filter(|name| !["pill-node", "pill-shim", "cua/cua-driver"].contains(name)).collect();
    added.sort();
    assert_eq!(pending.added, added);
    assert_eq!(pending.placed.len(), RUNTIME.len());

    // Welcomed: everything stays.
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    assert!(update::welcomed(&install.data, NEW, None).is_some());
    for name in RUNTIME {
        assert_eq!(file(&install, name).as_ref(), Some(&files[name]), "{name} after the welcome");
    }
}

#[tokio::test]
async fn a_rollback_removes_the_runtime_files_the_update_added_and_puts_back_the_ones_it_replaced() {
    let rel = release(NEW, 1, &runtime_files(NEW));
    let (install, relay) = runtime_setup("update-runtime-rollback", &rel).await;
    install.put("pill", b"the old cli");
    install.put("pill-vm-net", b"the old net");
    let old_node = install.read("pill-node").unwrap();
    let (_, plan) = run(&install.ctx(&relay), &order("u41", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    assert_eq!(install.read("pill").unwrap(), runtime_files(NEW)[0].1, "the CLI, there, is replaced");
    let pending = update::read_pending(&install.data).unwrap();
    assert!(!pending.added.iter().any(|name| ["pill", "pill-node", "pill-shim", "pill-vm-net", "cua/cua-driver"].contains(&name.as_str())), "{:?}", pending.added);

    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    assert!(update::trial_expired(&install.data, "u41", NEW).is_some());
    // Replaced: back as they were. Added: gone, with no .prev and nothing
    // brought in left behind.
    assert_eq!(install.read("pill-node").unwrap(), old_node);
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    assert_eq!(install.read("pill").unwrap(), b"the old cli");
    assert_eq!(install.read("pill-vm-net").unwrap(), b"the old net");
    assert_eq!(file(&install, "cua/cua-driver").unwrap(), b"the old cua-driver");
    for name in RUNTIME {
        assert!(!exists(&update::runtime_target(&install.dir, &format!("{name}.prev"))), "{name}.prev");
    }
    for name in ["pill-vm-krun", "pill-vm-darwin", "LICENSES-pill-vm-net.txt", "lib/libkrun.so.1", "lib/libkrun.1.dylib", "lib/LICENSE-libkrun", "lib/NOTICE-libkrun", "cua/LICENSE-cua-driver", "cua/THIRD_PARTY_NOTICES-cua-driver.md"] {
        assert!(!exists(&target(&install, name)), "{name} was added, and is removed");
    }
    assert!(incoming_left(&install).is_empty());
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.state), ("u41", NodeUpdateState::RolledBack));
}

/// [`runtime_files`] of a release whose cua-driver is before 0.87.0: it has
/// its cursor helper beside it, which later ones do not.
fn older_runtime_files(version: &str) -> Vec<(&'static str, Vec<u8>)> {
    let mut files = runtime_files(version);
    files.push(("cua/cua-cursor-theme", format!("cursor {version}").into_bytes()));
    files
}

/// A node whose Cua Driver came with its cursor helper takes a release that
/// has none: the helper is no part of the update, so a rollback finds the old
/// driver's own still beside it.
#[tokio::test]
async fn an_update_without_the_cursor_helper_leaves_the_old_drivers_for_a_rollback() {
    let rel = release(NEW, 1, &runtime_files(NEW));
    for (id, rolls_back) in [("u46", true), ("u47", false)] {
        let (install, relay) = runtime_setup(&format!("update-runtime-cursor-{id}"), &rel).await;
        let theme = target(&install, "cua/cua-cursor-theme");
        std::fs::write(&theme, b"the old cursor helper").unwrap();
        let (said, plan) = run(&install.ctx(&relay), &order(id, NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
        assert!(plan.is_some(), "a release without it is whole: {said:?}");
        let pending = update::read_pending(&install.data).unwrap();
        assert!(!pending.binaries.iter().any(|name| name.contains("cursor")), "{:?}", pending.binaries);
        assert_eq!(file(&install, "cua/cua-driver").unwrap(), format!("cua-driver {NEW}").into_bytes());
        assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
        if rolls_back {
            assert!(update::trial_expired(&install.data, id, NEW).is_some());
            assert_eq!(file(&install, "cua/cua-driver").unwrap(), b"the old cua-driver");
        } else {
            assert!(update::welcomed(&install.data, NEW, None).is_some());
            assert_eq!(file(&install, "cua/cua-driver").unwrap(), format!("cua-driver {NEW}").into_bytes());
        }
        assert_eq!(std::fs::read(&theme).unwrap(), b"the old cursor helper", "the pair is whole again (rolled back: {rolls_back})");
        assert!(!exists(&theme.with_file_name("cua-cursor-theme.prev")) && incoming_left(&install).is_empty());
    }
}

/// An older release installed over a newer one (Beta left for Stable) brings
/// its driver's cursor helper to a node that has none, and a rollback takes
/// it away again.
#[tokio::test]
async fn an_older_release_brings_its_drivers_cursor_helper() {
    let rel = release(NEW, 1, &older_runtime_files(NEW));
    let (install, relay) = runtime_setup("update-runtime-older", &rel).await;
    let theme = target(&install, "cua/cua-cursor-theme");
    let (_, plan) = run(&install.ctx(&relay), &order("u48", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    assert_eq!(std::fs::read(&theme).unwrap(), format!("cursor {NEW}").into_bytes());
    assert_eq!(mode(&theme), 0o755);
    assert!(update::read_pending(&install.data).unwrap().added.contains(&"cua/cua-cursor-theme".to_owned()));
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    assert!(update::trial_expired(&install.data, "u48", NEW).is_some());
    assert!(!exists(&theme), "added, and removed");
    assert_eq!(file(&install, "cua/cua-driver").unwrap(), b"the old cua-driver");
}

#[tokio::test]
async fn a_runtime_file_reinstalled_by_hand_after_the_swap_is_never_removed_by_a_rollback() {
    let rel = release(NEW, 1, &runtime_files(NEW));
    let (install, relay) = runtime_setup("update-runtime-by-hand", &rel).await;
    let (_, plan) = run(&install.ctx(&relay), &order("u42", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    // An added file written again by hand (`install.sh`): another file.
    let lib = target(&install, "lib/libkrun.so.1");
    std::fs::write(lib.with_file_name(".by-hand"), b"libkrun by hand").unwrap();
    std::fs::rename(lib.with_file_name(".by-hand"), &lib).unwrap();
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    assert!(update::trial_expired(&install.data, "u42", NEW).is_none(), "not the update's to undo");
    assert_eq!(std::fs::read(&lib).unwrap(), b"libkrun by hand");
    assert!(exists(&target(&install, "pill-vm-krun")), "nothing else is undone either");
    assert!(update::read_pending(&install.data).is_none());
    assert!(update::take_outcome(&install.data).is_none(), "no rollback said");
}

#[tokio::test]
async fn a_runtime_swap_cut_short_removes_what_it_added_and_what_it_brought_in() {
    let rel = release(NEW, 1, &runtime_files(NEW));
    let (install, relay) = runtime_setup("update-runtime-cut-short", &rel).await;
    let old_node = install.read("pill-node").unwrap();
    let (_, plan) = run(&install.ctx(&relay), &order("u43", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    // As the disk would be had the node died before the last renames: some
    // added files moved in, one still beside its place, one replaced file
    // still the old one with the new beside it.
    let mut pending = update::read_pending(&install.data).unwrap();
    pending.swapping = true;
    std::fs::write(install.data.join(update::PENDING_FILE), serde_json::to_vec(&pending).unwrap()).unwrap();
    let notice = target(&install, "cua/THIRD_PARTY_NOTICES-cua-driver.md");
    std::fs::rename(&notice, notice.with_file_name(".THIRD_PARTY_NOTICES-cua-driver.md.pill-new")).unwrap();
    let shim = target(&install, "pill-shim");
    std::fs::rename(&shim, shim.with_file_name(".pill-shim.pill-new")).unwrap();
    std::fs::rename(shim.with_file_name("pill-shim.prev"), &shim).unwrap();

    let Boot::Exec(back) = update::on_start(&install.data, NEW) else { panic!("back to the old binary") };
    assert_eq!(back.exe, install.exe());
    assert_eq!(install.read("pill-node").unwrap(), old_node);
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    assert_eq!(file(&install, "cua/cua-driver").unwrap(), b"the old cua-driver");
    for name in ["pill-vm-krun", "lib/libkrun.so.1", "cua/THIRD_PARTY_NOTICES-cua-driver.md"] {
        assert!(!exists(&target(&install, name)), "{name}");
    }
    assert!(incoming_left(&install).is_empty(), "{:?}", incoming_left(&install));
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.state, outcome.code), (NodeUpdateState::RolledBack, Some(FailureCode::SwapFailed)));
}

#[tokio::test]
async fn a_runtime_folder_that_cannot_be_written_fails_the_swap_before_anything_moves() {
    use std::os::unix::fs::PermissionsExt;
    let rel = release(NEW, 1, &runtime_files(NEW));
    let (install, relay) = runtime_setup("update-runtime-unwritable", &rel).await;
    let cua = install.dir.parent().unwrap().join("share/pill/cua");
    std::fs::set_permissions(&cua, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Root writes anyway: then there is nothing to see here.
    let probe = cua.join(".probe");
    if std::fs::write(&probe, b"").is_ok() {
        let _ = std::fs::remove_file(&probe);
        std::fs::set_permissions(&cua, std::fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!("skipped: this user writes a read-only folder");
        return;
    }
    let old_node = install.read("pill-node").unwrap();
    let (said, plan) = run(&install.ctx(&relay), &order("u44", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    std::fs::set_permissions(&cua, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(plan.is_none());
    assert!(failed_with(&said, "unwritable"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::SwapFailed));
    assert_eq!(install.read("pill-node").unwrap(), old_node);
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    assert_eq!(file(&install, "cua/cua-driver").unwrap(), b"the old cua-driver");
    assert!(!exists(&install.dir.join("pill-node.prev")) && !exists(&install.dir.join("pill-vm-krun")) && !exists(&install.dir.join("lib/libkrun.so.1")));
    assert!(update::read_pending(&install.data).is_none());
    assert!(install.no_staging() && incoming_left(&install).is_empty(), "{:?}", incoming_left(&install));
}

#[tokio::test]
async fn a_folder_where_a_runtime_file_goes_fails_the_swap_and_nothing_changes() {
    let rel = release(NEW, 1, &runtime_files(NEW));
    let (install, relay) = runtime_setup("update-runtime-folder", &rel).await;
    std::fs::create_dir_all(install.dir.join("lib/libkrun.so.1")).unwrap();
    let old_node = install.read("pill-node").unwrap();
    let (said, plan) = run(&install.ctx(&relay), &order("u45", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "swap"), "{said:?}");
    assert_eq!(install.read("pill-node").unwrap(), old_node);
    assert!(!exists(&install.dir.join("pill-vm-krun")) && update::read_pending(&install.data).is_none());
    assert!(install.no_staging() && incoming_left(&install).is_empty());
}

/// A tarball of `top/` holding `entries`: `(path under top, kind, link
/// target or bytes)`.
fn raw_tarball(top: &str, entries: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    for (at, kind, bytes) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(*kind);
        header.set_path(format!("{top}/{at}")).unwrap();
        header.set_mode(0o755);
        if kind.is_symlink() || kind.is_hard_link() {
            header.set_link_name(std::str::from_utf8(bytes).unwrap()).unwrap();
            header.set_size(0);
            header.set_cksum();
            builder.append(&header, std::io::empty()).unwrap();
        } else {
            header.set_size(bytes.len() as u64);
            header.set_cksum();
            builder.append(&header, *bytes).unwrap();
        }
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// Blind audit: an archive of more entries than a release has is refused,
/// whichever way it is unpacked, however small it is.
#[test]
fn an_archive_of_too_many_entries_is_refused() {
    let scratch = Scratch::new("update-unpack-many");
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Directory);
    header.set_path("top/app/assets/").unwrap();
    header.set_mode(0o755);
    header.set_size(0);
    header.set_cksum();
    for _ in 0..=100_000 {
        builder.append(&header, std::io::empty()).unwrap();
    }
    let tarball = scratch.dir.join("many.tar.gz");
    std::fs::write(&tarball, builder.into_inner().unwrap().finish().unwrap()).unwrap();
    let refused = update::unpack(&tarball, "top", &scratch.dir.join("bin")).unwrap_err();
    assert!(format!("{refused:?}").contains("more than 100000 files"), "{refused:?}");
    #[cfg(unix)]
    {
        let refused = update::unpack_app(&tarball, "top", "PillNode.app", &scratch.dir.join("app")).unwrap_err();
        assert!(format!("{refused:?}").contains("more than 100000 files"), "{refused:?}");
    }
}

#[tokio::test]
async fn unpack_takes_the_runtimes_nested_files_alone_and_refuses_links_among_them() {
    use tar::EntryType::{Directory, Link, Regular, Symlink};
    let scratch = Scratch::new("update-unpack-runtime");
    let unpack = |name: &str, entries: &[(&str, tar::EntryType, &[u8])]| {
        let tarball = scratch.dir.join(format!("{name}.tar.gz"));
        std::fs::write(&tarball, raw_tarball("top", entries)).unwrap();
        let out = scratch.dir.join(name);
        (update::unpack(&tarball, "top", &out), out)
    };

    let (names, out) = unpack(
        "good",
        &[
            ("", Directory, b""),
            ("pill-node", Regular, b"node"),
            ("lib", Directory, b""),
            ("lib/libkrun.so.1", Regular, b"krun"),
            ("lib/LICENSE-libkrun", Regular, b"licence"),
            ("lib/libkrun.so", Symlink, b"libkrun.so.1"),
            ("cua/cua-driver", Regular, b"driver"),
            ("cua/.hidden", Regular, b"x"),
            ("PillNode.app/Contents/MacOS/pill-node", Regular, b"app"),
            ("PillNode.app/Contents/Frameworks/libkrun.dylib", Symlink, b"libkrun.1.dylib"),
            ("app/index.html", Regular, b"<html>"),
            ("lib/deeper/libkrun.so.1", Regular, b"deeper"),
        ],
    );
    assert_eq!(names.unwrap(), ["cua/cua-driver", "lib/LICENSE-libkrun", "lib/libkrun.so.1", "pill-node"]);
    assert_eq!(std::fs::read(out.join("lib/libkrun.so.1")).unwrap(), b"krun");
    assert_eq!(mode(&out.join("lib/libkrun.so.1")), 0o755);
    assert_eq!(mode(&out.join("lib/LICENSE-libkrun")), 0o644);
    assert!(!exists(&out.join("lib/libkrun.so")) && !exists(&out.join("app")) && !exists(&out.join("PillNode.app")) && !exists(&out.join("lib/deeper")));

    for (name, entries) in [
        ("symlink", vec![("lib/libkrun.so.1", Symlink, &b"/etc/passwd"[..])]),
        ("hardlink", vec![("pill-node", Regular, &b"node"[..]), ("cua/cua-driver", Link, &b"top/pill-node"[..])]),
        ("twice", vec![("lib/NOTICE-libkrun", Regular, &b"a"[..]), ("./lib/NOTICE-libkrun", Regular, &b"b"[..])]),
        ("top-link", vec![("lib", Symlink, &b"/tmp"[..]), ("lib/libkrun.so.1", Regular, &b"krun"[..])]),
    ] {
        let (got, _) = unpack(name, &entries);
        assert_eq!(got.unwrap_err().code, "unsafe_path", "{name}");
    }
}

#[tokio::test]
async fn a_new_binary_that_crashes_on_boot_is_rolled_back_by_the_guard() {
    // The old binary is the real node: it is what runs as the guard.
    let real = std::fs::read(env!("CARGO_BIN_EXE_pill-node")).unwrap();
    let rel = release(NEW, 1, &[("pill-node", script(&format!("pill-node {NEW}"), "echo crashing >&2; exit 1"))]);
    let install = Install::new("update-crash", real.clone());
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, Some("Pill-Node nod_test the-node-key".into())).await;
    // Started again, the old node runs `uninstall` on a folder of its own:
    // that folder going is how this test sees it ran.
    let marker = install.data.parent().unwrap().join("relaunched");
    std::fs::create_dir_all(&marker).unwrap();
    let mut ctx = install.ctx(&relay);
    ctx.argv = vec![install.exe().into_os_string(), "uninstall".into()];
    ctx.secrets = vec![("PILL_NODE_DATA".into(), marker.clone().into_os_string())];
    let (said, plan) = run(&ctx, &order("u10", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    let plan = plan.unwrap();

    // The restart, as `main` does it but in a child: the new binary, and
    // the guard watching it.
    let mut child = std::process::Command::new(&plan.exe).args(&plan.argv[1..]).envs(plan.env.iter().cloned()).stderr(std::process::Stdio::null()).spawn().unwrap();
    update::spawn_guard(&plan, child.id()).unwrap();
    let crashed = child.wait().unwrap();
    assert_eq!(crashed.code(), Some(1));

    let deadline = Instant::now() + Duration::from_secs(30);
    while marker.exists() || update::read_pending(&install.data).is_some() {
        assert!(Instant::now() < deadline, "the guard did not roll back and start the old binary; its log: {}", std::fs::read_to_string(install.data.join(update::GUARD_LOG)).unwrap_or_default());
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(install.read("pill-node").unwrap() == real, "the old binary is back");
    assert!(install.read("pill-node.prev").is_none());
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.state), ("u10", NodeUpdateState::RolledBack));
    assert!(outcome.error.as_deref().unwrap().contains("exited before the hub welcomed it"), "{outcome:?}");
    let log = std::fs::read_to_string(install.data.join(update::GUARD_LOG)).unwrap();
    assert!(log.contains("starting") && log.contains("again"), "{log}");
}

/// A node its hub manages (`run --exit-with-parent`) whose new binary
/// crashes is rolled back by the guard, but not started again by it: the
/// guard has no lifeline to give it, and the hub's own `keep` starts it.
#[tokio::test]
async fn a_managed_node_rolled_back_by_the_guard_is_left_for_its_hub_to_start() {
    let real = std::fs::read(env!("CARGO_BIN_EXE_pill-node")).unwrap();
    let rel = release(NEW, 1, &[("pill-node", script(&format!("pill-node {NEW}"), "echo crashing >&2; exit 1"))]);
    let install = Install::new("update-crash-managed", real.clone());
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, Some("Pill-Node nod_test the-node-key".into())).await;
    // Were the old node started again, it would run `uninstall` (which takes
    // no notice of the flag) on a folder of its own, and the folder would go.
    let marker = install.data.parent().unwrap().join("relaunched");
    std::fs::create_dir_all(&marker).unwrap();
    let mut ctx = install.ctx(&relay);
    ctx.argv = vec![install.exe().into_os_string(), "uninstall".into(), pill_node::lifeline::FLAG.into()];
    ctx.secrets = vec![("PILL_NODE_DATA".into(), marker.clone().into_os_string())];
    let (said, plan) = run(&ctx, &order("u10m", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    let plan = plan.unwrap();

    let mut child = std::process::Command::new(&plan.exe).args(&plan.argv[1..]).envs(plan.env.iter().cloned()).stderr(std::process::Stdio::null()).spawn().unwrap();
    update::spawn_guard(&plan, child.id()).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(1));

    let guard_log = || std::fs::read_to_string(install.data.join(update::GUARD_LOG)).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while update::read_pending(&install.data).is_some() || !guard_log().contains("for the hub that manages this node") {
        assert!(Instant::now() < deadline, "the guard did not roll back; its log: {}", guard_log());
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(install.read("pill-node").unwrap() == real, "the old binary is back");
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.state), ("u10m", NodeUpdateState::RolledBack));
    // Longer than the guard's wait before it starts a node again.
    std::thread::sleep(Duration::from_secs(3));
    assert!(marker.exists(), "the guard started the managed node again itself; its log: {}", guard_log());
    assert!(!guard_log().contains("starting"), "{}", guard_log());
}

// --- a launchd job (macOS) ------------------------------------------------------------

/// A launchd job's node swaps exactly as one that `exec`s in place: the new
/// binary at the executable's path, the old kept as `.prev`, the pending
/// file said; only its guard is told launchd starts the new one.
#[tokio::test]
async fn a_launchd_nodes_swap_keeps_the_prev_and_its_guard_leaves_the_start_to_launchd() {
    let rel = release(NEW, 1, &good_files());
    let (install, relay) = setup("update-launchd-swap", &rel, None).await;
    let old_node = install.read("pill-node").unwrap();
    let mut ctx = install.ctx(&relay);
    ctx.restart = RestartStrategy::ExitForSupervisor { label: Some("dev.pill.node".into()) };
    let (said, plan) = run(&ctx, &order("ul1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    let plan = plan.expect("a restart");
    // launchd starts what is at the job's path: the new binary.
    assert_eq!(plan.exe, install.exe());
    assert_eq!(install.read("pill-node").unwrap(), good_files()[0].1);
    assert_eq!(install.read("pill-node.prev").unwrap(), old_node);
    let guard = plan.guard.as_ref().unwrap();
    assert_eq!(guard.program, install.dir.join("pill-node.prev"));
    assert!(guard.supervised);
    assert_eq!(guard.label.as_deref(), Some("dev.pill.node"));
    // Nothing to say for the next start: it is no re-execution. The node
    // exits 0: its guard asks launchd should nothing start.
    assert!(update::hand_to_supervisor(&install.data, &plan));
    assert!(!install.data.join(update::REEXEC_FILE).exists());
    assert_eq!(update::supervisor_exit_code(&plan, true), 0);
    // Its guard not started, nothing would ask launchd: a failure's code.
    assert_eq!(update::supervisor_exit_code(&plan, false), update::SUPERVISOR_ROLLBACK_EXIT);

    // launchd's start of the new binary is its trial, as an exec's is; one
    // that keeps failing is rolled back after its boots, the old binary at
    // the path for launchd's next start.
    for boot in 1..=update::MAX_BOOTS {
        let Boot::Trial(trial) = update::on_start(&install.data, NEW) else { panic!("boot {boot} is on trial") };
        assert_eq!(trial.boots, boot);
    }
    let Boot::Exec(back) = update::on_start(&install.data, NEW) else { panic!("rolled back") };
    assert_eq!(back.exe, install.exe());
    // No guard is left: a failure's code, for any KeepAlive to start it.
    assert!(back.guard.is_none());
    assert_eq!(update::supervisor_exit_code(&back, false), update::SUPERVISOR_ROLLBACK_EXIT);
    assert_eq!(install.read("pill-node").unwrap(), old_node, "the old binary is back at the job's path");
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    assert!(install.read("pill-node.prev").is_none());
    assert_eq!(update::take_outcome(&install.data).unwrap().state, NodeUpdateState::RolledBack);
    // launchd starts the old binary: it runs as ever.
    assert!(matches!(update::on_start(&install.data, old()), Boot::Normal));

    // The trial's deadline restarts with no guard too: a failure's code.
    let (_, plan) = run(&ctx, &order("ul1b", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(update::supervisor_exit_code(&plan.unwrap(), true), 0);
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    let late = update::trial_expired(&install.data, "ul1b", NEW).expect("rolled back at the deadline");
    assert_eq!(update::supervisor_exit_code(&late, false), update::SUPERVISOR_ROLLBACK_EXIT);
    assert_eq!(install.read("pill-node").unwrap(), old_node);
}

/// A rolled-back binary launchd started again (the old one not yet back at
/// its path) re-executes once: for an exec by the variable, for launchd's
/// start by the mark it leaves in the data folder.
#[tokio::test]
async fn a_reexecution_after_a_rollback_is_done_once_across_launchds_starts() {
    let install = Install::new("update-launchd-reexec", script(&format!("pill-node {NEW}"), "exit 0"));
    let outcome = pill_proto::fleet::UpdateOutcome { id: "ul2".into(), to: NEW.into(), state: NodeUpdateState::RolledBack, error: Some("not welcomed".into()), code: Some(FailureCode::StartFailed) };
    std::fs::write(install.data.join(update::OUTCOME_FILE), serde_json::to_vec(&outcome).unwrap()).unwrap();
    let Boot::Exec(plan) = update::on_start(&install.data, NEW) else { panic!("a re-execution") };
    assert!(plan.env.iter().any(|(name, value)| name == "PILL_UPDATE_REEXEC" && value == NEW), "{:?}", plan.env);
    // The node exits for launchd, with a failure's code; launchd's next
    // start is that re-execution.
    assert_eq!(update::supervisor_exit_code(&plan, false), update::SUPERVISOR_ROLLBACK_EXIT);
    assert!(update::hand_to_supervisor(&install.data, &plan));
    assert_eq!(std::fs::read_to_string(install.data.join(update::REEXEC_FILE)).unwrap(), NEW);
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Normal), "launchd's start runs, not again");
    assert!(!install.data.join(update::REEXEC_FILE).exists());
    assert!(update::take_outcome(&install.data).is_some(), "the outcome still rides the next hello");
}

/// The process a launchd guard watches is the old node, which exits on
/// purpose: that is no failure. Welcomed, the guard is done; not welcomed by
/// the deadline, the guard rolls back and never starts a node itself.
#[tokio::test]
async fn a_launchd_nodes_guard_takes_the_old_nodes_exit_as_meant_and_rolls_back_only_at_the_deadline() {
    let real = std::fs::read(env!("CARGO_BIN_EXE_pill-node")).unwrap();
    let new_node = script(&format!("pill-node {NEW}"), "exit 0");
    let rel = release(NEW, 1, &[("pill-node", new_node.clone())]);
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let guard_log = |install: &Install| std::fs::read_to_string(install.data.join(update::GUARD_LOG)).unwrap_or_default();

    for (name, welcomed) in [("update-launchd-guard-done", true), ("update-launchd-guard-late", false)] {
        let install = Install::new(name, real.clone());
        // Were the old node started by the guard, it would say its version
        // in the guard's log ([`started_by_guard`]).
        let mut ctx = install.ctx(&relay);
        ctx.argv = vec![install.exe().into_os_string(), "--version".into()];
        // No label: nothing here asks a launchd that is not there.
        ctx.restart = RestartStrategy::ExitForSupervisor { label: None };
        let (_, plan) = run(&ctx, &order(name, NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
        let mut plan = plan.unwrap();
        plan.guard.as_mut().unwrap().deadline = Duration::from_millis(500);

        // The old node: it exits, as `main` does for launchd.
        let mut old_node = std::process::Command::new("sh").args(["-c", "exit 0"]).spawn().unwrap();
        update::spawn_guard(&plan, old_node.id()).unwrap();
        assert!(old_node.wait().unwrap().success());
        // The exec guard rolls back within its 200 ms look once the process
        // is gone; this one leaves the new binary on trial.
        std::thread::sleep(Duration::from_secs(2));
        assert!(update::read_pending(&install.data).is_some(), "the guard took the old node's exit for a failure; its log: {}", guard_log(&install));
        assert_eq!(install.read("pill-node").unwrap(), new_node);

        if welcomed {
            // launchd's start of the new binary reaches the hub.
            assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
            assert!(update::welcomed(&install.data, NEW, None).is_some());
            std::thread::sleep(Duration::from_secs(1));
            assert_eq!(install.read("pill-node").unwrap(), new_node, "kept once welcomed");
            assert_eq!(update::take_outcome(&install.data).unwrap().state, NodeUpdateState::Done);
            assert!(!guard_log(&install).contains("back"), "{}", guard_log(&install));
            continue;
        }
        // Past the deadline and its grace, still pending: rolled back.
        let deadline = Instant::now() + Duration::from_secs(40);
        while update::read_pending(&install.data).is_some() || !guard_log(&install).contains("for launchd to start again") {
            assert!(Instant::now() < deadline, "the guard did not roll back; its log: {}", guard_log(&install));
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(install.read("pill-node").unwrap() == real, "the old binary is back at the job's path");
        assert!(install.read("pill-node.prev").is_none());
        let outcome = update::take_outcome(&install.data).unwrap();
        assert_eq!((outcome.id.as_str(), outcome.state, outcome.code), (name, NodeUpdateState::RolledBack, Some(FailureCode::StartFailed)));
        assert!(outcome.error.as_deref().unwrap().contains("not welcomed"), "{outcome:?}");
        // Longer than the exec guard's wait before it starts a node itself.
        std::thread::sleep(Duration::from_secs(3));
        assert!(!started_by_guard(&guard_log(&install)), "the guard started the old node itself; its log: {}", guard_log(&install));
    }
}

/// Whether a guard's log shows it started a node itself: one started with
/// `--version` says it there (its output goes to the guard's log), and the
/// exec guard says it is starting one. A launchd guard is given no
/// variables (`PILL_NODE_DATA` among them), so a node's own folder is never
/// how this is seen.
fn started_by_guard(log: &str) -> bool {
    log.contains("(engine ") || log.contains("starting") || log.contains("PILL_NODE_DATA is not set")
}

/// A `launchctl` stand-in that writes each call, as `<unix seconds> <its
/// arguments>`, to `calls`, and fails `kickstart -k` with `kill_code`.
fn fake_launchctl(dir: &Path, kill_code: i32) -> (PathBuf, PathBuf) {
    let calls = dir.join("launchctl-calls");
    let path = dir.join("launchctl");
    let script = format!("#!/bin/sh\necho \"$(date +%s) $*\" >> '{}'\n[ \"$1 $2\" = 'kickstart -k' ] && exit {kill_code}\nexit 0\n", calls.display());
    write_executable(&path, script);
    (path, calls)
}

/// A launchd guard's swap, with its old node already exited: the install,
/// the stand-in `launchctl`'s calls, and when the old node exited at the
/// latest as the guard can see it (unix seconds, taken just before the
/// guard starts).
async fn launchd_guard(name: &str, label: &str, kill_code: i32, deadline: Duration) -> (Install, PathBuf, f64) {
    let real = std::fs::read(env!("CARGO_BIN_EXE_pill-node")).unwrap();
    let rel = release(NEW, 1, &[("pill-node", script(&format!("pill-node {NEW}"), "exit 0"))]);
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let install = Install::new(name, real);
    // Were the old node started by the guard, it would say its version in
    // the guard's log ([`started_by_guard`]).
    let mut ctx = install.ctx(&relay);
    ctx.argv = vec![install.exe().into_os_string(), "--version".into()];
    ctx.restart = RestartStrategy::ExitForSupervisor { label: Some(label.into()) };
    let (_, plan) = run(&ctx, &order(name, NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    let mut plan = plan.unwrap();
    let (launchctl, calls) = fake_launchctl(install.data.parent().unwrap(), kill_code);
    let guard = plan.guard.as_mut().unwrap();
    guard.deadline = deadline;
    guard.launchctl = Some(launchctl);
    let mut old_node = std::process::Command::new("sh").args(["-c", "exit 0"]).spawn().unwrap();
    // Taken before the guard starts, so never later than the exit the guard
    // sees: a stall in this thread cannot make a kick look early.
    let exited = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    update::spawn_guard(&plan, old_node.id()).unwrap();
    assert!(old_node.wait().unwrap().success());
    (install, calls, exited)
}

/// The stand-in `launchctl`'s calls, each its arguments.
fn calls(path: &Path) -> Vec<String> {
    timed_calls(path).into_iter().map(|(_, call)| call).collect()
}

/// The stand-in `launchctl`'s calls, each with when it was made (unix
/// seconds, whole).
fn timed_calls(path: &Path) -> Vec<(u64, String)> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().map(|line| {
        let (at, call) = line.split_once(' ').unwrap_or((line, ""));
        (at.parse().unwrap_or_else(|_| panic!("no time on the call {line:?}")), call.to_owned())
    }).collect()
}

/// launchd starting nothing within 15 s of the old node's exit is asked to,
/// once and without `-k`; at the deadline the update is rolled back and
/// launchd asked to start the job again with `-k`. The guard never starts a
/// node itself.
#[tokio::test]
async fn a_launchd_guard_asks_launchd_once_after_15_s_and_with_k_at_the_deadline() {
    let label = "dev.pill.b106-kick";
    let (install, calls_file, exited) = launchd_guard("update-launchd-kick", label, 0, Duration::from_secs(4)).await;
    let log = || std::fs::read_to_string(install.data.join(update::GUARD_LOG)).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(45);
    while update::read_pending(&install.data).is_some() || !calls(&calls_file).iter().any(|c| c.starts_with("kickstart -k")) {
        assert!(Instant::now() < deadline, "no rollback; calls {:?}; log {}", calls(&calls_file), log());
        std::thread::sleep(Duration::from_millis(100));
    }
    let made = calls(&calls_file);
    let is_ours = |call: &str, prefix: &str| call.strip_prefix(prefix).is_some_and(|target| target.starts_with("gui/") && target.ends_with(&format!("/{label}")) || target == format!("system/{label}"));
    // Once without -k (the first domain takes it), then once with -k.
    assert_eq!(made.len(), 2, "{made:?}");
    assert!(is_ours(&made[0], "kickstart "), "{made:?}");
    assert!(is_ours(&made[1], "kickstart -k "), "{made:?}");
    // Each call's own time, against the old node's exit: the first kick
    // waits out the 15 s, the `-k` comes only at the 4 s deadline and its
    // 15 s grace (whole seconds on the calls: up to 1 s short).
    let timed = timed_calls(&calls_file);
    let after = |at: u64| at as f64 - exited;
    assert!(after(timed[0].0) >= 13.9, "the kick came {:.1} s after the old node's exit, before 15 s: {timed:?}", after(timed[0].0));
    assert!(after(timed[1].0) >= 17.0, "the -k came {:.1} s after the old node's exit, before the deadline and its grace: {timed:?}", after(timed[1].0));
    assert!(log().contains(&format!("asked launchd to start {label}")), "{}", log());
    assert!(install.read("pill-node").unwrap() == std::fs::read(env!("CARGO_BIN_EXE_pill-node")).unwrap(), "the old binary is back");
    assert_eq!(update::take_outcome(&install.data).unwrap().state, NodeUpdateState::RolledBack);
    std::thread::sleep(Duration::from_secs(2));
    assert!(!started_by_guard(&log()), "the guard started a node itself; log {}", log());
}

/// launchd refusing `kickstart -k` at the deadline: the node holding the
/// folder (the new binary, hanging) is stopped, for launchd's KeepAlive to
/// start the old binary back at the path.
#[tokio::test]
async fn a_launchd_guard_stops_the_folders_holder_when_launchd_refuses_the_kickstart() {
    if std::process::Command::new("sh").args(["-c", "command -v flock"]).output().map(|o| !o.status.success()).unwrap_or(true) {
        eprintln!("no flock(1) here: skipped");
        return;
    }
    let label = "dev.pill.b106-refused";
    let (install, calls_file, _) = launchd_guard("update-launchd-refused", label, 5, Duration::from_millis(500)).await;
    // The new binary, as launchd would have started it: it holds the folder
    // (`node.lock`, flock, its pid inside) and hangs.
    let lock = install.data.join("node.lock");
    let mut holder = std::process::Command::new("sh")
        .args(["-c", "exec 9<>\"$1\"; flock -n 9 || exit 3; printf %s $$ > \"$1\"; exec sleep 60", "sh"])
        .arg(&lock)
        .spawn()
        .unwrap();
    let log = || std::fs::read_to_string(install.data.join(update::GUARD_LOG)).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(40);
    let ended = loop {
        if let Some(status) = holder.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "the holder was not stopped; calls {:?}; log {}", calls(&calls_file), log());
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_ne!(ended.code(), Some(3), "the holder never held the folder");
    let made = calls(&calls_file);
    assert!(made.iter().any(|c| c.starts_with("kickstart -k ")), "{made:?}");
    assert!(log().contains("stopping the node"), "{}", log());
    assert!(update::read_pending(&install.data).is_none());
    assert_eq!(update::take_outcome(&install.data).unwrap().state, NodeUpdateState::RolledBack);
    assert!(!started_by_guard(&log()), "the guard started a node itself; log {}", log());
}

// --- called off (B105) --------------------------------------------------------------

/// Whether a staging folder is beside the executable now.
fn staging_now(install: &Install) -> bool {
    !install.no_staging()
}

/// Polls `ready` every 20 ms, for at most 30 s.
async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A cancel while the release is still being fetched stops the staging
/// there: the fetch is dropped, the staging folder goes, nothing is swapped
/// or taken into the trust state, nothing restarts, and the node says
/// `current` under the order's id.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_while_staging_stops_the_fetch_takes_the_staging_away_and_says_current() {
    let _one = serial().await;
    let rel = release(NEW, 11, &good_files());
    let install = Install::new("update-cancel-staging", script(&format!("pill-node {}", old()), "exit 0"));
    install.put("pill-shim", b"the old shim");
    let relay = start_stalling_relay(path(&rel), rel.tarball.clone()).await;
    let ctx = install.ctx(&relay);
    let before = install.read("pill-node").unwrap();
    let order = order("c1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel));
    let update::Begun::Started(cancel) = update::begin(&order.id) else { panic!("no update was under way") };
    let said: Mutex<Said> = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| said.lock().unwrap().push((state, failure.cloned()));
    let drained = std::sync::atomic::AtomicBool::new(false);
    let drain = async {
        drained.store(true, std::sync::atomic::Ordering::SeqCst);
        std::future::pending::<()>().await
    };
    let canceller = async {
        until("the fetch to be under way", || !relay.asked.lock().unwrap().is_empty() && staging_now(&install)).await;
        assert_eq!(states(&said.lock().unwrap()), [NodeUpdateState::Staging]);
        assert_eq!(update::cancel(&order.id), update::Cancelled::Stopped, "staging: called off");
    };
    let (plan, ()) = tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(update::run_cancellable(&ctx, &order, &report, drain, &cancel), canceller) })
        .await
        .expect("the cancel stops the stalled fetch");
    update::end(&order.id);
    let said = said.into_inner().unwrap();
    assert!(plan.is_none(), "nothing to restart on");
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Current], "{said:?}");
    assert!(said.iter().all(|(_, failure)| failure.is_none()), "a cancel is no failure: {said:?}");
    assert!(!drained.load(std::sync::atomic::Ordering::SeqCst), "never drained");
    assert!(install.no_staging(), "the staging folder and its partial download are gone");
    assert_eq!(install.read("pill-node").unwrap(), before);
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    assert!(install.read("pill-node.prev").is_none() && install.read("pill-shim.prev").is_none(), "nothing swapped");
    assert!(update::read_pending(&install.data).is_none());
    assert!(install.trust_untouched(), "the manifest was not taken");
    assert!(!update::draining() && !update::restart_asked());
    assert!(update::active_order().is_none(), "another order may be taken");
}

/// A cancel while the node drains stops the drain at once, whatever turns
/// still run: they are left as they are (nothing is cut or restarted), the
/// drain flag is down, the staged files go, nothing is swapped, and the
/// node says `current`.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_while_draining_stops_at_once_leaves_the_turns_running_and_says_current() {
    let _one = serial().await;
    let rel = release(NEW, 12, &good_files());
    let (install, relay) = setup("update-cancel-draining", &rel, None).await;
    let ctx = install.ctx(&relay);
    let before = install.read("pill-node").unwrap();
    let order = order("c2", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel));
    let update::Begun::Started(cancel) = update::begin(&order.id) else { panic!("no update was under way") };
    let said: Mutex<Said> = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| said.lock().unwrap().push((state, failure.cloned()));
    // A turn that runs on, and a drain that waits for that very turn to
    // end, as the node's own waits while any turn runs.
    let (ended, mut turn_over) = tokio::sync::watch::channel(false);
    let turn = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(600)).await;
        let _ = ended.send(true);
    });
    let mut waits_for_turn = turn_over.clone();
    let drain_polled = std::sync::atomic::AtomicBool::new(false);
    let drain = async {
        drain_polled.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = waits_for_turn.wait_for(|over| *over).await;
    };
    let canceller = async {
        until("the drain to begin", || update::draining() && drain_polled.load(std::sync::atomic::Ordering::SeqCst) && states(&said.lock().unwrap()).contains(&NodeUpdateState::Draining)).await;
        assert!(staging_now(&install), "staged, waiting to swap");
        assert_eq!(update::cancel(&order.id), update::Cancelled::Stopped, "draining: called off");
    };
    let (plan, ()) = tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(update::run_cancellable(&ctx, &order, &report, drain, &cancel), canceller) })
        .await
        .expect("the cancel stops the drain at once");
    update::end(&order.id);
    let said = said.into_inner().unwrap();
    assert!(plan.is_none(), "nothing to restart on");
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Current], "{said:?}");
    assert!(said.iter().all(|(_, failure)| failure.is_none()), "{said:?}");
    assert!(!update::draining(), "the drain flag is down");
    assert!(!update::restart_asked(), "no restart: the turns are never cut");
    assert!(!turn.is_finished() && !*turn_over.borrow_and_update(), "the turn the drain waited on goes on, never ended by the cancel");
    turn.abort();
    assert!(install.no_staging(), "the staged files are gone");
    assert_eq!(install.read("pill-node").unwrap(), before);
    assert_eq!(install.read("pill-shim").unwrap(), b"the old shim");
    assert!(install.read("pill-node.prev").is_none() && install.read("pill-shim.prev").is_none(), "nothing swapped");
    assert!(update::read_pending(&install.data).is_none());
    assert!(install.trust_untouched(), "a rollout called off mid-drain never raises the trust state's floor");
    assert!(update::active_order().is_none(), "another order may be taken");
}

/// A cancel naming another order than the one under way stops nothing:
/// the update goes on to its swap.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_of_another_order_stops_nothing() {
    let _one = serial().await;
    let rel = release(NEW, 13, &good_files());
    let (install, relay) = setup("update-cancel-other", &rel, None).await;
    let ctx = install.ctx(&relay);
    let order = order("c3", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel));
    let update::Begun::Started(cancel) = update::begin(&order.id) else { panic!("no update was under way") };
    let said: Mutex<Said> = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| said.lock().unwrap().push((state, failure.cloned()));
    // Mid-drain, a cancel of an order this node does not hold.
    let drain = async {
        assert!(update::draining());
        assert_eq!(update::cancel("c3-of-another-rollout"), update::Cancelled::Another, "another order's id: passed over");
        assert!(update::cancel_reply("c3-of-another-rollout").is_none(), "and said nothing of");
    };
    let plan = update::run_cancellable(&ctx, &order, &report, drain, &cancel).await;
    let said = said.into_inner().unwrap();
    assert!(!cancel.is_cancelled());
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    assert!(plan.is_some(), "swapped: restarts on the new binary");
    assert_eq!(install.read("pill-node").unwrap(), good_files()[0].1);
    assert!(install.read("pill-node.prev").is_some());
    update::end(&order.id);
}

/// A cancel that comes once the update committed to its swap is passed
/// over: the swap stands, and nothing is said of the cancel.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_after_the_swap_began_is_passed_over() {
    let _one = serial().await;
    let rel = release(NEW, 14, &good_files());
    let (install, relay) = setup("update-cancel-late", &rel, None).await;
    let ctx = install.ctx(&relay);
    let order = order("c4", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel));
    let update::Begun::Started(cancel) = update::begin(&order.id) else { panic!("no update was under way") };
    let said: Mutex<Said> = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| {
        // The moment it says it swaps, it has committed: a cancel then is late.
        if state == NodeUpdateState::Swapping {
            assert_eq!(update::cancel("c4"), update::Cancelled::Committed, "committed to the swap: passed over");
            assert!(update::cancel_reply("c4").is_none(), "and said nothing of");
            let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(install.data.join(update::TRUST_FILE)).unwrap()).unwrap();
            assert_eq!(trust.seen["stable"].seq, 14, "committed: the manifest is taken before the swap");
        }
        said.lock().unwrap().push((state, failure.cloned()));
    };
    let plan = update::run_cancellable(&ctx, &order, &report, async {}, &cancel).await;
    assert_eq!(update::cancel("c4"), update::Cancelled::Committed, "swapped: still passed over until the restart");
    let said = said.into_inner().unwrap();
    assert!(cancel.is_committed() && !cancel.is_cancelled());
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    assert!(plan.is_some(), "the swap stands");
    assert_eq!(install.read("pill-node").unwrap(), good_files()[0].1);
    assert!(update::read_pending(&install.data).is_some());
    assert_eq!(update::active_order().as_deref(), Some("c4"), "held until the restart");
    update::end(&order.id);
}

// --- over the line ---------------------------------------------------------------------

/// The states an update said over the line, each once in a row: a word of
/// progress comes as another report of the same state.
fn line_states(said: &[pill_proto::fleet::UpdateReport]) -> Vec<NodeUpdateState> {
    let mut out: Vec<NodeUpdateState> = Vec::new();
    for report in said {
        if out.last() != Some(&report.state) {
            out.push(report.state);
        }
    }
    out
}

/// The stages it said over the line, each once in a row.
fn line_stages(said: &[pill_proto::fleet::UpdateReport]) -> Vec<UpdateStage> {
    let mut out: Vec<UpdateStage> = Vec::new();
    for stage in said.iter().filter_map(|r| r.progress.as_ref().and_then(|p| p.stage)) {
        if out.last() != Some(&stage) {
            out.push(stage);
        }
    }
    out
}

fn exe_dir() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_pill-node")).parent().unwrap().to_owned()
}

/// The staging folders beside the test binaries that the node `pid` left:
/// `.pill-staging-<version>-<pid>`. Another test's node, staging there at the
/// same time, is not this one's.
fn staging_of(pid: u32) -> Vec<String> {
    assert_ne!(pid, 0, "the node is running");
    let mine = format!("-{pid}");
    std::fs::read_dir(exe_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".pill-staging-") && name.ends_with(&mine))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn over_the_line_the_node_offers_self_update_and_refuses_a_tampered_release() {
    let _one = serial().await;
    let scratch = Scratch::new("update-line");
    let hub = Hub::start().await;
    pill_release::keys::test::seed_trust(&scratch.dir.join("node")).unwrap();
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, Duration::from_secs(60)).await;
    let hello = hub.seen(|seen| seen.hellos[0].clone());
    assert_eq!(hello.binary_version.as_deref(), Some(old()));
    assert!(hello.capabilities.iter().any(|c| c == "self_update"), "{:?}", hello.capabilities);
    assert!(hello.capabilities.iter().any(|c| c == "shim"), "pill-shim is beside pill-node: {:?}", hello.capabilities);
    assert!(hello.update.is_none());

    // A full address, not the hub's: fetched without the node's key.
    let rel = release(NEW, 1, &good_files());
    let mut tampered = rel.tarball.clone();
    tampered[10] ^= 0xff;
    let mut files = HashMap::new();
    files.insert(format!("/x/{}", rel.name), tampered);
    let relay = start_relay(files, None).await;
    let url = format!("http://127.0.0.1:{}/x/{}", relay.port, rel.name);
    assert!(hub.send(&HubFrame::Update(order("w1", NEW, &rel, signed(&rel.manifest, "primary"), url))));
    let said = hub
        .wait("the update to fail", Duration::from_secs(60), |seen| {
            let mine: Vec<_> = seen.updates.iter().filter(|r| r.id == "w1").cloned().collect();
            mine.iter().any(|r| r.state == NodeUpdateState::Failed).then_some(mine)
        })
        .await;
    assert_eq!(line_states(&said), [NodeUpdateState::Staging, NodeUpdateState::Failed], "{said:?}");
    // Beside its state, where it was: the release checked, the download,
    // then the check its bytes failed; never unpacked.
    assert_eq!(line_stages(&said), [UpdateStage::FetchingManifest, UpdateStage::Downloading, UpdateStage::Verifying], "{said:?}");
    let failed = said.last().unwrap();
    assert!(failed.error.as_deref().unwrap().starts_with("hash_mismatch:"), "{said:?}");
    assert_eq!((failed.code, failed.progress.as_ref()), (Some(FailureCode::VerifyFailed), None), "an end carries no progress");
    assert_eq!(relay.asked.lock().unwrap()[0].1, None, "no key for an address that is not the hub's");
    let left = staging_of(node.pid());
    assert!(left.is_empty(), "nothing left staged: {left:?}");
    assert!(!exe_dir().join("pill-node.prev").exists(), "nothing swapped");
    assert!(hub.connected(), "the node goes on as it was");
    node.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn over_the_line_a_sandbox_node_answers_skipped() {
    let scratch = Scratch::new("update-sandbox-line");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PILL_SANDBOX_PROVIDER", "test")]);
    hub.hellos(1, Duration::from_secs(60)).await;
    let hello = hub.seen(|seen| seen.hellos[0].clone());
    assert!(!hello.capabilities.iter().any(|c| c == "self_update"), "{:?}", hello.capabilities);
    assert_eq!(hello.sandbox.as_deref(), Some("test"));
    let rel = release(NEW, 1, &good_files());
    assert!(hub.send(&HubFrame::Update(order("w2", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel)))));
    let report = hub.wait("skipped", Duration::from_secs(30), |seen| seen.updates.iter().find(|r| r.id == "w2").cloned()).await;
    assert_eq!(report.state, NodeUpdateState::Skipped);
    node.stop();
}

/// [B105] Over the line: an idle node answers a cancel `current`; the hub
/// calls off an update that is still fetching, a cancel of another order
/// stopping nothing; the node says `current` under its id, leaves nothing
/// staged, stays connected, and takes the next order as its own (never
/// `busy`).
#[tokio::test(flavor = "multi_thread")]
async fn over_the_line_a_cancelled_update_says_current_and_the_node_takes_the_next_order() {
    let _one = serial().await;
    let scratch = Scratch::new("update-cancel-line");
    let hub = Hub::start().await;
    pill_release::keys::test::seed_trust(&scratch.dir.join("node")).unwrap();
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, Duration::from_secs(60)).await;

    let rel = release(NEW, 1, &good_files());
    let stalled = format!("/x/{}", rel.name);
    let relay = start_stalling_relay(stalled.clone(), rel.tarball.clone()).await;
    let url = format!("http://127.0.0.1:{}{stalled}", relay.port);
    // A cancel with no update under way is answered `current` under its id:
    // the node's own word of an abort may have been lost.
    assert!(hub.send(&HubFrame::UpdateCancel(pill_proto::fleet::UpdateCancel { id: "x0".into() })));
    let idle = hub.wait("the idle node's answer", Duration::from_secs(30), |seen| seen.updates.iter().find(|r| r.id == "x0").cloned()).await;
    assert_eq!((idle.state, idle.version.as_str(), idle.code, idle.error.as_deref()), (NodeUpdateState::Current, old(), None, None));
    assert!(hub.send(&HubFrame::Update(order("x1", NEW, &rel, signed(&rel.manifest, "primary"), url))));
    hub.wait("staging", Duration::from_secs(60), |seen| seen.updates.iter().any(|r| r.id == "x1" && r.state == NodeUpdateState::Staging).then_some(())).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while relay.asked.lock().unwrap().is_empty() {
        assert!(Instant::now() < deadline, "the node never fetched");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // The relay notes the ask before it answers: wait for the node to say
    // its download began, so the cancel always finds it fetching.
    hub.wait("the download under way", Duration::from_secs(30), |seen| {
        seen.updates.iter().any(|r| r.id == "x1" && r.progress.as_ref().and_then(|p| p.stage) == Some(UpdateStage::Downloading)).then_some(())
    })
    .await;
    // Another order's cancel stops nothing; its own stops it.
    assert!(hub.send(&HubFrame::UpdateCancel(pill_proto::fleet::UpdateCancel { id: "x1-other".into() })));
    assert!(hub.send(&HubFrame::UpdateCancel(pill_proto::fleet::UpdateCancel { id: "x1".into() })));
    let said = hub
        .wait("current", Duration::from_secs(30), |seen| {
            let mine: Vec<_> = seen.updates.iter().filter(|r| r.id == "x1").cloned().collect();
            mine.iter().any(|r| r.state == NodeUpdateState::Current).then_some(mine)
        })
        .await;
    assert_eq!(line_states(&said), [NodeUpdateState::Staging, NodeUpdateState::Current], "{said:?}");
    // Called off mid-download: the last stage it said was the download's.
    assert_eq!(line_stages(&said), [UpdateStage::FetchingManifest, UpdateStage::Downloading], "{said:?}");
    let current = said.last().unwrap();
    assert!(current.code.is_none() && current.error.is_none() && current.progress.is_none(), "{said:?}");
    assert!(hub.seen(|seen| seen.updates.iter().all(|r| r.id != "x1-other")), "another order's cancel is passed over, said nothing of");
    assert_eq!(hub.seen(|seen| seen.updates.iter().filter(|r| r.id == "x0").count()), 1, "the idle answer is said once");
    let left = staging_of(node.pid());
    assert!(left.is_empty(), "nothing left staged: {left:?}");
    assert!(!exe_dir().join("pill-node.prev").exists(), "nothing swapped");
    assert!(hub.connected(), "the node goes on as it was");

    // The next order is the node's own: refused for its bytes, never busy.
    let mut tampered = rel.tarball.clone();
    tampered[10] ^= 0xff;
    let mut files = HashMap::new();
    files.insert(format!("/y/{}", rel.name), tampered);
    let relay = start_relay(files, None).await;
    let url = format!("http://127.0.0.1:{}/y/{}", relay.port, rel.name);
    assert!(hub.send(&HubFrame::Update(order("x2", NEW, &rel, signed(&rel.manifest, "primary"), url))));
    let next = hub.wait("the next order to end", Duration::from_secs(60), |seen| seen.updates.iter().find(|r| r.id == "x2" && r.state == NodeUpdateState::Failed).cloned()).await;
    assert_eq!(next.code, Some(FailureCode::VerifyFailed), "{next:?}");
    let left = staging_of(node.pid());
    assert!(left.is_empty(), "nothing left staged after the next order: {left:?}");
    node.stop();
}

// --- PillNode.app, updated whole ------------------------------------------------------

/// One entry of a release's tarball under `<top>/`.
enum Item {
    Dir(&'static str),
    File(&'static str, Vec<u8>, u32),
    Link(&'static str, &'static str),
    HardLink(&'static str, &'static str),
    Fifo(&'static str),
    /// A path written into the header as it is (`..` too), with no check.
    RawFile(&'static str),
}

fn tarball_of(top: &str, items: &[Item]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    let mut dir = tar::Header::new_gnu();
    dir.set_entry_type(tar::EntryType::Directory);
    dir.set_path(format!("{top}/")).unwrap();
    dir.set_mode(0o755);
    dir.set_size(0);
    dir.set_cksum();
    builder.append(&dir, std::io::empty()).unwrap();
    for item in items {
        let mut header = tar::Header::new_gnu();
        header.set_size(0);
        header.set_mode(0o755);
        let mut body: &[u8] = &[];
        match item {
            Item::Dir(path) => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_path(format!("{top}/{path}/")).unwrap();
            }
            Item::File(path, bytes, mode) => {
                header.set_path(format!("{top}/{path}")).unwrap();
                header.set_mode(*mode);
                header.set_size(bytes.len() as u64);
                body = bytes;
            }
            Item::Link(path, target) | Item::HardLink(path, target) => {
                header.set_entry_type(if matches!(item, Item::Link(..)) { tar::EntryType::Symlink } else { tar::EntryType::Link });
                header.set_path(format!("{top}/{path}")).unwrap();
                header.set_link_name(target).unwrap();
            }
            Item::Fifo(path) => {
                header.set_entry_type(tar::EntryType::Fifo);
                header.set_path(format!("{top}/{path}")).unwrap();
            }
            Item::RawFile(path) => {
                let name = format!("{top}/{path}");
                header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
                header.set_size(1);
                body = b"x";
            }
        }
        header.set_cksum();
        builder.append(&header, body).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// A `PillNode.app` as a release lays it out, of `version`, its node a
/// script saying `says` to `--version` and doing `otherwise` else.
fn app_items(version: &str, says: &str, otherwise: &str) -> Vec<Item> {
    let plist = format!("<plist><dict><key>CFBundleIdentifier</key><string>dev.pill.node</string><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>\n").into_bytes();
    vec![
        Item::Dir("PillNode.app"),
        Item::Dir("PillNode.app/Contents"),
        Item::File("PillNode.app/Contents/Info.plist", plist, 0o644),
        Item::Dir("PillNode.app/Contents/MacOS"),
        Item::File("PillNode.app/Contents/MacOS/pill-node", script(says, otherwise), 0o755),
        Item::File("PillNode.app/Contents/MacOS/pill-shim", format!("shim {version}").into_bytes(), 0o755),
        Item::Dir("PillNode.app/Contents/Helpers"),
        Item::File("PillNode.app/Contents/Helpers/cua-driver", format!("cua-driver {version}").into_bytes(), 0o755),
        Item::Dir("PillNode.app/Contents/Resources"),
        Item::File("PillNode.app/Contents/Resources/LICENSE-cua-driver", b"MIT License".to_vec(), 0o644),
        Item::Link("PillNode.app/Contents/Resources/license", "LICENSE-cua-driver"),
        Item::Dir("PillNode.app/Contents/_CodeSignature"),
        Item::File("PillNode.app/Contents/_CodeSignature/CodeResources", format!("sealed {version}").into_bytes(), 0o644),
    ]
}

/// A release whose tarball holds the bare binaries and `PillNode.app`.
fn app_release(version: &str, seq: u64, items: Vec<Item>) -> Release {
    let name = tarball_name(version, this_os(), this_arch());
    let top = name.strip_suffix(".tar.gz").unwrap();
    let mut all = vec![Item::File("pill-node", script(&format!("pill-node {version}"), "exit 0"), 0o755), Item::File("pill", b"the cli".to_vec(), 0o755)];
    all.extend(items);
    release_of(version, seq, tarball_of(top, &all), |_| {})
}

const CODESIGN_STAND_IN: &str = r#"#!/bin/sh
dir='@DIR@'
echo "$@" >>"$dir/codesign.log"
signer() { if [ -f "$1/Contents/_CodeSignature/signer" ]; then cat "$1/Contents/_CodeSignature/signer"; else echo adhoc; fi; }
anchor() { case "$1" in self:*) echo "H\"${1#self:}\"" ;; *) echo "$1" ;; esac; }
case "$1" in
  -dvv)
    [ -e "$dir/codesign-d-fails" ] && { echo "$2: code object is not signed at all" >&2; exit 1; }
    s=$(signer "$2")
    echo "Executable=$2/Contents/MacOS/pill-node" >&2
    echo "Identifier=dev.pill.node" >&2
    case "$s" in
      adhoc) echo "Signature=adhoc" >&2; echo "TeamIdentifier=not set" >&2 ;;
      self:*) echo "Authority=${s#self:}" >&2; echo "Signature size=1234" >&2; echo "TeamIdentifier=not set" >&2 ;;
      *) echo "Authority=Developer ID Application: Test ($s)" >&2; echo "TeamIdentifier=$s" >&2 ;;
    esac
    exit 0 ;;
  -d)
    [ -e "$dir/codesign-r-fails" ] && { echo "$3: requirement could not be read" >&2; exit 1; }
    s=$(signer "$3")
    echo "Executable=$3/Contents/MacOS/pill-node" >&2
    case "$s" in
      adhoc) echo '# designated => cdhash H"0123abcd"' ;;
      self:*) echo "designated => identifier \"dev.pill.node\" and certificate root = $(anchor "$s")" ;;
      *) echo "designated => identifier \"dev.pill.node\" and anchor apple generic and certificate leaf[subject.OU] = $s" ;;
    esac
    exit 0 ;;
  --verify)
    shift 3; req=""
    if [ "$1" = -R ]; then req="$2"; shift 2; fi
    [ -e "$dir/codesign-refuses" ] && { echo 'a sealed resource is missing or invalid' >&2; exit 1; }
    if [ -n "$req" ]; then
      case "$req" in "="*) ;; *) echo "$req: No such file or directory" >&2; exit 1 ;; esac
      want="${req##* = }"; s=$(anchor "$(signer "$1")")
      [ "$s" = "$want" ] || { echo "$1: test-requirement: code failed to satisfy specified code requirement(s)" >&2; exit 3; }
    fi
    exit 0 ;;
esac
echo "codesign stand-in: $*" >&2
exit 2
"#;

/// A node installed as `<share>/PillNode.app`, the bare binaries in `bin/`
/// beside, and a stand-in `codesign` that writes down what it is asked. It
/// reads an app's signer from `Contents/_CodeSignature/signer` (a team,
/// `self:<name>` for a self-signed certificate of no team, or none: ad
/// hoc), says it to `-dvv` and its designated requirement to
/// `-d -r-` as macOS does, and checks `--verify -R =<requirement>` by that
/// team. `codesign-refuses` makes every `--verify` fail, `codesign-d-fails`
/// every `-dvv`, `codesign-r-fails` every `-d -r-`.
struct AppInstall {
    scratch: Scratch,
    share: PathBuf,
    data: PathBuf,
}

impl AppInstall {
    fn new(name: &str, node: Vec<u8>) -> AppInstall {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new(name);
        let share = scratch.dir.join("share/pill");
        let data = scratch.dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let app = share.join("PillNode.app/Contents");
        for (path, bytes, mode) in [
            ("Info.plist", b"<plist>old</plist>\n".to_vec(), 0o644),
            ("MacOS/pill-node", node, 0o755),
            ("MacOS/pill-shim", b"shim old".to_vec(), 0o755),
            ("Helpers/cua-driver", b"cua-driver old".to_vec(), 0o755),
            ("Resources/LICENSE-cua-driver", b"MIT License".to_vec(), 0o644),
            ("_CodeSignature/CodeResources", b"sealed old".to_vec(), 0o644),
        ] {
            std::fs::create_dir_all(app.join(path).parent().unwrap()).unwrap();
            std::fs::write(app.join(path), bytes).unwrap();
            std::fs::set_permissions(app.join(path), std::fs::Permissions::from_mode(mode)).unwrap();
        }
        std::os::unix::fs::symlink("LICENSE-cua-driver", app.join("Resources/license")).unwrap();
        std::fs::create_dir_all(scratch.dir.join("bin")).unwrap();
        let codesign = scratch.dir.join("codesign");
        write_executable(&codesign, CODESIGN_STAND_IN.replace("@DIR@", &scratch.dir.display().to_string()));
        AppInstall { scratch, share, data }
    }

    fn app(&self) -> PathBuf {
        self.share.join("PillNode.app")
    }

    fn prev(&self) -> PathBuf {
        self.share.join("PillNode.app.prev")
    }

    fn exe(&self) -> PathBuf {
        self.app().join("Contents/MacOS/pill-node")
    }

    fn ctx(&self, relay: &Relay) -> Ctx {
        Ctx {
            data: self.data.clone(),
            exe: self.exe(),
            version: old().into(),
            channel: "stable".into(),
            hub: format!("ws://127.0.0.1:{}/node", relay.port),
            node: "nod_test".into(),
            key: "the-node-key".into(),
            sandbox: false,
            argv: vec![self.exe().into_os_string(), "run".into()],
            secrets: Vec::new(),
            restart: RestartStrategy::ExitForSupervisor { label: Some("dev.pill.node".into()) },
            codesign: Some(self.scratch.dir.join("codesign")),
            slsa: pill_release::slsa::Mode::Enforce,
        }
    }

    /// The running app, signed by `team` (as the stand-in `codesign` reads it).
    fn sign_running(&self, team: &str) {
        std::fs::write(self.app().join("Contents/_CodeSignature/signer"), team).unwrap();
    }

    fn mark(&self, name: &str, on: bool) {
        let path = self.scratch.dir.join(name);
        if on {
            std::fs::write(path, "").unwrap();
        } else {
            let _ = std::fs::remove_file(path);
        }
    }

    fn codesign_log(&self) -> String {
        std::fs::read_to_string(self.scratch.dir.join("codesign.log")).unwrap_or_default()
    }

    /// Beside the app, only what is named (no staging, no `.failed-`).
    fn beside(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.share).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn trust_untouched(&self) -> bool {
        let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(self.data.join(update::TRUST_FILE)).unwrap()).unwrap();
        trust == pill_release::keys::test::seeded_trust()
    }
}

/// Every file, folder and link under `dir`, with its bytes, its link's
/// target and its executable bit: a whole app as it stands.
fn tree(dir: &Path) -> Vec<(String, String)> {
    use std::os::unix::fs::PermissionsExt;
    fn walk(root: &Path, at: &Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(at).unwrap().flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let rel = path.strip_prefix(root).unwrap().display().to_string();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.file_type().is_symlink() {
                out.push((rel, format!("-> {}", std::fs::read_link(&path).unwrap().display())));
            } else if meta.is_dir() {
                out.push((rel.clone(), "dir".into()));
                walk(root, &path, out);
            } else {
                let exec = meta.permissions().mode() & 0o111 != 0;
                out.push((rel, format!("{}{}", if exec { "x " } else { "" }, String::from_utf8_lossy(&std::fs::read(&path).unwrap()))));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out
}

async fn app_setup(name: &str, rel: &Release) -> (AppInstall, Relay) {
    let install = AppInstall::new(name, script(&format!("pill-node {}", old()), "exit 0"));
    let mut files = HashMap::new();
    files.insert(path(rel), rel.tarball.clone());
    let relay = start_relay(files, Some("Pill-Node nod_test the-node-key".into())).await;
    (install, relay)
}

fn new_app() -> Vec<Item> {
    app_items(NEW, &format!("pill-node {NEW} (engine test)"), "exit 0")
}

#[tokio::test]
async fn a_node_in_pillnode_app_is_staged_and_swapped_whole_and_its_prev_goes_once_welcomed() {
    let rel = app_release(NEW, 21, new_app());
    let (install, relay) = app_setup("update-app-done", &rel).await;
    let before = tree(&install.app());
    let (said, plan) = run(&install.ctx(&relay), &order("ua1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    let plan = plan.expect("a restart");
    // launchd starts what is at the job's path: the new app's node.
    assert_eq!(plan.exe, install.exe());
    let guard = plan.guard.as_ref().unwrap();
    assert_eq!(guard.program, install.prev().join("Contents/MacOS/pill-node"), "the guard is the old app's own node, sealed in it");
    assert!(guard.supervised && guard.label.as_deref() == Some("dev.pill.node"));

    // The new app in place, whole: its files, links and executable bits as
    // the release has them; the old app kept whole beside it.
    let now = tree(&install.app());
    assert!(now.contains(&("Contents/Resources/license".into(), "-> LICENSE-cua-driver".into())), "{now:?}");
    assert!(now.contains(&("Contents/Helpers/cua-driver".into(), format!("x cua-driver {NEW}"))), "{now:?}");
    assert!(now.contains(&("Contents/Resources/LICENSE-cua-driver".into(), "MIT License".into())), "not executable: {now:?}");
    assert!(now.contains(&("Contents/_CodeSignature/CodeResources".into(), format!("sealed {NEW}"))));
    assert_eq!(tree(&install.prev()), before, "the old app, untouched");
    // Nothing renamed inside either app, nothing staged left beside them.
    assert!(!now.iter().chain(tree(&install.prev()).iter()).any(|(path, _)| path.ends_with(".prev")), "{now:?}");
    assert_eq!(install.beside(), ["PillNode.app", "PillNode.app.prev"]);
    // Its signature was checked, staged, before the swap: the running app
    // is ad hoc, so the new one need only verify (no requirement to meet).
    let log = install.codesign_log();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.first().copied(), Some(format!("-dvv {}", install.app().display()).as_str()), "{log}");
    assert!(lines.iter().any(|line| line.starts_with("--verify --strict --deep ") && line.contains(".pill-staging-") && line.ends_with("PillNode.app")), "{log}");
    assert!(!log.contains("-R ") && !log.contains("-r-"), "{log}");

    let pending = update::read_pending(&install.data).unwrap();
    assert_eq!(pending.bundle.as_deref(), Some(install.app().as_path()));
    assert!(pending.binaries.is_empty() && !pending.swapping);
    assert!(pending.placed.contains_key("pill-node"), "{pending:?}");
    let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(install.data.join(update::TRUST_FILE)).unwrap()).unwrap();
    assert_eq!(trust.seen["stable"].seq, 21);

    // On trial, then welcomed: done, and the old app goes.
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    let report = update::welcomed(&install.data, NEW, None).expect("done");
    assert_eq!((report.id.as_str(), report.state), ("ua1", NodeUpdateState::Done));
    assert!(update::read_pending(&install.data).is_none());
    assert_eq!(install.beside(), ["PillNode.app"], "no old app left to pile up");
    assert_eq!(tree(&install.app()), now, "the new app kept");
}

/// Old apps a welcome moved aside and never removed (the node stopped
/// between that rename and the removal) are removed by the next swap,
/// files and folders alike; one this process moved aside (its removal may
/// still be running) and anything else beside the app are left alone.
#[tokio::test]
async fn a_swap_removes_old_apps_a_welcome_left_behind_and_nothing_else() {
    let rel = app_release(NEW, 23, new_app());
    let (install, relay) = app_setup("update-app-sweep", &rel).await;
    let other = std::process::id().wrapping_add(1);
    let left_dir = format!(".PillNode.app.prev.removing.{other}-1");
    let left_file = format!(".PillNode.app.prev.removing.{other}-2");
    let ours = format!(".PillNode.app.prev.removing.{}-3", std::process::id());
    std::fs::create_dir_all(install.share.join(&left_dir).join("Contents/MacOS")).unwrap();
    std::fs::write(install.share.join(&left_dir).join("Contents/MacOS/pill-node"), "an old node").unwrap();
    std::fs::write(install.share.join(&left_file), "half removed").unwrap();
    std::fs::create_dir_all(install.share.join(&ours).join("Contents")).unwrap();
    std::fs::write(install.share.join(&ours).join("Contents/Info.plist"), "being removed").unwrap();
    let unrelated = [".PillNode.app.prev.removing", ".PillNode.app.prev.removingX", "PillNode.app.bak-20261211T000000Z-abcd", "notes.txt"];
    for name in unrelated {
        std::fs::write(install.share.join(name), name).unwrap();
    }

    let (said, plan) = run(&install.ctx(&relay), &order("us1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some(), "{said:?}");
    let mut want: Vec<String> = unrelated.iter().map(|name| name.to_string()).chain([ours.clone(), "PillNode.app".into(), "PillNode.app.prev".into()]).collect();
    want.sort();
    assert_eq!(install.beside(), want, "only the ones a welcome left are gone");
    for name in unrelated {
        assert_eq!(std::fs::read_to_string(install.share.join(name)).unwrap(), name, "{name} untouched");
    }
    assert_eq!(std::fs::read_to_string(install.share.join(&ours).join("Contents/Info.plist")).unwrap(), "being removed");
}

/// A running app signed by a self-signed certificate (no team, but a real
/// designated requirement) is held to that requirement as a team's is: an
/// app signed by the same certificate swaps; an ad hoc build, another
/// certificate's or a team's is refused as `app_signature`.
#[tokio::test]
async fn a_pillnode_app_signed_by_a_self_signed_certificate_takes_only_an_app_that_meets_its_requirement() {
    let rel = app_release(NEW, 50, signed_app(NEW, Some("self:Pill Local Signing")));
    let (install, relay) = app_setup("update-app-self-signed", &rel).await;
    install.sign_running("self:Pill Local Signing");

    // The same certificate: swapped, held to the running app's requirement.
    let (said, plan) = run(&install.ctx(&relay), &order("uc1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some(), "{said:?}");
    let log = install.codesign_log();
    assert!(log.contains(&format!("-d -r- {}", install.app().display())), "its requirement is read though it has no team: {log}");
    assert!(
        log.lines().any(|line| line.starts_with("--verify --strict --deep -R =identifier \"dev.pill.node\" and certificate root = H\"Pill Local Signing\" ") && line.ends_with("PillNode.app")),
        "{log}"
    );
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    assert!(update::welcomed(&install.data, NEW, None).is_some());
    assert_eq!(install.beside(), ["PillNode.app"]);
    let kept = tree(&install.app());

    for (seq, signer, name) in [(51, None, "ad hoc"), (52, Some("self:Someone Else"), "another certificate"), (53, Some("TEAMAAAAAA"), "a team")] {
        let rel = app_release("99.3.0", seq, signed_app("99.3.0", signer));
        let mut files = HashMap::new();
        files.insert(path(&rel), rel.tarball.clone());
        let relay = start_relay(files, None).await;
        let (said, plan) = run(&install.ctx(&relay), &order(&format!("uc{seq}"), "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
        assert!(plan.is_none(), "{name}");
        assert!(failed_with(&said, "app_signature"), "{name}: {said:?}");
        let why = said.last().unwrap().1.as_ref().unwrap().message.clone();
        assert!(why.contains("a certificate of no team (Pill Local Signing)") && why.contains("designated requirement"), "{name}: {why}");
    }
    assert_eq!(tree(&install.app()), kept, "every refusal left the app as it was");
    assert_eq!(install.beside(), ["PillNode.app"]);
}

#[tokio::test]
async fn a_pillnode_app_never_welcomed_is_rolled_back_whole() {
    let rel = app_release(NEW, 22, new_app());
    let (install, relay) = app_setup("update-app-boots", &rel).await;
    let before = tree(&install.app());
    let ctx = install.ctx(&relay);
    let (_, plan) = run(&ctx, &order("ua2", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    for boot in 1..=update::MAX_BOOTS {
        let Boot::Trial(trial) = update::on_start(&install.data, NEW) else { panic!("boot {boot} is on trial") };
        assert_eq!(trial.boots, boot);
    }
    let Boot::Exec(back) = update::on_start(&install.data, NEW) else { panic!("rolled back") };
    assert_eq!(back.exe, install.exe(), "the old app's node, at the job's path");
    assert!(back.guard.is_none());
    assert_eq!(tree(&install.app()), before, "the old app is back, whole");
    assert_eq!(install.beside(), ["PillNode.app"], "no .prev, nothing failed left beside it");
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.state, outcome.code), ("ua2", NodeUpdateState::RolledBack, Some(FailureCode::StartFailed)));
    assert!(update::read_pending(&install.data).is_none());
    assert!(matches!(update::on_start(&install.data, old()), Boot::Normal));

    // The trial's deadline does the same, for the guard or the node.
    let (_, plan) = run(&ctx, &order("ua2b", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    let late = update::trial_expired(&install.data, "ua2b", NEW).expect("rolled back at the deadline");
    assert_eq!(late.exe, install.exe());
    assert_eq!(tree(&install.app()), before);
    assert_eq!(install.beside(), ["PillNode.app"]);
}

#[tokio::test]
async fn a_pillnode_app_swap_cut_short_is_put_back_at_the_next_start() {
    let rel = app_release(NEW, 23, new_app());
    let (install, relay) = app_setup("update-app-cut-short", &rel).await;
    let before = tree(&install.app());
    let ctx = install.ctx(&relay);
    let cut_short = |install: &AppInstall| {
        let mut pending = update::read_pending(&install.data).unwrap();
        pending.swapping = true;
        std::fs::write(install.data.join(update::PENDING_FILE), serde_json::to_vec(&pending).unwrap()).unwrap();
    };

    // Cut after both renames, before the pending file said so.
    let (_, plan) = run(&ctx, &order("ua3", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    cut_short(&install);
    let Boot::Exec(back) = update::on_start(&install.data, NEW) else { panic!("back to the old app") };
    assert_eq!(back.exe, install.exe());
    assert_eq!(tree(&install.app()), before);
    assert_eq!(install.beside(), ["PillNode.app"]);
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.state, outcome.code), ("ua3", NodeUpdateState::RolledBack, Some(FailureCode::SwapFailed)));

    // Cut between the two renames: no app at its path, the old one at .prev.
    let (_, plan) = run(&ctx, &order("ua3b", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    cut_short(&install);
    std::fs::remove_dir_all(install.app()).unwrap();
    // Whatever starts (the old node from the guard): the old app is put back.
    assert!(matches!(update::on_start(&install.data, old()), Boot::Normal));
    assert_eq!(tree(&install.app()), before);
    assert_eq!(install.beside(), ["PillNode.app"]);
    assert_eq!(update::take_outcome(&install.data).unwrap().code, Some(FailureCode::SwapFailed));

    // Cut before the first rename: the old app at its path, a stale .prev
    // an earlier update left beside it. Neither is touched.
    let (_, plan) = run(&ctx, &order("ua3c", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    cut_short(&install);
    // As it was before the swap: the old app back at its path (a copy), the
    // new one as a stale .prev.
    let stale = tree(&install.app());
    std::fs::remove_dir_all(install.app()).unwrap();
    copy_tree(&install.prev(), &install.app());
    assert_eq!(tree(&install.app()), before);
    std::fs::remove_dir_all(install.prev()).unwrap();
    copy_tree_from(&stale, &install.prev());
    assert!(matches!(update::on_start(&install.data, old()), Boot::Normal));
    assert_eq!(tree(&install.app()), before, "the old app is left as it is");
    assert_eq!(tree(&install.prev()), stale, "a stale .prev is never put over it");
    assert!(update::read_pending(&install.data).is_none());
}

/// A copy of `from` at `to`: new files, as a reinstall by hand makes.
fn copy_tree(from: &Path, to: &Path) {
    copy_tree_from(&tree(from), to);
}

fn copy_tree_from(items: &[(String, String)], to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for (path, what) in items {
        let at = to.join(path);
        if what == "dir" {
            std::fs::create_dir_all(&at).unwrap();
        } else if let Some(target) = what.strip_prefix("-> ") {
            std::os::unix::fs::symlink(target, &at).unwrap();
        } else if let Some(bytes) = what.strip_prefix("x ") {
            write_executable(&at, bytes);
        } else {
            std::fs::write(&at, what).unwrap();
        }
    }
}

#[tokio::test]
async fn a_pillnode_app_reinstalled_by_hand_after_the_swap_is_never_rolled_back() {
    let rel = app_release(NEW, 24, new_app());
    let (install, relay) = app_setup("update-app-reinstalled", &rel).await;
    let (_, plan) = run(&install.ctx(&relay), &order("ua4", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    // `install.sh` (or `pill-deploy`) puts an app in place by hand: a copy,
    // renamed over it.
    let by_hand = install.scratch.dir.join("by-hand/PillNode.app");
    copy_tree(&install.prev(), &by_hand);
    std::fs::write(by_hand.join("Contents/Info.plist"), "<plist>by hand</plist>\n").unwrap();
    let reinstalled = tree(&by_hand);
    std::fs::remove_dir_all(install.app()).unwrap();
    std::fs::rename(&by_hand, install.app()).unwrap();
    // Its node starts: the update is dropped, nothing moved, nothing said.
    assert!(matches!(update::on_start(&install.data, old()), Boot::Normal));
    assert!(update::read_pending(&install.data).is_none());
    assert!(update::take_outcome(&install.data).is_none(), "no rollback said");
    assert_eq!(tree(&install.app()), reinstalled);
    assert!(install.prev().exists(), "the .prev is left as it was");

    // At a trial's deadline too.
    std::fs::remove_dir_all(install.prev()).unwrap();
    let rel = app_release("99.3.0", 25, app_items("99.3.0", "pill-node 99.3.0", "exit 0"));
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let (_, plan) = run(&install.ctx(&relay), &order("ua4b", "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some());
    assert!(matches!(update::on_start(&install.data, "99.3.0"), Boot::Trial(_)));
    // Its node rewritten in place: another file.
    std::fs::write(install.exe(), script("pill-node 99.3.0 (by hand)", "exit 0")).unwrap();
    let rewritten = tree(&install.app());
    assert!(update::trial_expired(&install.data, "ua4b", "99.3.0").is_none(), "no restart on the old app");
    assert_eq!(tree(&install.app()), rewritten);
    assert!(update::read_pending(&install.data).is_none());
}

#[tokio::test]
async fn a_pillnode_app_whose_signature_does_not_hold_is_refused_and_nothing_changes() {
    let rel = app_release(NEW, 26, new_app());
    let (install, relay) = app_setup("update-app-codesign", &rel).await;
    let before = tree(&install.app());
    std::fs::write(install.scratch.dir.join("codesign-refuses"), "").unwrap();
    let (said, plan) = run(&install.ctx(&relay), &order("ua5", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "app_signature"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::VerifyFailed));
    assert!(said.last().unwrap().1.as_ref().unwrap().message.contains("sealed resource"), "{said:?}");
    assert_eq!(tree(&install.app()), before);
    assert_eq!(install.beside(), ["PillNode.app"], "nothing staged left, no .prev");
    assert!(update::read_pending(&install.data).is_none());
    assert!(install.trust_untouched());

    // Its node is never run: its signature is checked first.
    let log = install.codesign_log();
    assert!(log.contains("--verify"), "{log}");

    // A staged node that verifies but is not the version ordered: its
    // signature checked first, then its self-check refuses it.
    std::fs::remove_file(install.scratch.dir.join("codesign-refuses")).unwrap();
    let _ = std::fs::remove_file(install.scratch.dir.join("codesign.log"));
    let rel = app_release(NEW, 27, app_items(NEW, "pill-node 0.1.9", "exit 0"));
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let (said, _) = run(&install.ctx(&relay), &order("ua5b", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(failed_with(&said, "self_check"), "{said:?}");
    assert!(install.codesign_log().contains("--verify --strict --deep "), "verified before it ran: {}", install.codesign_log());
    assert_eq!(install.beside(), ["PillNode.app"]);
}

/// The new app's items, signed by `team` (`None`: ad hoc).
fn signed_app(version: &str, team: Option<&str>) -> Vec<Item> {
    let mut items = app_items(version, &format!("pill-node {version} (engine test)"), "exit 0");
    if let Some(team) = team {
        items.push(Item::File("PillNode.app/Contents/_CodeSignature/signer", team.as_bytes().to_vec(), 0o644));
    }
    items
}

/// A running app signed by a team takes a new app only when it meets the
/// running app's designated requirement (`--verify -R =<requirement>`, two
/// arguments): the same team swaps; an ad hoc build, or another team's, is
/// refused as `app_signature`, naming both signers, with nothing staged and
/// the trust state as it was; anything `codesign` cannot say of the running
/// app fails closed.
#[tokio::test]
async fn a_pillnode_app_signed_by_a_team_takes_only_an_app_that_meets_its_requirement() {
    let rel = app_release(NEW, 40, signed_app(NEW, Some("TEAMAAAAAA")));
    let (install, relay) = app_setup("update-app-requirement", &rel).await;
    install.sign_running("TEAMAAAAAA");
    let trust_seq = |install: &AppInstall| -> u64 {
        let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(install.data.join(update::TRUST_FILE)).unwrap()).unwrap();
        trust.seen.get("stable").map_or(0, |seen| seen.seq)
    };

    // The same team: swapped.
    let (said, plan) = run(&install.ctx(&relay), &order("ur1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    assert!(plan.is_some());
    let log = install.codesign_log();
    assert!(log.contains(&format!("-d -r- {}", install.app().display())), "{log}");
    assert!(
        log.lines().any(|line| line.starts_with("--verify --strict --deep -R =identifier \"dev.pill.node\" and anchor apple generic and certificate leaf[subject.OU] = TEAMAAAAAA ") && line.ends_with("PillNode.app")),
        "the requirement is its own argument, with its leading =: {log}"
    );
    assert!(matches!(update::on_start(&install.data, NEW), Boot::Trial(_)));
    assert!(update::welcomed(&install.data, NEW, None).is_some());
    assert_eq!(install.beside(), ["PillNode.app"]);
    let kept = tree(&install.app());
    let seq = trust_seq(&install);
    assert_eq!(seq, 40);

    let refused = |said: &Said, what: &str| {
        assert!(failed_with(said, "app_signature"), "{what}: {said:?}");
        assert_eq!(last_kind(said), Some(FailureCode::VerifyFailed), "{what}");
        said.last().unwrap().1.as_ref().unwrap().message.clone()
    };
    let try_release = |seq: u64, team: Option<&'static str>| {
        let rel = app_release("99.3.0", seq, signed_app("99.3.0", team));
        let mut files = HashMap::new();
        files.insert(path(&rel), rel.tarball.clone());
        (rel, files)
    };

    // An ad hoc build: refused, naming both signers.
    let (rel, files) = try_release(41, None);
    let relay = start_relay(files, None).await;
    let (said, plan) = run(&install.ctx(&relay), &order("ur2", "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    let why = refused(&said, "ad hoc");
    assert!(why.contains("signed by ad hoc") && why.contains("team TEAMAAAAAA") && why.contains("designated requirement"), "{why}");
    // Another team's: refused.
    let (rel, files) = try_release(42, Some("TEAMBBBBBB"));
    let relay = start_relay(files, None).await;
    let (said, _) = run(&install.ctx(&relay), &order("ur3", "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    let why = refused(&said, "another team");
    assert!(why.contains("team TEAMBBBBBB") && why.contains("team TEAMAAAAAA"), "{why}");
    // What codesign cannot say of the running app fails closed: its signer,
    // then its requirement.
    let (rel, files) = try_release(43, Some("TEAMAAAAAA"));
    let relay = start_relay(files, None).await;
    install.mark("codesign-d-fails", true);
    let (said, _) = run(&install.ctx(&relay), &order("ur4", "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    let why = refused(&said, "codesign -dvv fails");
    assert!(why.contains("could not be read") && why.contains("if it is unsigned, deploy a signed PillNode.app in its place (pill-deploy node --app, without --no-sign)"), "{why}");
    install.mark("codesign-d-fails", false);
    install.mark("codesign-r-fails", true);
    let (said, _) = run(&install.ctx(&relay), &order("ur5", "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(refused(&said, "codesign -d -r- fails").contains("designated requirement could not be read"));
    install.mark("codesign-r-fails", false);
    // Every refusal left the app, its folder and the trust state as they were.
    assert_eq!(tree(&install.app()), kept);
    assert_eq!(install.beside(), ["PillNode.app"], "nothing staged left, no .prev");
    assert!(update::read_pending(&install.data).is_none());
    assert_eq!(trust_seq(&install), seq, "no refused manifest was taken");

    // The same team again: swapped.
    let (said, plan) = run(&install.ctx(&relay), &order("ur6", "99.3.0", &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_some(), "{said:?}");
    assert_eq!(trust_seq(&install), 43);
}

/// A node reached through a link into an app is refused before a byte is
/// fetched: `PillNode.app` that is a link (a rollback would find no app to
/// put back), or a bare node's program linked into an app (the swap would
/// put a bare program in its place, outside the app).
#[tokio::test]
async fn a_node_reached_through_a_link_into_an_app_is_refused_before_anything_is_fetched() {
    let rel = app_release(NEW, 50, new_app());
    let (install, relay) = app_setup("update-app-linked", &rel).await;
    let real = install.scratch.dir.join("real/PillNode.app");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::rename(install.app(), &real).unwrap();
    std::os::unix::fs::symlink(&real, install.app()).unwrap();
    let before = tree(&real);
    let (said, plan) = run(&install.ctx(&relay), &order("uk1", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "unsupported"), "{said:?}");
    let why = said.last().unwrap().1.as_ref().unwrap().message.clone();
    assert!(why.contains("is a link to") && why.contains("real/PillNode.app"), "{why}");
    assert!(relay.asked.lock().unwrap().is_empty(), "nothing fetched");
    assert!(std::fs::symlink_metadata(install.app()).unwrap().file_type().is_symlink(), "the link is left as it is");
    assert_eq!(tree(&real), before);
    assert_eq!(install.beside(), ["PillNode.app"]);

    // A bare node whose program is a link into an app.
    let bare = Install::new("update-bare-linked", script(&format!("pill-node {}", old()), "exit 0"));
    std::fs::remove_file(bare.exe()).unwrap();
    std::os::unix::fs::symlink(real.join("Contents/MacOS/pill-node"), bare.exe()).unwrap();
    let rel = release(NEW, 51, &good_files());
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let (said, plan) = run(&bare.ctx(&relay), &order("uk2", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "unsupported"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::Unsupported));
    let why = said.last().unwrap().1.as_ref().unwrap().message.clone();
    assert!(why.contains("leads into an app") && why.contains("PillNode.app/Contents/MacOS/pill-node"), "{why}");
    assert!(relay.asked.lock().unwrap().is_empty(), "nothing fetched");
    assert!(std::fs::symlink_metadata(bare.exe()).unwrap().file_type().is_symlink(), "the link is left as it is");
    assert!(bare.read("pill-node.prev").is_none() && bare.no_staging());
    assert_eq!(tree(&real), before);
}

#[tokio::test]
async fn a_pillnode_app_that_leads_outside_itself_is_refused() {
    let scratch = Scratch::new("update-app-unsafe");
    let top = "pill-v99.2.0-test";
    let node = || Item::File("PillNode.app/Contents/MacOS/pill-node", script("pill-node 99.2.0", "exit 0"), 0o755);
    let cases: Vec<(&str, Vec<Item>)> = vec![
        ("a path with ..", vec![node(), Item::RawFile("PillNode.app/Contents/../../../escaped")]),
        ("an absolute link", vec![node(), Item::Link("PillNode.app/Contents/Resources/x", "/etc/passwd")]),
        ("a link above the app", vec![node(), Item::Link("PillNode.app/Contents/Resources/x", "../../../outside")]),
        ("a chain of links out", vec![node(), Item::Link("PillNode.app/Contents/up", ".."), Item::Link("PillNode.app/Contents/out", "up/..")]),
        ("a file through a link", vec![node(), Item::Dir("PillNode.app/Contents/Resources"), Item::Link("PillNode.app/Contents/via", "Resources"), Item::File("PillNode.app/Contents/via/evil", b"x".to_vec(), 0o644)]),
        ("a dangling link", vec![node(), Item::Dir("PillNode.app/Contents/Resources"), Item::Link("PillNode.app/Contents/Resources/gone", "nothing-here")]),
        ("a dangling link out through another", vec![node(), Item::Link("PillNode.app/Contents/up", ".."), Item::Link("PillNode.app/Contents/x", "up/../gone")]),
        ("a hard link", vec![node(), Item::HardLink("PillNode.app/Contents/MacOS/pill-shim", "pill-v99.2.0-test/PillNode.app/Contents/MacOS/pill-node")]),
        ("a pipe", vec![node(), Item::Fifo("PillNode.app/Contents/fifo")]),
        ("the same file twice", vec![node(), node()]),
    ];
    for (why, items) in cases {
        let tarball = scratch.dir.join("t.tar.gz");
        std::fs::write(&tarball, tarball_of(top, &items)).unwrap();
        let out = scratch.dir.join(format!("out-{}", why.replace(' ', "-")));
        let err = update::unpack_app(&tarball, top, "PillNode.app", &out).unwrap_err();
        assert_eq!(err.code, "unsafe_path", "{why}: {err}");
        assert!(!scratch.dir.join("escaped").exists() && !scratch.dir.parent().unwrap().join("escaped").exists(), "{why}");
    }
    // Outside the release's folder altogether.
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    let mut header = tar::Header::new_gnu();
    header.set_path("elsewhere/PillNode.app/Contents/MacOS/pill-node").unwrap();
    header.set_size(1);
    header.set_mode(0o755);
    header.set_cksum();
    builder.append(&header, &b"x"[..]).unwrap();
    std::fs::write(scratch.dir.join("t.tar.gz"), builder.into_inner().unwrap().finish().unwrap()).unwrap();
    assert_eq!(update::unpack_app(&scratch.dir.join("t.tar.gz"), top, "PillNode.app", &scratch.dir.join("out-elsewhere")).unwrap_err().code, "unsafe_path");

    // Links that stay inside are kept as links, and modes as they were.
    let tarball = scratch.dir.join("good.tar.gz");
    std::fs::write(&tarball, tarball_of(top, &app_items(NEW, "pill-node 99.2.0", "exit 0"))).unwrap();
    update::unpack_app(&tarball, top, "PillNode.app", &scratch.dir.join("good")).unwrap();
    let good = tree(&scratch.dir.join("good"));
    assert!(good.contains(&("Contents/Resources/license".into(), "-> LICENSE-cua-driver".into())), "{good:?}");
    assert!(good.contains(&("Contents/MacOS/pill-node".into(), format!("x {}", String::from_utf8(script("pill-node 99.2.0", "exit 0")).unwrap()))), "{good:?}");

    // Through the update: refused, and nothing staged is left.
    let mut items = new_app();
    items.push(Item::Link("PillNode.app/Contents/Resources/escape", "../../../../.."));
    let rel = app_release(NEW, 28, items);
    let (install, relay) = app_setup("update-app-unsafe-order", &rel).await;
    let before = tree(&install.app());
    let (said, plan) = run(&install.ctx(&relay), &order("ua6", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "unsafe_path"), "{said:?}");
    assert_eq!(tree(&install.app()), before);
    assert_eq!(install.beside(), ["PillNode.app"]);
    assert!(install.codesign_log().is_empty(), "refused before its signature is read");
    // A release with no PillNode.app for a node that runs in one.
    let rel = app_release(NEW, 29, Vec::new());
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let (said, _) = run(&install.ctx(&relay), &order("ua6b", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(failed_with(&said, "malformed"), "{said:?}");
    assert_eq!(install.beside(), ["PillNode.app"]);
}

/// `Pill.app` is the desktop app's updater's: its node never updates
/// itself, before a byte is fetched.
#[tokio::test]
async fn a_node_in_pill_app_is_still_refused() {
    let rel = app_release(NEW, 30, new_app());
    let (install, relay) = app_setup("update-pill-app", &rel).await;
    let pill_app = install.share.join("Pill.app");
    std::fs::rename(install.app(), &pill_app).unwrap();
    let mut ctx = install.ctx(&relay);
    ctx.exe = pill_app.join("Contents/MacOS/pill-node");
    let (said, plan) = run(&ctx, &order("ua7", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(plan.is_none());
    assert!(failed_with(&said, "unsupported"), "{said:?}");
    assert_eq!(last_kind(&said), Some(FailureCode::Unsupported));
    assert!(relay.asked.lock().unwrap().is_empty(), "nothing fetched");
    assert_eq!(install.beside(), ["Pill.app"]);
    // And a program other than the node inside PillNode.app.
    std::fs::rename(&pill_app, install.app()).unwrap();
    ctx.exe = install.app().join("Contents/MacOS/pill-shim");
    let (said, _) = run(&ctx, &order("ua7b", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert!(failed_with(&said, "unsupported"), "{said:?}");
}

/// The old app's own node is the guard: a new app whose node crashes is
/// rolled back by it, the guard's own app renamed back into place.
#[tokio::test]
async fn a_new_pillnode_app_that_crashes_is_rolled_back_by_the_old_apps_guard() {
    let real = std::fs::read(env!("CARGO_BIN_EXE_pill-node")).unwrap();
    let rel = app_release(NEW, 31, app_items(NEW, &format!("pill-node {NEW}"), "echo crashing >&2; exit 1"));
    let install = AppInstall::new("update-app-crash", real.clone());
    let mut files = HashMap::new();
    files.insert(path(&rel), rel.tarball.clone());
    let relay = start_relay(files, None).await;
    let before = tree_names(&install.app());
    // Started again, the old node runs `uninstall` on a folder of its own.
    let marker = install.scratch.dir.join("relaunched");
    std::fs::create_dir_all(&marker).unwrap();
    let mut ctx = install.ctx(&relay);
    ctx.restart = RestartStrategy::ExecInPlace;
    ctx.argv = vec![install.exe().into_os_string(), "uninstall".into()];
    ctx.secrets = vec![("PILL_NODE_DATA".into(), marker.clone().into_os_string())];
    let (said, plan) = run(&ctx, &order("ua8", NEW, &rel, signed(&rel.manifest, "primary"), path(&rel))).await;
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    let plan = plan.unwrap();
    assert_eq!(plan.guard.as_ref().unwrap().program, install.prev().join("Contents/MacOS/pill-node"));

    let mut child = std::process::Command::new(&plan.exe).args(&plan.argv[1..]).envs(plan.env.iter().cloned()).stderr(std::process::Stdio::null()).spawn().unwrap();
    update::spawn_guard(&plan, child.id()).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(1));

    let deadline = Instant::now() + Duration::from_secs(30);
    while marker.exists() || update::read_pending(&install.data).is_some() {
        assert!(Instant::now() < deadline, "the guard did not roll back and start the old node; its log: {}", std::fs::read_to_string(install.data.join(update::GUARD_LOG)).unwrap_or_default());
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(std::fs::read(install.exe()).unwrap() == real, "the old app's node is back");
    assert_eq!(tree_names(&install.app()), before);
    assert_eq!(install.beside(), ["PillNode.app"]);
    let outcome = update::take_outcome(&install.data).unwrap();
    assert_eq!((outcome.id.as_str(), outcome.state), ("ua8", NodeUpdateState::RolledBack));
}

/// The names in an app, without the bytes (a real node is large).
fn tree_names(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(&at).unwrap().flatten() {
            let path = entry.path();
            names.push(path.strip_prefix(dir).unwrap().display().to_string());
            if std::fs::symlink_metadata(&path).unwrap().is_dir() {
                stack.push(path);
            }
        }
    }
    names.sort();
    names
}
