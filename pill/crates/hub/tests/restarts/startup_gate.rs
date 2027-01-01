//! The hub's start lets nodes in last: every part before it is healthy
//! (the feed, what it finds of its machine, the channels, what it runs by
//! itself) is done first, each said on the watchdog's status pipe, and the
//! nodes' port, held from early on, is listened on only in `binding:nodes`,
//! right before the local node and the socket (`binding:local_node`,
//! `binding:socket`), then `healthy`. A copy a move left turns every node
//! away from the moment that port is listened on. A part past its bound
//! (`PILL_HUB_STARTUP_PLACES_TIMEOUT_MS`,
//! `PILL_HUB_STARTUP_PLUGINS_INSTALL_TIMEOUT_MS`,
//! `PILL_HUB_STARTUP_CHANNELS_TIMEOUT_MS`) never holds the start: a channel
//! still starting then is started once, in the background, and kept (and
//! backfilled) only after. Channels start beside each other, each within
//! its own wait (`PILL_HUB_STARTUP_CHANNEL_START_TIMEOUT_MS`): one whose
//! plugin hangs holds only itself. While it starts, `/healthz` says the
//! part it is in and for how long.
//!
//! Run with `cargo test -p pill-hub --test restarts startup_gate::`.
//!
//! Unix only: it reads the hub's status pipe by its file descriptor, and its stand-ins are `/bin/sh` scripts and a FIFO.
#![cfg(unix)]

use crate::common;

use std::io::{BufRead, BufReader};
use std::os::fd::FromRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_proto::wire::{Carries, Hello, HubFrame, NodeFrame, WIRE_VERSION};
use pill_proto::{IdGen, NodeId};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(15);

/// Each test here starts a hub with a status pipe of its own; one at a
/// time, so no other hub's child holds a pipe open.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The lines a hub writes on its status pipe, as they come.
#[derive(Clone, Default)]
struct Said(Arc<Mutex<Vec<Value>>>);

impl Said {
    /// The phases said so far, beats and ticks left out:
    /// `booting:<part>`, `binding:<part>`, `healthy`.
    fn phases(&self) -> Vec<String> {
        let lines = self.0.lock().unwrap();
        lines
            .iter()
            .filter(|line| line.get("kind").is_none())
            .filter_map(|line| {
                let phase = line["phase"].as_str()?;
                Some(match line["part"].as_str() {
                    Some(part) => format!("{phase}:{part}"),
                    None => phase.to_owned(),
                })
            })
            .collect()
    }

    fn has(&self, phase: &str) -> bool {
        self.phases().iter().any(|said| said == phase)
    }

    /// Every line said so far, ticks and beats with them.
    fn lines(&self) -> Vec<Value> {
        self.0.lock().unwrap().clone()
    }
}

/// A pipe for the hub's status lines: the write end handed to the hub
/// (open across exec), the read end read here into `Said`.
fn status_pipe() -> (i32, Said) {
    let mut fds = [0i32; 2];
    // SAFETY: a plain pipe into an array of two.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0, "a pipe");
    let (read, write) = (fds[0], fds[1]);
    // SAFETY: fcntl on the read end this test owns; the hub never gets it.
    unsafe {
        libc::fcntl(read, libc::F_SETFD, libc::fcntl(read, libc::F_GETFD) | libc::FD_CLOEXEC);
    }
    let said = Said::default();
    let into = said.clone();
    std::thread::spawn(move || {
        // SAFETY: the read end, owned by this thread alone from here.
        let file = unsafe { std::fs::File::from_raw_fd(read) };
        for line in BufReader::new(file).lines() {
            let Ok(line) = line else { break };
            if let Ok(value) = serde_json::from_str::<Value>(&line) {
                into.0.lock().unwrap().push(value);
            }
        }
    });
    (write, said)
}

/// `pill-hub run` on `data`, nodes on `port`, its status said on `status`
/// (closed here once the hub has it), with `env` added.
fn run_hub(data: &Path, port: u16, status: i32, log: &Path, env: &[(&str, String)]) -> Running {
    let out = std::fs::OpenOptions::new().create(true).append(true).open(log).expect("the hub's log");
    let mut command = Command::new(env!("CARGO_BIN_EXE_pill-hub"));
    for (name, _) in std::env::vars() {
        if name.starts_with("PILL_") {
            command.env_remove(name);
        }
    }
    // A lowered stack is for this test's threads, not the hub's; `env`,
    // added after, still wins.
    command.env_remove("RUST_MIN_STACK");
    let child = command
        .arg("run")
        .env("PILL_HUB_DATA", data)
        .env("PILL_HUB_NODES", format!("127.0.0.1:{port}"))
        .env("PILL_HUB_GATEWAY", "off")
        .env("PILL_HUB_HARNESSES", "off")
        .env("PILL_HUB_SANDBOX_BESIDE", "off")
        .env("PILL_HUB_RELEASE_CHECK_MS", "0")
        .env("PILL_HUB_INTEGRATION_RECONCILE", "off")
        .env("PILL_HUB_LOCAL_NODE", "off")
        .env("PILL_HUB_STATUS_FD", status.to_string())
        .envs(env.iter().map(|(name, value)| (*name, value.as_str())))
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .expect("the hub starts");
    // SAFETY: the write end this test made; the hub holds its own copy.
    unsafe { libc::close(status) };
    Running(child)
}

/// A hub this file started: stopped when dropped, a failed test too.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        stop(&mut self.0);
    }
}

fn stop(child: &mut Child) {
    // SAFETY: a plain signal to a child of this process.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn init(data: &Path) {
    let (ok, out, err) = HubProcess::run_program(&["init", "--workspace", "A workspace", "--owner", "Its owner", "--timezone=UTC", "--data", data.to_str().unwrap()]);
    assert!(ok, "init: {out}\n{err}");
}

/// A workspace a person makes reads its clock times where its hub is; one
/// told a zone starts on it, and one the database lacks makes nothing.
#[test]
fn init_starts_on_this_machines_time_zone_unless_told_another() {
    let scratch = Scratch::new("init-timezone");
    use pill_record::SqliteStore;
    let zone_of = |data: &Path| SqliteStore::open(data.join("record.db")).unwrap().all::<pill_proto::Workspace>().unwrap().remove(0).timezone;
    let made = |name: &str, zone: Option<&str>| {
        let data = scratch.dir.join(name);
        let mut args = vec!["init", "--workspace", "A workspace", "--owner", "Its owner", "--data", data.to_str().unwrap()];
        args.extend(zone.iter().flat_map(|zone| ["--timezone", zone]));
        let (ok, out, err) = HubProcess::run_program(&args);
        (ok, format!("{out}{err}"), data.clone())
    };
    let (ok, said, data) = made("left-out", None);
    assert!(ok, "{said}");
    assert_eq!(zone_of(&data), "auto");
    let (ok, said, data) = made("told", Some("Asia/Dubai"));
    assert!(ok, "{said}");
    assert_eq!(zone_of(&data), "Asia/Dubai");
    let (ok, said, data) = made("unknown", Some("Mars/Olympus"));
    assert!(!ok && said.contains("Mars/Olympus"), "{said}");
    assert!(!data.exists(), "nothing made: neither its folder nor a record.db");
    // Into a folder there already, no record is left behind.
    std::fs::create_dir_all(scratch.dir.join("there")).unwrap();
    let (ok, _, data) = made("there", Some("Mars/Olympus"));
    assert!(!ok && std::fs::read_dir(&data).unwrap().next().is_none(), "the folder is as it was");
}

