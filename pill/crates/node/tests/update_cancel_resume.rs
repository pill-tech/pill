//! An update called off part way, then ordered again (TEAR-W14, wiki
//! `engineering/tear-testing`; deferred from TEAR-W7-FU1, whose tear host
//! does not link `pill-node`): the real `pill_node::update` staging against
//! a stand-in relay on loopback, with the release signed by the test keys.
//!
//! - **Mid-download**: the relay sends half the release and holds the line.
//!   The cancel drops the fetch: no partial release is left beside the
//!   executable, nothing is swapped or taken into the trust state, and the
//!   node says `current` (again when asked again, its first word lost). The
//!   same release ordered again downloads whole, checks and swaps.
//! - **Mid-verify**: the release is downloaded and checked, and its binary's
//!   self-check hangs. The cancel stops the self-check (its process gone)
//!   and leaves nothing; a good release ordered after swaps.
//! - **At the commit**: a cancel raced against the end of the drain, swept
//!   from inside the drain to after the swap, its first and last held to
//!   either side of the commit. Each run is one or the other,
//!   whole: called off with nothing swapped and the trust state as it was,
//!   or committed once and swapped whole with the manifest taken. Never a
//!   half-swapped install, never both.

#![cfg(unix)]

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Scratch, write_executable};
use pill_node::update::{self, Begun, Cancelled, Ctx, RestartStrategy};
use pill_proto::fleet::{NodeUpdateState, UpdateOrder, UpdateProgress, UpdateStage};
use pill_release::manifest::{tarball_name, this_arch, this_os};
use pill_release::{Artifact, Manifest, ProtocolRange};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The release an update goes to. The node under test runs the crate's own
/// version (`old`), so this stays above any it will have.
const NEW: &str = "99.2.0";

fn old() -> &'static str {
    update::version()
}

fn script(says: &str, otherwise: &str) -> Vec<u8> {
    format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo '{says}'; exit 0; fi\n{otherwise}\n").into_bytes()
}

fn new_node() -> Vec<u8> {
    script(&format!("pill-node {NEW} (engine test)"), "exit 0")
}

fn good_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![("pill-node", new_node()), ("pill-shim", b"the new shim".to_vec())]
}

struct Release {
    name: String,
    seq: u64,
    tarball: Vec<u8>,
    manifest: String,
}