/// A workspace made where a failed update lost the one before it says so,
/// with where that one is kept, and is made all the same.
#[test]
fn init_over_a_lost_record_names_the_snapshot_kept() {
    let scratch = Scratch::new("init-left");
    let data = scratch.dir.join("lost");
    let kept = data.join("backups/pre-0.2.0");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::create_dir_all(data.join("upgrade")).unwrap();
    let last = json!({ "result": "rolled_back", "to": "0.2.0", "problems": ["the databases: No space left on device (os error 28)"], "snapshots": [kept] });
    std::fs::write(data.join("upgrade/last.json"), last.to_string()).unwrap();
    let run = |data: &Path| HubProcess::run_program(&["init", "--workspace", "A workspace", "--owner", "Its owner", "--data", data.to_str().unwrap()]);
    let (ok, out, err) = run(&data);
    assert!(ok && data.join("record.db").exists(), "{out}{err}");
    let said: Value = serde_json::from_str(out.trim()).unwrap();
    let warning = said["warning"].as_str().unwrap();
    assert!(warning.contains("a new, empty one") && warning.contains(&format!("are in {}: copy them somewhere safe", kept.display())), "{warning}");
    assert!(err.contains(warning), "{err}");
    // One where nothing was lost says nothing.
    let (ok, out, err) = run(&scratch.dir.join("new"));
    assert!(ok && !out.contains("warning") && !err.contains("warning"), "{out}{err}");
}

fn port_open(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(200)).is_ok()
}

fn log_of(log: &Path) -> String {
    std::fs::read_to_string(log).unwrap_or_default()
}

/// The order a start says its parts in: every part before nodes are let in
/// is said, in order, and the nodes' port, the local node and the socket
/// are bound right before `healthy`, nothing else between.
fn assert_ordered(phases: &[String]) {
    let at = |phase: &str| phases.iter().position(|said| said == phase).unwrap_or_else(|| panic!("{phase} was never said: {phases:?}"));
    let order = [
        "booting:keys",
        "booting:gateway",
        "booting:sweeps",
        "booting:setup",
        "booting:review_pairing",
        "booting:clients_feed",
        "booting:places",
        "booting:channels_install",
        "booting:channels_start",
        "booting:services",
        "binding:nodes",
        "binding:local_node",
        "binding:socket",
        "healthy",
    ];
    let places: Vec<usize> = order.iter().map(|phase| at(phase)).collect();
    assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "said out of order: {phases:?}");
    assert_eq!(&phases[at("binding:nodes")..=at("healthy")], ["binding:nodes", "binding:local_node", "binding:socket", "healthy"], "nothing else is said between binding and healthy: {phases:?}");
    assert_eq!(phases.iter().filter(|said| said.starts_with("binding")).count(), 3, "{phases:?}");
}

/// A `tailscale` first on a PATH that says it was asked (the file it
/// touches), then answers nothing: the hub's ask gives up on it after its
/// own 3 s. The PATH to give the hub, and the file.
fn fake_tailscale(dir: &Path) -> (String, PathBuf) {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let asked = dir.join("tailscale-asked");
    let fake = bin.join("tailscale");
    std::fs::write(&fake, format!("#!/bin/sh\ntouch '{}'\nexec sleep 30\n", asked.display())).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    (format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()), asked)
}

/// While the hub is held finding Tailscale (a `tailscale` that answers
/// nothing, as one that hangs), it has said each part up to it, its feed is
/// up, and nodes are not let in: no `nodes.addr`, nothing on their port,
/// no `binding`. The port is the hub's all the same: no one else can bind
/// it. Once it is past, the port is listened on in `binding`, right before
/// `healthy`.
#[test]
fn nodes_are_let_in_only_after_every_part_before_healthy() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-order");
    let data = scratch.dir.join("hub");
    init(&data);

    let (path, asked) = fake_tailscale(&scratch.dir);

    let port = free_port();
    let log = scratch.dir.join("hub.log");
    let (status, said) = status_pipe();
    let hub = run_hub(&data, port, status, &log, &[("PATH", path), ("PILL_HUB_CLIENTS", "127.0.0.1:0".into())]);

    // Held in `places`: everything before it is done, nodes are not in.
    wait("the hub to ask tailscale", SOON, || asked.exists().then_some(()));
    let held = Instant::now();
    let nodes_file = data.join(pill_hub::NODES_ADDRESS_FILE).exists();
    let open = port_open(port);
    let taken = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap().bind(&std::net::SocketAddr::from(([127, 0, 0, 1], port)).into());
    let clients_file = data.join(pill_hub::CLIENTS_ADDRESS_FILE).exists();
    let so_far = said.phases();
    // Looked at well inside the hub's 3 s on that ask, so it was still held.
    assert!(held.elapsed() < Duration::from_millis(2500), "looked too late to know the hub was still held: {:?}", held.elapsed());
    assert!(!nodes_file, "nodes.addr is written only in binding: {so_far:?}");
    assert!(!open, "nothing listens where nodes dial before binding: {so_far:?}");
    assert_eq!(taken.expect_err("the port is held until then").kind(), std::io::ErrorKind::AddrInUse, "{so_far:?}");
    assert!(clients_file, "the feed is up before nodes are let in");
    assert!(!so_far.iter().any(|said| said.starts_with("binding") || said == "healthy"), "{so_far:?}");
    assert!(so_far.iter().any(|said| said == "booting:clients_feed"), "{so_far:?}");

    // Past it: bound in binding, then healthy at once.
    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    let phases = said.phases();
    assert_ordered(&phases);
    let written = std::fs::read_to_string(data.join(pill_hub::NODES_ADDRESS_FILE)).expect("nodes.addr once healthy");
    assert_eq!(written.trim(), format!("127.0.0.1:{port}"));
    assert!(port_open(port), "nodes are let in once healthy");
    assert!(!log_of(&log).contains("took longer than"), "a held ask under the bound never trips it: {}", log_of(&log));
    drop(hub);
}