fn release(version: &str, seq: u64, files: &[(&str, Vec<u8>)]) -> Release {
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
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let manifest = Manifest {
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
    Release { name, seq, tarball, manifest: manifest.render() }
}

fn order(id: &str, release: &Release) -> UpdateOrder {
    let key = pill_release::keys::test::by_name("primary").expect("a test key");
    UpdateOrder {
        id: id.into(),
        version: NEW.into(),
        manifest: release.manifest.clone(),
        signatures: vec![pill_release::sshsig::sign_ed25519(&key, release.manifest.as_bytes(), pill_release::MANIFEST_NAMESPACE)],
        artifact: release.name.clone(),
        artifact_url: path(release),
        allow_downgrade: false,
    }
}

/// Where the relay serves a release: by its seq too, as two releases of
/// the same version share their artifact's name.
fn path(release: &Release) -> String {
    format!("/fleet/artifact/{}/{}", release.seq, release.name)
}

// --- the relay ------------------------------------------------------------------

/// A stand-in for the hub's relay: `GET <path>` with the node's key gets
/// the release; its first `stall_first` answers send the head and half the
/// bytes, then hold the line open, saying nothing more.
struct Relay {
    port: u16,
    asked: Arc<AtomicUsize>,
}

async fn start_relay(files: HashMap<String, Vec<u8>>, stall_first: usize) -> Relay {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(AtomicUsize::new(0));
    let (files, count) = (Arc::new(files), asked.clone());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (files, count) = (files.clone(), count.clone());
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
                let authorized = head.lines().any(|line| line.split_once(':').is_some_and(|(name, value)| name.eq_ignore_ascii_case("authorization") && value.trim() == "Pill-Node nod_test the-node-key"));
                let Some(bytes) = files.get(&asked).filter(|_| authorized) else {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    return;
                };
                let n = count.fetch_add(1, Ordering::SeqCst);
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
                let _ = stream.write_all(reply.as_bytes()).await;
                if n < stall_first {
                    let _ = stream.write_all(&bytes[..bytes.len() / 2]).await;
                    let _ = stream.flush().await;
                    // Held, never finished: the node's fetch waits on it.
                    tokio::time::sleep(Duration::from_secs(600)).await;
                    return;
                }
                let _ = stream.write_all(bytes).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Relay { port, asked }
}

async fn relay_of(releases: &[&Release], stall_first: usize) -> Relay {
    start_relay(releases.iter().map(|r| (path(r), r.tarball.clone())).collect(), stall_first).await
}

// --- an install folder -------------------------------------------------------------

struct Install {
    _scratch: Scratch,
    dir: PathBuf,
    data: PathBuf,
}

impl Install {
    fn new(name: &str) -> Install {
        let scratch = Scratch::new(name);
        let dir = scratch.dir.join("bin");
        let data = scratch.dir.join("data");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let install = Install { _scratch: scratch, dir, data };
        install.put("pill-node", &script(&format!("pill-node {}", old()), "exit 0"));
        install.put("pill-shim", b"the old shim");
        install
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        let path = self.dir.join(name);
        write_executable(&path, bytes);
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir.join(name)).ok()
    }

    fn ctx(&self, relay: &Relay) -> Ctx {
        let exe = self.dir.join("pill-node");
        Ctx {
            data: self.data.clone(),
            exe: exe.clone(),
            version: old().into(),
            channel: "stable".into(),
            hub: format!("ws://127.0.0.1:{}/node", relay.port),
            node: "nod_test".into(),
            key: "the-node-key".into(),
            sandbox: false,
            argv: vec![exe.into_os_string(), "run".into()],
            secrets: Vec::new(),
            restart: RestartStrategy::ExecInPlace,
            codesign: None,
            slsa: pill_release::slsa::Mode::Enforce,
        }
    }

    /// The manifest seq the trust state holds for the channel: the seeded
    /// one until an update commits to its swap.
    fn trusted_seq(&self) -> Option<u64> {
        let trust: pill_release::TrustState = serde_json::from_slice(&std::fs::read(self.data.join(update::TRUST_FILE)).unwrap()).unwrap();
        (trust != pill_release::keys::test::seeded_trust()).then(|| trust.seen["stable"].seq)
    }

    fn staging(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".pill-staging"))).collect()
    }

    /// How many bytes of `release` the staging folder holds now.
    fn downloaded(&self, release: &Release) -> u64 {
        self.staging().iter().filter_map(|dir| std::fs::metadata(dir.join(&release.name)).ok()).map(|m| m.len()).max().unwrap_or(0)
    }

    /// Called off whole: nothing swapped, staged, pending or trusted.
    fn as_it_was(&self, before: &[u8]) {
        assert!(self.staging().is_empty(), "something staged is left: {:?}", self.staging());
        assert_eq!(self.read("pill-node").unwrap(), before, "the node's binary changed");
        assert_eq!(self.read("pill-shim").unwrap(), b"the old shim");
        assert!(self.read("pill-node.prev").is_none() && self.read("pill-shim.prev").is_none(), "something was swapped");
        assert!(update::read_pending(&self.data).is_none(), "a swap is pending");
        assert_eq!(self.trusted_seq(), None, "the manifest was taken into the trust state");
    }

    /// Committed whole: every binary of the release in place, the old ones
    /// beside them, the swap pending its trial and the manifest taken.
    fn swapped_whole(&self, before: &[u8], seq: u64) {
        assert_eq!(self.read("pill-node").unwrap(), new_node(), "the new node is not in place");
        assert_eq!(self.read("pill-shim").unwrap(), b"the new shim", "half swapped: the shim is not the release's");
        assert_eq!(self.read("pill-node.prev").unwrap(), before);
        assert_eq!(self.read("pill-shim.prev").unwrap(), b"the old shim");
        assert!(update::read_pending(&self.data).is_some(), "no swap pending its trial");
        assert_eq!(self.trusted_seq(), Some(seq), "the manifest was not taken");
        assert!(self.staging().is_empty(), "the staging folder is left: {:?}", self.staging());
    }
}