/// What a hub that stopped midway leaves in `data` of a transfer: a key's
/// folder just made, and a file from hours ago.
fn leave_a_transfer(data: &Path) -> [PathBuf; 2] {
    let (key, old) = (data.join("git-handoffs/cache/prj_a/.pill-askpass-left/key"), data.join("git-handoffs/tmp/fetch-left"));
    for file in [&key, &old] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "x").unwrap();
    }
    std::fs::File::options().write(true).open(&old).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3 * 60 * 60)).unwrap();
    [key, old]
}

/// What a hub that stopped left of a transfer, however new, is gone well
/// before the parts of a start in which one may begin; what a transfer makes
/// from then on is never taken for it.
#[test]
fn what_the_last_hub_left_of_a_transfer_goes_before_one_may_begin() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-left");
    let data = scratch.dir.join("hub");
    init(&data);
    let left = leave_a_transfer(&data);
    let (path, asked) = fake_tailscale(&scratch.dir);
    let (status, said) = status_pipe();
    let hub = run_hub(&data, free_port(), status, &scratch.dir.join("hub.log"), &[("PATH", path), ("PILL_HUB_CLIENTS", "127.0.0.1:0".into())]);

    // Held in `places`: the feed is up, so a screen may have asked for one.
    wait("the hub to ask tailscale", SOON, || asked.exists().then_some(()));
    assert!(!left.iter().any(|file| file.exists()), "gone by then");
    let begun = data.join("git-handoffs/cache/prj_a/.pill-askpass-begun/key");
    std::fs::create_dir_all(begun.parent().unwrap()).unwrap();
    std::fs::write(&begun, "x").unwrap();
    assert!(!said.has("healthy"), "looked while it was held");
    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    std::thread::sleep(Duration::from_millis(300));
    assert!(begun.exists(), "one begun meanwhile keeps its key");
    drop(hub);
}

/// Finding Tailscale past its bound (300 ms here, 30 s shipped) never holds
/// the start: said in the log, and the hub is healthy while the ask that
/// holds it is still going.
#[test]
fn finding_the_machine_past_its_bound_never_holds_the_start() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-places-bound");
    let data = scratch.dir.join("hub");
    init(&data);
    let (path, asked) = fake_tailscale(&scratch.dir);

    let port = free_port();
    let log = scratch.dir.join("hub.log");
    let (status, said) = status_pipe();
    let hub = run_hub(&data, port, status, &log, &[("PATH", path), ("PILL_HUB_STARTUP_PLACES_TIMEOUT_MS", "300".into())]);

    wait("the hub to ask tailscale", SOON, || asked.exists().then_some(()));
    let held = Instant::now();
    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    // Healthy well inside the hub's own 3 s on that ask: it did not wait.
    assert!(held.elapsed() < Duration::from_millis(2500), "the start waited for tailscale: {:?}", held.elapsed());
    assert_ordered(&said.phases());
    assert!(log_of(&log).contains("finding this machine and Tailscale took longer than 300ms"), "{}", log_of(&log));
    assert!(port_open(port), "nodes are let in once healthy");
    drop(hub);
}

/// The legacy webhook fixture
/// (`crates/plugin/tests/fixtures/webhook-channel`), copied: it backfills, and it notes each
/// `configure` and `backfill` it is asked, with its process id and the
/// time, in its own folder ([`notes_of`]). While `stall` exists, its
/// `configure` takes 4 s.
fn slow_plugin(dir: &Path, stall: &Path) -> PathBuf {
    channel_plugin(dir, "slow-channel", None, stall, 4_000)
}

/// Where the plugin of the channel `line` notes what it does: its own folder
/// in the hub's `data`, the one place it writes.
fn notes_of(data: &Path, line: &str) -> PathBuf {
    use sha2::Digest;
    let safe: String = line.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let digest = pill_plugin::hex(&sha2::Sha256::digest(line.as_bytes()));
    data.join("channels").join(format!("{safe}-{}", &digest[..8])).join("plugin-notes")
}

/// The legacy webhook fixture, copied into `dir/folder` (as `id`, when
/// given): as [`slow_plugin`], with its `configure` taking `stall_ms` while
/// `stall` exists, and noting a `beat` a few times a second until it is
/// done (or its process is gone).
fn channel_plugin(dir: &Path, folder: &str, id: Option<&str>, stall: &Path, stall_ms: u64) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let to = dir.join(folder);
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(from.join("icon.svg"), to.join("icon.svg")).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    for field in manifest["auth"].as_array_mut().unwrap() {
        if field["kind"] == "webhook_secret" {
            field["verify"] = json!({ "header": "x-secret", "scheme": "equals" });
        }
    }
    manifest["capabilities"]["backfill"] = json!(true);
    manifest["permissions"]["files"] = json!([stall]);
    if let Some(id) = id {
        manifest["id"] = json!(id);
    }
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();

    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let header = r#"import { appendFileSync, existsSync } from "node:fs";
const STALL = @STALL@;
const note = (what) => appendFileSync(`${config.data_dir}/plugin-notes`, `${what} ${process.pid} ${Date.now()}\n`);
"#
    .replace("@STALL@", &serde_json::to_string(&stall.display().to_string()).unwrap());
    let configure = "  async configure(params) {\n    config = params;\n";
    let stalled = r#"    if (!params.check_only) {
      if (existsSync(STALL)) {
        note("stalled");
        const beating = setInterval(() => note("beat"), 50);
        await new Promise((done) => setTimeout(done, @STALL_MS@));
        clearInterval(beating);
      }
      note("configured");
    }
"#
    .replace("@STALL_MS@", &stall_ms.to_string());
    let stop = "  async stop() {\n";
    let backfill = r#"  async backfill({ since }) {
    note("backfill");
    return { received: [] };
  },

"#;
    assert!(main.contains(configure) && main.contains(stop), "the fixture's handlers moved: change this test with them");
    let main = format!("{header}{}", main.replacen(configure, &format!("{configure}{stalled}"), 1).replacen(stop, &format!("{backfill}{stop}"), 1));
    std::fs::write(to.join("main.mjs"), main).unwrap();
    to
}

/// `body` posted once to `Slow line`'s webhook address with its secret: the
/// answer's status and head. `None` when the listener could not be reached,
/// or gave no answer.
fn post_hook(address: &str, body: &str) -> Option<(u16, String)> {
    let mut stream = std::net::TcpStream::connect(address.trim()).ok()?;
    stream.set_read_timeout(Some(QUICK)).ok()?;
    let request = format!(
        "POST /hooks/Slow%20line HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nx-secret: a-webhook-secret\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        address.trim(),
        body.len()
    );
    std::io::Write::write_all(&mut stream, request.as_bytes()).ok()?;
    let mut answer = String::new();
    let _ = std::io::Read::read_to_string(&mut stream, &mut answer);
    let status = answer.split_whitespace().nth(1)?.parse().ok()?;
    let head = answer.split_once("\r\n\r\n").map_or(answer.as_str(), |(head, _)| head).to_ascii_lowercase();
    Some((status, head))
}

/// What the plugin noted: (what, process id, when), in order.
fn plugin_notes(notes: &Path) -> Vec<(String, String, i64)> {
    std::fs::read_to_string(notes)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            Some((parts.next()?.to_owned(), parts.next()?.to_owned(), parts.next()?.parse().ok()?))
        })
        .collect()
}

/// A channel whose plugin is slow to start (4 s, past a 500 ms bound here,
/// 45 s shipped) never holds the start: said in the log, and the hub is
/// healthy while it still starts. It is started once, in the background,
/// and only then kept: the keeping's backfill at start asks it what it
/// missed while the hub was down, which it would never be asked (until the
/// next backfill, minutes on) were it kept while it was still starting.
/// Needs `node`, as the channels' tests do.
#[test]
fn a_channel_slow_to_start_starts_once_after_healthy_and_is_then_kept_and_backfilled() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-channels-bound");
    let stall = scratch.dir.join("stall");
    let hooks = [("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_LOCAL_NODE", "off")];
    let mut old = HubProcess::start(&scratch.dir, &hooks);
    let mut client = old.client();
    client.get("secret", json!({ "name": "slow/token", "value": "a-token" }));
    client.get("secret", json!({ "name": "slow/webhook", "value": "a-webhook-secret" }));
    let notes = notes_of(&old.data, "Slow line");
    let dir = slow_plugin(&scratch.dir, &stall);
    let install = pill_hub::channels::install_of(&pill_plugin::manifest::Package::open(&dir).unwrap(), pill_proto::PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": "Slow line",
            "plugin": "dev.example.channel",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@me" },
            "secrets": [{ "name": "token", "secret_ref": "slow/token" }, { "name": "webhook", "secret_ref": "slow/webhook" }]
        }),
    );
    wait("the channel to start", SOON, || plugin_notes(&notes).iter().any(|(what, _, _)| what == "configured").then_some(()));

    // A message in, so the line has something to be backfilled from.
    let address = wait("the webhook listener", SOON, || std::fs::read_to_string(old.data.join(pill_hub::HOOKS_ADDRESS_FILE)).ok());
    let body = json!({ "type": "message", "from": "@me", "text": "Before the restart", "id": "m1" }).to_string();
    // The plugin notes `configured` just before the host has it running, so
    // until then the address says to post again (503), as a provider would.
    let posted = wait("the webhook to be answered by the channel", SOON, || post_hook(&address, &body).map(|(status, _)| status).filter(|status| *status != 503));
    assert_eq!(posted, 200, "the webhook was taken");
    wait("the line's last message in", SOON, || {
        let rows = client.get("rows", json!({ "kind": "channel" }));
        rows.as_array()?.iter().any(|row| row["row"]["name"] == "Slow line" && row["row"]["traffic"]["last_in"].is_i64()).then_some(())
    });
    drop(client);
    old.stop();

    // Started again, the plugin slow to start.
    std::fs::write(&stall, "").unwrap();
    std::fs::remove_file(&notes).unwrap();
    let log = scratch.dir.join("hub-again.log");
    let (status, said) = status_pipe();
    let env: Vec<(&str, String)> = hooks.iter().map(|(name, value)| (*name, (*value).to_owned())).chain([("PILL_HUB_STARTUP_CHANNELS_TIMEOUT_MS", "500".to_owned())]).collect();
    let hub = run_hub(&old.data, old.port, status, &log, &env);
    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    assert_ordered(&said.phases());
    assert!(log_of(&log).contains("the channels took longer than 500ms to start"), "{}", log_of(&log));
    let at_healthy = plugin_notes(&notes);
    assert!(!at_healthy.iter().any(|(what, _, _)| what == "configured" || what == "backfill"), "healthy before the channel started: {at_healthy:?}");
    // The bound may pass before the plugin's process is as far as its
    // `configure`, so its note of that may come after healthy.
    wait("the channel to be starting, held", SOON, || plugin_notes(&notes).iter().any(|(what, _, _)| what == "stalled").then_some(()));
    // Held there, it is in the record and not running: a webhook posted once
    // is told to post again, never that there is no such channel.
    let address = std::fs::read_to_string(old.data.join(pill_hub::HOOKS_ADDRESS_FILE)).unwrap();
    let (status, head) = post_hook(&address, &body).expect("the webhook listener answers while a channel starts");
    let noted = plugin_notes(&notes);
    assert!(!noted.iter().any(|(what, _, _)| what == "configured"), "posted too late to know the channel was still held: {noted:?}");
    assert_eq!(status, 503, "{head}");
    assert!(head.contains("\r\nretry-after: 5"), "{head}");

    // Started, then kept, and asked what it missed.
    wait("the channel to be backfilled", SOON, || plugin_notes(&notes).iter().any(|(what, _, _)| what == "backfill").then_some(()));
    std::thread::sleep(Duration::from_millis(500));
    let noted = plugin_notes(&notes);
    let configured: Vec<&(String, String, i64)> = noted.iter().filter(|(what, _, _)| what == "configured").collect();
    assert_eq!(configured.len(), 1, "started once: {noted:?}");
    let pids: std::collections::BTreeSet<&str> = noted.iter().map(|(_, pid, _)| pid.as_str()).collect();
    assert_eq!(pids.len(), 1, "one process for the line: {noted:?}");
    let backfilled = noted.iter().find(|(what, _, _)| what == "backfill").unwrap();
    assert!(backfilled.2 >= configured[0].2, "backfilled only once started: {noted:?}");
    drop(hub);
}