// --- running one -------------------------------------------------------------------

type Said = Vec<(NodeUpdateState, Option<update::Failure>)>;

/// One update at a time: the node holds one update under way, process-wide.
async fn serial() -> tokio::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    ONE.get_or_init(|| tokio::sync::Mutex::new(())).lock().await
}

fn states(said: &Said) -> Vec<NodeUpdateState> {
    said.iter().map(|(state, _)| *state).collect()
}

/// The state said each time it changed.
fn changes(said: &Said) -> Vec<NodeUpdateState> {
    let mut out: Vec<NodeUpdateState> = Vec::new();
    for state in states(said) {
        if out.last() != Some(&state) {
            out.push(state);
        }
    }
    out
}

fn started(id: &str) -> update::Cancel {
    match update::begin(id) {
        Begun::Started(cancel) => cancel,
        other => panic!("{id} was not started: {other:?}"),
    }
}

/// Lets go of the order under way however the test ends, so a failure in
/// one never leaves the next test's order refused as busy.
struct Ends(String);

impl Drop for Ends {
    fn drop(&mut self) {
        update::end(&self.0);
    }
}

/// An order run to its end with nothing calling it off: it must swap.
async fn run_through(ctx: &Ctx, order: &UpdateOrder) -> Said {
    let cancel = started(&order.id);
    let _ends = Ends(order.id.clone());
    let said = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| said.lock().unwrap().push((state, failure.cloned()));
    let plan = tokio::time::timeout(Duration::from_secs(60), update::run_cancellable(ctx, order, &report, async {}, &cancel)).await.expect("the update ends");
    update::end(&order.id);
    let said = said.into_inner().unwrap();
    assert!(plan.is_some(), "not swapped: {said:?}");
    assert_eq!(changes(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{said:?}");
    said
}

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A process that ended and waits to be reaped is gone too.
fn alive(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z') && !rest.starts_with('X')),
        // SAFETY: signal 0 only asks whether the process exists.
        Err(_) => !Path::new("/proc/self").exists() && unsafe { libc::kill(pid, 0) } == 0,
    }
}

// --- the tests -------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_mid_download_leaves_no_partial_release_and_the_order_again_swaps() {
    let _one = serial().await;
    let rel = release(NEW, 21, &good_files());
    let install = Install::new("cancel-resume-download");
    let relay = relay_of(&[&rel], 1).await;
    let ctx = install.ctx(&relay);
    let before = install.read("pill-node").unwrap();

    let first = order("cr-download", &rel);
    let cancel = started(&first.id);
    let _ends = Ends(first.id.clone());
    let said: Mutex<Said> = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| said.lock().unwrap().push((state, failure.cloned()));
    let half = rel.tarball.len() as u64 / 2;
    let canceller = async {
        until("half the release on disk", || install.downloaded(&rel) >= half).await;
        assert!(install.downloaded(&rel) < rel.tarball.len() as u64, "the relay sent it all");
        assert_eq!(states(&said.lock().unwrap()), [NodeUpdateState::Staging]);
        assert_eq!(update::cancel(&first.id), Cancelled::Stopped, "mid-download: called off");
    };
    let (plan, ()) = tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(update::run_cancellable(&ctx, &first, &report, std::future::pending::<()>(), &cancel), canceller) })
        .await
        .expect("the cancel stops the held fetch");
    update::end(&first.id);
    let said = said.into_inner().unwrap();
    assert!(plan.is_none(), "nothing to restart on");
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Current], "{said:?}");
    assert!(said.iter().all(|(_, failure)| failure.is_none()), "a cancel is no failure: {said:?}");
    install.as_it_was(&before);
    // The hub's word of the abort was lost and it asks again: the node,
    // with nothing under way, says `current` under that id.
    let reply = update::cancel_reply(&first.id).expect("with nothing under way, a cancel is answered");
    assert_eq!((reply.id.as_str(), reply.state), ("cr-download", NodeUpdateState::Current));

    // Ordered again: the release downloads whole this time, checks, swaps.
    let again = order("cr-download-again", &rel);
    run_through(&ctx, &again).await;
    install.swapped_whole(&before, 21);
    assert_eq!(relay.asked.load(Ordering::SeqCst), 2, "fetched once each time");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_mid_verify_stops_the_self_check_leaves_nothing_and_a_later_order_swaps() {
    let _one = serial().await;
    let install = Install::new("cancel-resume-verify");
    let mark = install.dir.parent().unwrap().join("self-check.pid");
    // Downloaded and checked whole; its self-check never ends.
    let hangs = format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo $$ > '{}'; exec sleep 600; fi\nexit 0\n", mark.display());
    let hung = release(NEW, 22, &[("pill-node", hangs.into_bytes()), ("pill-shim", b"the new shim".to_vec())]);
    let good = release(NEW, 23, &good_files());
    let relay = relay_of(&[&hung, &good], 0).await;
    let ctx = install.ctx(&relay);
    let before = install.read("pill-node").unwrap();

    let first = order("cr-verify", &hung);
    let cancel = started(&first.id);
    let _ends = Ends(first.id.clone());
    let said: Mutex<Said> = Mutex::new(Vec::new());
    let report = |state: NodeUpdateState, failure: Option<&update::Failure>| said.lock().unwrap().push((state, failure.cloned()));
    let stages: Mutex<Vec<UpdateStage>> = Mutex::new(Vec::new());
    let progress = |_: NodeUpdateState, p: &UpdateProgress| {
        if let Some(stage) = p.stage {
            stages.lock().unwrap().push(stage);
        }
    };
    let pid = Mutex::new(0i32);
    let canceller = async {
        until("the self-check to be under way", || std::fs::read_to_string(&mark).ok().and_then(|p| p.trim().parse::<i32>().ok()).is_some_and(|p| p > 0)).await;
        *pid.lock().unwrap() = std::fs::read_to_string(&mark).unwrap().trim().parse().unwrap();
        assert_eq!(stages.lock().unwrap().last(), Some(&UpdateStage::Verifying), "{:?}", stages.lock().unwrap());
        assert_eq!(states(&said.lock().unwrap()), [NodeUpdateState::Staging]);
        assert_eq!(update::cancel(&first.id), Cancelled::Stopped, "mid-verify: called off");
    };
    let (plan, ()) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(update::run_cancellable_saying(&ctx, &first, &report, &progress, std::future::pending::<()>(), &cancel), canceller)
    })
    .await
    .expect("the cancel stops the hung self-check");
    update::end(&first.id);
    let said = said.into_inner().unwrap();
    assert!(plan.is_none());
    assert_eq!(states(&said), [NodeUpdateState::Staging, NodeUpdateState::Current], "{said:?}");
    assert!(said.iter().all(|(_, failure)| failure.is_none()), "{said:?}");
    let pid = *pid.lock().unwrap();
    until("the self-check's process to end", || !alive(pid)).await;
    install.as_it_was(&before);

    // A later order of a release that checks: swapped whole.
    let later = order("cr-verify-later", &good);
    run_through(&ctx, &later).await;
    install.swapped_whole(&before, 23);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_racing_the_commit_is_either_called_off_whole_or_swapped_whole() {
    let _one = serial().await;
    const DRAIN: Duration = Duration::from_millis(200);
    // From inside the drain to well after the swap, through its end: raced,
    // so which side of the commit each lands on is the machine's to say. The
    // two sides themselves are not left to it: before them all, a drain that
    // lasts until the cancel is answered, and after them, a cancel that waits
    // until the update has ended.
    let raced = (0..12u64).map(|i| Race::After(Duration::from_millis(i * 36)));
    let races: Vec<Race> = std::iter::once(Race::InTheDrain).chain(raced).chain([Race::PastTheCommit]).collect();
    let mut outcomes = Vec::new();
    for (n, race) in races.iter().copied().enumerate() {
        let seq = 30 + n as u64;
        let rel = release(NEW, seq, &good_files());
        let install = Install::new(&format!("cancel-resume-commit-{n}"));
        let relay = relay_of(&[&rel], 0).await;
        let ctx = install.ctx(&relay);
        let before = install.read("pill-node").unwrap();
        let id = format!("cr-commit-{n}");
        let the_order = order(&id, &rel);
        let cancel = started(&id);
        let _ends = Ends(id.clone());
        let said: Mutex<Said> = Mutex::new(Vec::new());
        let answer: Arc<Mutex<Option<Cancelled>>> = Arc::new(Mutex::new(None));
        let (answered, ended) = (Arc::new(tokio::sync::Notify::new()), Arc::new(std::sync::Barrier::new(2)));
        let canceller: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);
        let report = |state: NodeUpdateState, failure: Option<&update::Failure>| {
            said.lock().unwrap().push((state, failure.cloned()));
            // As the drain begins, a cancel by `race`, from another thread,
            // as the line's reader would call it.
            let mut canceller = canceller.lock().unwrap();
            if state == NodeUpdateState::Draining && canceller.is_none() {
                let (id, answer, answered, ended) = (id.clone(), answer.clone(), answered.clone(), ended.clone());
                *canceller = Some(std::thread::spawn(move || {
                    match race {
                        Race::InTheDrain => {}
                        Race::After(delay) => std::thread::sleep(delay),
                        Race::PastTheCommit => {
                            ended.wait();
                        }
                    }
                    *answer.lock().unwrap() = Some(update::cancel(&id));
                    answered.notify_one();
                }));
            }
        };
        // The drain's time runs from when it is waited for: a sleep made here
        // would run while the release is fetched and checked, and on a busy
        // machine be over before the drain began.
        let drain = async {
            match race {
                Race::InTheDrain => answered.notified().await,
                _ => tokio::time::sleep(DRAIN).await,
            }
        };
        let plan = tokio::time::timeout(Duration::from_secs(60), update::run_cancellable(&ctx, &the_order, &report, drain, &cancel)).await.expect("the update ends");
        // Looked for before it is waited for: an update that failed before its
        // drain made none, and nothing else would come to `ended`.
        let canceller = canceller.lock().unwrap().take();
        let canceller = canceller.unwrap_or_else(|| panic!("{race:?}: the drain never began: {:?}", said.lock().unwrap()));
        if race == Race::PastTheCommit {
            ended.wait();
        }
        canceller.join().unwrap();
        update::end(&id);
        let said = said.into_inner().unwrap();
        let answer = answer.lock().unwrap().expect("the cancel was made");
        match answer {
            Cancelled::Stopped => {
                assert!(plan.is_none(), "{race:?}: called off, yet a restart: {said:?}");
                assert_eq!(changes(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Current], "{race:?}: {said:?}");
                assert!(!cancel.is_committed());
                install.as_it_was(&before);
            }
            Cancelled::Committed => {
                assert!(plan.is_some(), "{race:?}: committed, yet nothing to restart on: {said:?}");
                assert_eq!(changes(&said), [NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping], "{race:?}: {said:?}");
                assert!(!cancel.is_cancelled());
                install.swapped_whole(&before, seq);
            }
            other => panic!("{race:?}: the cancel found {other:?} with the order under way"),
        }
        assert!(said.iter().all(|(_, failure)| failure.is_none()), "{race:?}: {said:?}");
        assert!(!update::draining() && update::active_order().is_none());
        outcomes.push((race, answer));
    }
    // Both sides of the commit are reached, each by the one held to it.
    assert_eq!(outcomes.first(), Some(&(Race::InTheDrain, Cancelled::Stopped)), "{outcomes:?}");
    assert_eq!(outcomes.last(), Some(&(Race::PastTheCommit, Cancelled::Committed)), "{outcomes:?}");
}

/// When a cancel comes, of the drain it is raced against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Race {
    /// While it lasts, for certain: the drain ends once it is answered.
    InTheDrain,
    /// So long after it began.
    After(Duration),
    /// Once the update has ended, and before its order is let go of.
    PastTheCommit,
}