/// `GET /healthz` on the clients' address: its status and body.
fn healthz(address: &str) -> (u16, Value) {
    let mut stream = std::net::TcpStream::connect(address.trim()).expect("the clients' address");
    stream.set_read_timeout(Some(QUICK)).unwrap();
    std::io::Write::write_all(&mut stream, b"GET /healthz HTTP/1.1\r\nHost: hub\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    let _ = std::io::Read::read_to_string(&mut stream, &mut answer);
    let status = answer.split_whitespace().nth(1).and_then(|code| code.parse().ok()).unwrap_or(0);
    let body = answer.split_once("\r\n\r\n").map(|(_, body)| body).unwrap_or_default();
    (status, serde_json::from_str(body).unwrap_or_else(|err| panic!("{err}: {answer}")))
}

/// While the hub is held in a part of its start (finding Tailscale here),
/// `/healthz` says which part and how long it has been in it, and that
/// time goes on while the part does; once healthy, `ok` with no part.
#[test]
fn healthz_says_the_part_of_the_start_and_how_long_it_has_been_in_it() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-healthz");
    let data = scratch.dir.join("hub");
    init(&data);
    let (path, asked) = fake_tailscale(&scratch.dir);
    let port = free_port();
    let log = scratch.dir.join("hub.log");
    let (status, said) = status_pipe();
    let hub = run_hub(&data, port, status, &log, &[("PATH", path), ("PILL_HUB_CLIENTS", "127.0.0.1:0".into())]);

    wait("the hub to ask tailscale", SOON, || asked.exists().then_some(()));
    let held = Instant::now();
    let address = std::fs::read_to_string(data.join(pill_hub::CLIENTS_ADDRESS_FILE)).expect("the feed is up before places");
    let (code, first) = healthz(&address);
    assert_eq!((code, &first["ok"], first["phase"].as_str(), first["part"].as_str()), (503, &json!(false), Some("booting"), Some("places")), "{first}");
    assert!(first["version"].is_string() && first.get("app_version").is_some(), "what it said before stays: {first}");
    assert_eq!(first["local_node"], json!(false), "no node runs under the hub before `binding:local_node`: {first}");
    let since = first["phase_elapsed_ms"].as_u64().unwrap_or_else(|| panic!("{first}"));
    std::thread::sleep(Duration::from_millis(400));
    let (_, again) = healthz(&address);
    // Looked at well inside the hub's own 3 s on that ask, so still held.
    assert!(held.elapsed() < Duration::from_millis(2500), "looked too late to know the hub was still held: {:?}", held.elapsed());
    assert_eq!(again["part"].as_str(), Some("places"), "{again}");
    assert!(again["phase_elapsed_ms"].as_u64().unwrap() >= since + 350, "its time goes on in the same part: {first} then {again}");

    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    let (code, up) = healthz(&address);
    assert_eq!((code, &up["ok"], up["phase"].as_str(), up.get("part")), (200, &json!(true), Some("healthy"), None), "{up}");
    assert!(up["phase_elapsed_ms"].is_u64() && up["version"].is_string(), "{up}");
    // No `pill-node` beside it (`PILL_HUB_LOCAL_NODE=off`): healthy, and
    // still no node to check a page's host proof (Ruling 44).
    assert_eq!(up["local_node"], json!(false), "no node program, no local node: {up}");
    drop(hub);
}

/// A hub that runs standalone on its machine (`standalone` in its folder)
/// never starts the node program it is given, and `/healthz` says
/// `local_node: false` once healthy: the desktop app offers no page this
/// machine's host proof while there is no node here to check it
/// (Ruling 44).
#[test]
fn a_standalone_hub_says_it_runs_no_local_node() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-standalone-local-node");
    let data = scratch.dir.join("hub");
    init(&data);
    std::fs::write(data.join(pill_hub::mobility::STANDALONE_FILE), "").unwrap();
    // A node program that would leave a mark were it ever started.
    let started = scratch.dir.join("node-started");
    let program = scratch.dir.join("pill-node");
    std::fs::write(&program, format!("#!/bin/sh\ntouch '{}'\nsleep 30\n", started.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let port = free_port();
    let log = scratch.dir.join("hub.log");
    let (status, said) = status_pipe();
    let hub = run_hub(&data, port, status, &log, &[("PILL_HUB_LOCAL_NODE", program.display().to_string()), ("PILL_HUB_CLIENTS", "127.0.0.1:0".into())]);

    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    let address = std::fs::read_to_string(data.join(pill_hub::CLIENTS_ADDRESS_FILE)).expect("the feed is up");
    let (code, up) = healthz(&address);
    assert_eq!((code, &up["ok"], &up["local_node"]), (200, &json!(true), &json!(false)), "standalone, no local node: {up}\n{}", log_of(&log));
    assert!(!started.exists(), "a standalone hub never starts its machine's node: {}", log_of(&log));
    drop(hub);
}

/// A hub that runs this machine's node says `local_node: true` once
/// healthy; revoking another machine's node leaves it, and revoking this
/// one's clears it at once (no restart), so the desktop app stops offering
/// pages this machine's host proof (Ruling 44). `local_node_connected` is
/// said beside it as that node's line is now: not while the program only
/// runs, while a line of its own is up, and not once that ends.
#[test]
fn revoking_this_machines_node_clears_local_node() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-revoke-local-node");
    let data = scratch.dir.join("hub");
    init(&data);
    // A node program that only stays up: the hub counts it as running.
    let program = scratch.dir.join("pill-node");
    std::fs::write(&program, "#!/bin/sh\nexec sleep 60\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let port = free_port();
    let log = scratch.dir.join("hub.log");
    let (status, said) = status_pipe();
    let hub = run_hub(&data, port, status, &log, &[("PILL_HUB_LOCAL_NODE", program.display().to_string()), ("PILL_HUB_CLIENTS", "127.0.0.1:0".into())]);

    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    let address = std::fs::read_to_string(data.join(pill_hub::CLIENTS_ADDRESS_FILE)).expect("the feed is up");
    let (_, up) = healthz(&address);
    assert_eq!(up["local_node"], json!(true), "this machine's node runs under the hub: {up}\n{}", log_of(&log));
    assert_eq!((&up["ok"], &up["local_node_connected"]), (&json!(true), &json!(false)), "it runs and never dialled: said, and no failure: {up}");
    let kept = |name: &str| std::fs::read_to_string(data.join("local-node").join(name)).unwrap_or_else(|err| panic!("the local node's {name}: {err}")).trim().to_owned();
    let node = kept("id");

    // Its line up, then gone, as this machine's node by its id and key.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let line = match runtime.block_on(StandIn::hello(&format!("ws://127.0.0.1:{port}"), &node, &kept("key"))) {
        Greeted::Welcomed(line, _) => line,
        Greeted::Refused(why) => panic!("this machine's node is not welcomed: {why}\n{}", log_of(&log)),
    };
    let connected = |is: bool| {
        wait(&format!("local_node_connected: {is}"), QUICK, || {
            let (_, body) = healthz(&address);
            assert_eq!((&body["ok"], &body["local_node"]), (&json!(true), &json!(true)), "{body}");
            (body["local_node_connected"] == json!(is)).then_some(())
        })
    };
    connected(true);
    runtime.block_on(async move { drop(line) });
    connected(false);

    // Another machine's node revoked first: this one's still runs, so the
    // word stays (an unconditional clear fails here). The command's answer
    // comes once what it does beside the record is done, so this reads after.
    let other = "nod_01M9WRB5Z3M5EAWVSR3GH9H04N";
    assert_ne!(other, node);
    let pair = json!({ "id": other, "name": "Office", "public_key": format!("sha256:{}", "7c".repeat(32)) });
    let (ok, out, err) = HubProcess::run_program(&["cmd", "node.pair", &pair.to_string(), "--data", data.to_str().unwrap()]);
    assert!(ok, "node.pair: {out}\n{err}");
    let (ok, out, err) = HubProcess::run_program(&["cmd", "node.revoke", &json!({ "node": other }).to_string(), "--data", data.to_str().unwrap()]);
    assert!(ok, "node.revoke (another machine's): {out}\n{err}");
    let (_, still) = healthz(&address);
    assert_eq!(still["local_node"], json!(true), "another machine's node revoked leaves this one's word: {still}\n{}", log_of(&log));

    let (ok, out, err) = HubProcess::run_program(&["cmd", "node.revoke", &json!({ "node": node }).to_string(), "--data", data.to_str().unwrap()]);
    assert!(ok, "node.revoke: {out}\n{err}");
    let (code, after) = wait("local_node to clear", QUICK, || {
        let (code, body) = healthz(&address);
        (body["local_node"] == json!(false)).then_some((code, body))
    });
    assert_eq!((code, &after["ok"], &after["local_node_connected"]), (200, &json!(true), &json!(false)), "still healthy, with no local node: {after}");
    drop(hub);
}

/// A node program that only stays up, writing its process id to `pid`
/// first: the hub counts it as running, and it ends only when signalled.
fn staying_node(dir: &Path, pid: &Path) -> PathBuf {
    let program = dir.join("pill-node");
    std::fs::write(&program, format!("#!/bin/sh\necho $$ > '{}'\nexec sleep 60\n", pid.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// Whether the process whose id is in `pid` still runs.
fn still_runs(pid: &Path) -> bool {
    let Some(pid) = std::fs::read_to_string(pid).ok().and_then(|text| text.trim().parse::<i32>().ok()) else { return false };
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// With a node program configured, `/healthz` says `local_node: false`
/// while the hub is still booting, before `binding:local_node`: looked at
/// twice, 300 ms apart, with the start held in `places` (finding Tailscale),
/// and not in the parts after it, which pass too fast to be sure of a look
/// in each. It says `true` once the hub is healthy, its node started.
#[test]
fn local_node_is_false_while_booting_even_with_a_node_program() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-local-node-booting");
    let data = scratch.dir.join("hub");
    init(&data);
    let (path, asked) = fake_tailscale(&scratch.dir);
    let program = staying_node(&scratch.dir, &scratch.dir.join("node.pid"));
    let port = free_port();
    let log = scratch.dir.join("hub.log");
    let (status, said) = status_pipe();
    let hub = run_hub(&data, port, status, &log, &[("PATH", path), ("PILL_HUB_LOCAL_NODE", program.display().to_string()), ("PILL_HUB_CLIENTS", "127.0.0.1:0".into())]);

    wait("the hub to ask tailscale", SOON, || asked.exists().then_some(()));
    let held = Instant::now();
    let address = std::fs::read_to_string(data.join(pill_hub::CLIENTS_ADDRESS_FILE)).expect("the feed is up before places");
    let (code, booting) = healthz(&address);
    std::thread::sleep(Duration::from_millis(300));
    let (_, later) = healthz(&address);
    // Looked at well inside the hub's own 3 s on that ask, so still held.
    assert!(held.elapsed() < Duration::from_millis(2500), "looked too late to know the hub was still held: {:?}", held.elapsed());
    assert!(!said.has("binding:local_node"), "{:?}", said.phases());
    assert_eq!((code, booting["part"].as_str(), &booting["local_node"]), (503, Some("places"), &json!(false)), "a node program, but none started yet: {booting}");
    assert_eq!((later["part"].as_str(), &later["local_node"]), (Some("places"), &json!(false)), "still none while the hub is held there: {later}");

    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    let (code, up) = healthz(&address);
    assert_eq!((code, &up["local_node"]), (200, &json!(true)), "once healthy, this machine's node runs under the hub: {up}\n{}", log_of(&log));
    drop(hub);
}

/// A demotion (a move's snapshot) clears `local_node` first, before the
/// awaited stops of this machine's node and of the channels finish: here
/// the node ignores its stop order (it never dials), so it is still running
/// and the demotion's closing line not yet said when the flag is cleared.
#[test]
fn a_demotion_clears_local_node_before_its_stops_finish() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-demotion-local-node");
    let data = scratch.dir.join("hub");
    init(&data);
    let pid = scratch.dir.join("node.pid");
    let program = staying_node(&scratch.dir, &pid);
    let port = free_port();
    let log = scratch.dir.join("hub.log");
    let (status, said) = status_pipe();
    let hub = run_hub(&data, port, status, &log, &[("PILL_HUB_LOCAL_NODE", program.display().to_string()), ("PILL_HUB_CLIENTS", "127.0.0.1:0".into()), ("PILL_HUB_MOVE_DRAIN_MS", "2000".into())]);

    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    let address = std::fs::read_to_string(data.join(pill_hub::CLIENTS_ADDRESS_FILE)).expect("the feed is up");
    let (_, up) = healthz(&address);
    assert_eq!(up["local_node"], json!(true), "this machine's node runs under the hub: {up}\n{}", log_of(&log));
    wait("the node to start", QUICK, || still_runs(&pid).then_some(()));

    // The move: begun, then the snapshot, which demotes the hub.
    let dest = json!({ "dest": { "kind": "new", "mode": "standalone" } });
    let (ok, out, err) = HubProcess::run_program(&["cmd", "workspace.move_hub", &dest.to_string(), "--data", data.to_str().unwrap()]);
    assert!(ok && out.contains("hm_"), "workspace.move_hub: {out}\n{err}");
    let snapshot = scratch.dir.join("snapshot");
    let (ok, out, err) = HubProcess::run_program(&["snapshot", "export", snapshot.to_str().unwrap(), "--data", data.to_str().unwrap()]);
    assert!(ok && serde_json::from_str::<Value>(&out).is_ok_and(|said| said["ok"] == json!(true)), "snapshot export: {out}\n{err}");

    let cleared = wait("local_node to clear", QUICK, || (healthz(&address).1["local_node"] == json!(false)).then_some(Instant::now()));
    // The node's stop waits 8 s on a node that never hears it before any
    // signal, so all of this is looked at well inside that.
    let (running, closed) = (still_runs(&pid), log_of(&log).contains("pill-hub: demoted by a move:"));
    assert!(cleared.elapsed() < Duration::from_secs(4), "looked too late: {:?}", cleared.elapsed());
    assert!(running, "the node's stop had not finished when the flag was cleared: {}", log_of(&log));
    assert!(!closed, "cleared before the awaited stops finished, not after: {}", log_of(&log));

    // The stops then finish, and the flag stays cleared.
    wait("the demotion's stops to finish", SOON, || log_of(&log).contains("pill-hub: demoted by a move:").then_some(()));
    assert!(!still_runs(&pid), "this machine's node stopped: {}", log_of(&log));
    assert_eq!(healthz(&address).1["local_node"], json!(false));
    drop(hub);
}

/// Built-in plugins whose install is held (an icon that is a FIFO no one
/// writes, as a read from a mount that hangs) never hold the start past
/// its bound (500 ms here, 15 s shipped): said in the log, the hub healthy
/// and nodes let in while it is held, and the install finished in the
/// background once the read ends.
#[test]
fn built_in_plugins_held_installing_never_hold_the_start() {
    use std::os::unix::fs::OpenOptionsExt;
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-install-bound");
    let data = scratch.dir.join("hub");
    init(&data);
    let plugins = scratch.dir.join("plugins");
    let package = plugins.join("held");
    std::fs::create_dir_all(&package).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    manifest["id"] = json!("dev.example.held");
    manifest["built_in"] = json!(true);
    std::fs::write(package.join("pill-plugin.json"), manifest.to_string()).unwrap();
    let icon = package.join("icon.svg");
    let fifo = std::ffi::CString::new(icon.to_str().unwrap()).unwrap();
    // SAFETY: a FIFO made at a path this test owns.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0, "a FIFO");

    let port = free_port();
    let log = scratch.dir.join("hub.log");
    let (status, said) = status_pipe();
    let env = [("PILL_HUB_PLUGINS", plugins.display().to_string()), ("PILL_HUB_STARTUP_PLUGINS_INSTALL_TIMEOUT_MS", "500".into())];
    let hub = run_hub(&data, port, status, &log, &env);

    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    let phases = said.phases();
    assert_ordered(&phases);
    let at = |phase: &str, part: &str| said.lines().iter().find(|line| line.get("kind").is_none() && line["phase"] == phase && line["part"].as_str() == Some(part)).and_then(|line| line["at"].as_i64()).unwrap();
    let installing = at("booting", "channels_install");
    let starting = at("booting", "channels_start");
    assert!(starting - installing < 3_000, "the install held the start {}ms past its 500ms bound", starting - installing);
    assert!(log_of(&log).contains("installing the built-in plugins took longer than 500ms"), "{}", log_of(&log));
    assert!(port_open(port), "nodes are let in once healthy");

    // The read ends: the install finishes, in the background.
    wait("the held read to be let go", SOON, || std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&icon).ok().map(drop));
    wait("the install to finish", SOON, || log_of(&log).contains("the built-in plugin dev.example.held was not installed").then_some(()));
    drop(hub);
}

/// Two channels; one's plugin hangs as it starts (it never configures),
/// past its own wait (4 s here, 25 s shipped). Started beside it, the
/// other is up before the hub is healthy, and well before the hung one's
/// wait is over; the start, bound by that wait alone, never waits the whole
/// channels' bound (45 s); each channel's start ending is a tick; and the
/// hung plugin is stopped, not left running.
/// Needs `node`, as the channels' tests do.
#[test]
fn a_channel_whose_plugin_hangs_holds_only_itself_and_never_the_start() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-hung-channel");
    let (never, hang) = (scratch.dir.join("never"), scratch.dir.join("hang"));
    let hooks = [("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_LOCAL_NODE", "off")];
    let mut old = HubProcess::start(&scratch.dir, &hooks);
    let mut client = old.client();
    for (name, value) in [("sound/token", "a-token"), ("sound/webhook", "a-webhook-secret"), ("hung/token", "b-token"), ("hung/webhook", "b-webhook-secret")] {
        client.get("secret", json!({ "name": name, "value": value }));
    }
    let (sound_notes, hung_notes) = (notes_of(&old.data, "Sound line"), notes_of(&old.data, "Hung line"));
    let sound = channel_plugin(&scratch.dir, "sound-channel", None, &never, 0);
    let hung = channel_plugin(&scratch.dir, "hung-channel", Some("dev.example.hung"), &hang, 600_000);
    for dir in [&sound, &hung] {
        let install = pill_hub::channels::install_of(&pill_plugin::manifest::Package::open(dir).unwrap(), pill_proto::PluginSource::File { path: dir.display().to_string() }).unwrap();
        client.done("plugin.install", serde_json::to_value(&install).unwrap());
    }
    for (name, plugin, secrets, member) in [("Hung line", "dev.example.hung", "hung", "@hungme"), ("Sound line", "dev.example.channel", "sound", "@soundme")] {
        client.done(
            "channel.add",
            json!({
                "name": name,
                "plugin": plugin,
                "member_address": { "kind": "username", "address": member },
                "secrets": [{ "name": "token", "secret_ref": format!("{secrets}/token") }, { "name": "webhook", "secret_ref": format!("{secrets}/webhook") }]
            }),
        );
    }
    wait("both channels to start", SOON, || {
        let configured = |notes: &Path| plugin_notes(notes).iter().any(|(what, _, _)| what == "configured");
        (configured(&sound_notes) && configured(&hung_notes)).then_some(())
    });
    drop(client);
    old.stop();

    // Started again, the one plugin hung.
    std::fs::write(&hang, "").unwrap();
    std::fs::remove_file(&sound_notes).unwrap();
    std::fs::remove_file(&hung_notes).unwrap();
    let log = scratch.dir.join("hub-again.log");
    let (status, said) = status_pipe();
    let env: Vec<(&str, String)> = hooks.iter().map(|(name, value)| (*name, (*value).to_owned())).chain([("PILL_HUB_STARTUP_CHANNEL_START_TIMEOUT_MS", "4000".to_owned())]).collect();
    let hub = run_hub(&old.data, old.port, status, &log, &env);
    wait("the hub to say it is healthy", SOON, || said.has("healthy").then_some(()));
    let lines = said.lines();
    let healthy_at = lines.iter().find(|line| line.get("kind").is_none() && line["phase"] == "healthy").and_then(|line| line["at"].as_i64()).unwrap();
    assert_ordered(&said.phases());
    let text = log_of(&log);
    assert!(text.contains("did not start: did not start within 4s"), "the hung one is given up past its wait: {text}");
    assert!(!text.contains("the channels took longer than"), "the start never waited the whole channels' bound: {text}");

    let hung_said = plugin_notes(&hung_notes);
    let (_, hung_pid, stalled_at) = hung_said.iter().find(|(what, _, _)| what == "stalled").cloned().unwrap_or_else(|| panic!("the hung one was starting: {hung_said:?}"));
    let sound_said = plugin_notes(&sound_notes);
    let sound_at = sound_said.iter().find(|(what, _, _)| what == "configured").map(|(_, _, at)| *at).unwrap_or_else(|| panic!("the sound one started before healthy: {sound_said:?}"));
    assert!(sound_at < healthy_at, "the sound one started before healthy: {sound_at} vs {healthy_at}");
    assert!(sound_at < stalled_at + 4_000, "the sound one was started beside the hung one, not after its wait: {sound_at} vs {stalled_at}");

    // Each channel's start ending is a tick of `channels_start`, said before healthy.
    let ticks: Vec<&str> = lines.iter().filter(|line| line["kind"] == "tick" && line["part"] == "channels_start").filter_map(|line| line["detail"].as_str()).collect();
    assert!(ticks.iter().any(|detail| detail.starts_with("channels 1/2")) && ticks.iter().any(|detail| detail.starts_with("channels 2/2")), "{ticks:?}");

    // The hung plugin's process beat until its wait was over, and beats no more.
    let beats = || plugin_notes(&hung_notes).iter().filter(|(what, pid, _)| what == "beat" && *pid == hung_pid).count();
    std::thread::sleep(Duration::from_millis(300));
    let after = beats();
    assert!(after > 0, "the hung plugin ran");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(beats(), after, "the hung plugin's process was left running");
    drop(hub);
}

/// A known node dials and says hello: welcomed, or the reason it was not.
async fn hello(address: &str, node: &NodeId, key: &str, join: Option<&str>) -> Result<(), String> {
    let (mut socket, _) = tokio_tungstenite::connect_async(address).await.map_err(|err| format!("connect: {err}"))?;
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
        node: node.clone(),
        key: key.to_owned(),
        engine: "stand-in".into(),
        version: "0".into(),
        carries: Carries::default(),
        live: None,
        sends_bodies: false,
        join: join.map(str::to_owned),
        machine: Some("Worker".into()),
        os: Some("Ubuntu 24.04".into()),
    });
    socket.send(Message::Text(serde_json::to_string(&hello).unwrap())).await.map_err(|err| format!("send: {err}"))?;
    loop {
        match tokio::time::timeout(QUICK, socket.next()).await.map_err(|_| "no answer to the hello".to_owned())? {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<HubFrame>(&text) {
                Ok(HubFrame::Welcome(_)) => return Ok(()),
                other => return Err(format!("the first frame is not a welcome: {other:?}")),
            },
            Some(Ok(Message::Close(frame))) => return Err(frame.map(|f| f.reason.to_string()).unwrap_or_default()),
            Some(Ok(_)) => continue,
            Some(Err(err)) => return Err(err.to_string()),
            None => return Err(String::new()),
        }
    }
}

/// A copy a move left, started again: a node it knew dials over and over
/// from before the hub runs. While the copy is held finding Tailscale (past
/// its demotion, before binding) the node finds nothing on the port; once it
/// is bound, every line it gets is closed with `hub_moved`, from the first:
/// no node is ever welcomed (nor any piece of its taken).
// The guard only keeps this file's hubs one at a time; it is never taken
// on the runtime's workers.
#[allow(clippy::await_holding_lock)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_left_by_a_move_turns_nodes_away_from_the_moment_their_port_is_bound() {
    let _one = one_at_a_time();
    let scratch = Scratch::new("startup-gate-demoted");
    let mut old = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", "off")]);
    let mut client = old.client();

    // A machine joins while it is the hub: known from then on.
    let token = client.done("node.join_token", json!({}))["output"]["token"].as_str().unwrap().to_owned();
    let node: NodeId = IdGen::new().id(now_ms());
    let key = format!("{}{}", "k".repeat(24), node.as_str().chars().rev().take(16).collect::<String>());
    hello(&old.address(), &node, &key, Some(&token)).await.expect("welcomed while it is the hub");

    // The move: the hub left is demoted.
    let moving = client.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } }))["output"].clone();
    assert!(moving["token"].as_str().unwrap_or_default().starts_with("hm_"), "{moving}");
    let snapshot = scratch.dir.join("snapshot");
    let exported = old.cli(&["snapshot", "export", snapshot.to_str().unwrap()]);
    assert_eq!(exported["ok"], true, "{exported}");
    let ws = client.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"].clone();
    assert_eq!(ws["moved_to"].as_str(), Some("a new machine"), "{ws}");
    drop(client);
    old.stop();
    let (data, port, address): (PathBuf, u16, String) = (old.data.clone(), old.port, old.address());
    assert!(!port_open(port), "the old hub let its port go");

    // What it left of a transfer is the copy's to keep as it is.
    let left = leave_a_transfer(&data);

    // The node dials before the copy runs, and again the moment it can.
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let answered: Arc<Mutex<Vec<Result<(), String>>>> = Arc::default();
    let prober = {
        let (done, answered, address, node, key) = (done.clone(), answered.clone(), address.clone(), node.clone(), key.clone());
        tokio::spawn(async move {
            let deadline = Instant::now() + Duration::from_secs(120);
            while !done.load(std::sync::atomic::Ordering::Acquire) && Instant::now() < deadline {
                match hello(&address, &node, &key, None).await {
                    Err(why) if why.starts_with("connect:") => tokio::time::sleep(Duration::from_millis(2)).await,
                    answer => answered.lock().unwrap().push(answer),
                }
            }
        })
    };

    // Held finding Tailscale: demoted by now, and still nothing on the port.
    let (path, asked) = fake_tailscale(&scratch.dir);
    let log = scratch.dir.join("hub-demoted.log");
    let (status, said) = status_pipe();
    let hub = run_hub(&data, port, status, &log, &[("PATH", path)]);
    wait("the copy to ask tailscale", SOON, || asked.exists().then_some(()));
    let held = Instant::now();
    let open = port_open(port);
    let reached = answered.lock().unwrap().len();
    let so_far = said.phases();
    assert!(held.elapsed() < Duration::from_millis(2500), "looked too late to know the copy was still held: {:?}", held.elapsed());
    assert!(!open && reached == 0, "a node reached the copy before binding ({reached} line(s)): {so_far:?}");
    assert!(!so_far.iter().any(|said| said.starts_with("binding")), "{so_far:?}");
    assert!(log_of(&log).contains("this hub moved to"), "demoted before its port is bound: {}", log_of(&log));

    wait("the copy to say it is healthy", SOON, || said.has("healthy").then_some(()));
    assert_ordered(&said.phases());
    // A few more dials once it is up, then the node stops.
    tokio::time::sleep(Duration::from_millis(500)).await;
    done.store(true, std::sync::atomic::Ordering::Release);
    prober.await.expect("the node's dials");
    let answers = std::mem::take(&mut *answered.lock().unwrap());

    assert!(!answers.is_empty(), "the node reached the copy: {}", log_of(&log));
    let welcomed = answers.iter().filter(|answer| answer.is_ok()).count();
    assert_eq!(welcomed, 0, "a copy the hub left welcomed a node: {answers:?}");
    for answer in &answers {
        let why = answer.as_ref().unwrap_err();
        assert!(why.contains("hub_moved"), "every line is closed as the hub moved, from the first: {answers:?}");
    }
    assert!(log_of(&log).contains("this hub moved to"), "{}", log_of(&log));
    assert!(left.iter().all(|file| file.exists()), "a copy the hub left sweeps nothing");
    drop(hub);
}
