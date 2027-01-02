//! What the hub's tests share: the hub as a process, the node as a process,
//! a client of the command socket, and a stand-in node.
//!
//! The node's program is not built here: it is a workspace of its own. A
//! test that needs it is given its path in `PILL_NODE_BIN`.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{Applied, Carries, EntryFrame, FoundFrame, Hello, HubFrame, LookAround, NodeFrame, TurnMark, TurnOutcome, WIRE_VERSION};
use pill_proto::{IdGen, NodeId, ThreadId, TypedId};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

pub mod mcp;
pub mod ports;

// Not every test binary takes each of these.
#[allow(unused_imports)]
pub use ports::{fixed_ports, ports_below, EPHEMERAL_LOW_AT_LEAST};

/// The engine's stand-in agent, by the name the node knows it under.
pub const STAND_IN: &str = "mock";
pub const SOON: Duration = Duration::from_secs(60);
/// The most a node is given to say it is ready, while it runs: a safety
/// net for a machine under load, not a measure of anything.
pub const READY_AT_MOST: Duration = Duration::from_secs(300);
/// What the node's log says each time the hub has welcomed it.
const NODE_READY: &str = "hub: connected";

/// A loopback port free when it is given, for a hub, node or engine to
/// listen on.
///
/// Never one the system picks itself: a port read off a `:0` bind and let
/// go is the system's to hand out again, to any other `:0` bind or outgoing
/// connection (a test's hub dialing out, another test's node), and one taken
/// before the process binds it ends that process with "Address already in
/// use". These come from below the system's ephemeral range
/// ([`fixed_ports`]), each one at most once per test process, and never one
/// another test process was given ([`ports::claimed`]). The node's tests
/// give theirs the same way, by the same [`ports`] helpers.
///
/// Each is looked at by connecting, on IPv4 and IPv6 loopback
/// ([`ports::free_in`]), never by binding; loopback connections that keep
/// timing out (a firewall dropping them) stop the look at once.
pub fn free_port() -> u16 {
    use std::sync::atomic::AtomicU64;
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    let ports = fixed_ports();
    let span = u64::from(ports.end - ports.start);
    ports::free_in(ports, u64::from(std::process::id()).wrapping_mul(2_654_435_761) % span, &GIVEN)
}

/// A loopback port nobody answers at, for as long as this is held: a
/// connection to it is refused at once, and no other test can take it.
///
/// It is the port a live connection was made from. Not one only bound:
/// Linux refuses a connection there, but macOS says nothing, and it times
/// out. Nor a listener's just closed: another test may take it, or a
/// process just started hold a copy of it a moment longer. Bound by hand
/// before it connects: the system may give a port it picks by itself to
/// another connection too, and on Linux one from the port to itself is
/// answered.
pub struct HeldPort {
    client: socket2::Socket,
    /// Where the connection goes. Closed, the connection would end.
    _peer: std::net::TcpListener,
}

impl HeldPort {
    pub fn new() -> HeldPort {
        let peer = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Self::socket();
        client.bind(&std::net::SocketAddr::from(([127, 0, 0, 1], 0)).into()).unwrap();
        client.connect(&peer.local_addr().unwrap().into()).unwrap();
        HeldPort { client, _peer: peer }
    }

    pub fn addr(&self) -> std::net::SocketAddr {
        self.client.local_addr().unwrap().as_socket().unwrap()
    }

    /// Listens on the port from now. The connection holds it until then, so
    /// no other test can take it in between.
    pub fn listen(self) -> std::net::TcpListener {
        let listener = Self::socket();
        listener.bind(&self.addr().into()).unwrap();
        listener.listen(128).unwrap();
        listener.into()
    }

    /// Its address may be bound again beside it, as [`Self::listen`] does.
    /// The system still never picks it for another.
    fn socket() -> socket2::Socket {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, Some(socket2::Protocol::TCP)).unwrap();
        socket.set_reuse_address(true).unwrap();
        socket
    }
}

/// A loopback port for a [`HubProcess`] to listen on, this test process's
/// until it exits: also while its hub is stopped, to be started again on it.
///
/// Nothing else takes it meanwhile. The system never picks it, for a `:0`
/// bind or an outgoing connection: it lies below the ephemeral range. No
/// test is given it by [`free_port`] (nor by the node's or the gateway's
/// tests, which pick from the same [`fixed_ports`]): it lies below those
/// too. And no other test process gives it to a hub of its own: it is
/// claimed first ([`ports::claimed`]). A port only seen to be free could be taken
/// by any of them while the hub is stopped, and the hub would exit as it is
/// started again, with "Address already in use".
///
/// Panics, as [`free_port`] does, on a machine whose ephemeral range starts
/// under [`EPHEMERAL_LOW_AT_LEAST`], saying which setting to raise
/// ([`ports_below`]): no port there is safe from the system, and one given
/// all the same would fail some restart now and then, far from the cause.
fn hub_port() -> u16 {
    use std::sync::atomic::AtomicU64;
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    let fixed = fixed_ports();
    let ports = fixed.start / 2..fixed.start;
    let span = u64::from(ports.end - ports.start);
    ports::free_in(ports, u64::from(std::process::id()).wrapping_mul(2_654_435_761) % span, &GIVEN)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The variable naming where [`Scratch`] folders go instead of the system's
/// temporary folder: `pill/scripts/boat-rust-env.sh` points it into
/// `/dev/shm` on a Linux build sandbox with the room, so the hubs a test
/// runs keep their stores in memory and never wait on a busy disk's
/// `fsync()`. Only these tests' folders go there, never `TMPDIR` (rustc's
/// and the linker's files stay on the disk).
pub const SCRATCH_DIR_VAR: &str = "PILL_TEST_SCRATCH_DIR";

/// A folder for one test, removed when the test passes.
pub struct Scratch {
    pub dir: PathBuf,
}

/// Where [`Scratch`] folders go: `PILL_TEST_SCRATCH_DIR` (`given`) when it
/// is set and is, or can be made, a folder; else the system's temporary
/// folder (`fallback`).
pub fn scratch_root(given: Option<std::ffi::OsString>, fallback: PathBuf) -> PathBuf {
    match given {
        Some(given) if !given.is_empty() => {
            let root = PathBuf::from(given);
            if std::fs::create_dir_all(&root).is_ok() && root.is_dir() {
                root
            } else {
                fallback
            }
        }
        _ => fallback,
    }
}

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let root = scratch_root(std::env::var_os(SCRATCH_DIR_VAR), std::env::temp_dir());
        let dir = root.join(format!("pill-hub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder for the test");
        Scratch { dir }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// Waits until `look` finds something, looking every 25 ms.
pub fn wait<T>(what: &str, within: Duration, mut look: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < deadline, "waited {within:?} for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The stack each thread of [`on_hub_stacks`] has: as the debug hub's own
/// runtime gives its threads (`main.rs`). Pages are only taken as they are
/// touched.
pub const HUB_TEST_STACK: usize = 8 * 1024 * 1024;

/// Runs a test that starts a hub in this process, as
/// `#[tokio::test(flavor = "multi_thread", worker_threads = 4)]` would, with
/// [`HUB_TEST_STACK`] on every thread it runs on: the one it blocks on and
/// the runtime's worker and blocking threads.
///
/// The hub's own futures (`run`, `on_events`, `dispatch`) take about 1.9 MiB
/// of stack unoptimised. `#[tokio::test]` gives its threads Rust's default,
/// 2 MiB, or less when `RUST_MIN_STACK` lowers it, and they overflow.
pub fn on_hub_stacks<F, T>(test: impl FnOnce() -> F + Send + 'static) -> T
where
    F: std::future::Future<Output = T>,
    T: Send + 'static,
{
    let blocking = std::thread::Builder::new()
        .name(std::thread::current().name().unwrap_or("hub test").to_owned())
        .stack_size(HUB_TEST_STACK)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .thread_stack_size(HUB_TEST_STACK)
                .enable_all()
                .build()
                .expect("the test's runtime");
            runtime.block_on(test())
        })
        .expect("the test's thread");
    blocking.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Touches 2.5 MiB of the stack it runs on, more than a default 2 MiB
/// thread has. Unoptimised, the block's copy into `black_box` can take as
/// much again: about 5 MiB of [`HUB_TEST_STACK`] in all.
#[inline(never)]
pub fn touch_deep_stack() -> u8 {
    let block = std::hint::black_box([0u8; 2_500_000]);
    block[block.len() - 1]
}

fn tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Sends `child`, a hub or node of this test's, a signal.
#[cfg(unix)]
fn signal(child: &Child, signal: i32) {
    // SAFETY: a plain signal to a child of this process.
    unsafe { libc::kill(child.id() as i32, signal) };
}

/// Windows has no signals: a `SIGTERM` is a `CTRL_BREAK_EVENT` to the
/// process group the child leads ([`own_group`]). The hub drains on it as on
/// a `SIGTERM`; the node, which does not handle it, is ended by it. With no
/// console to send it on, the child is ended at once instead. No other
/// signal has a like there.
#[cfg(windows)]
fn signal(child: &Child, signal: i32) {
    assert_eq!(signal, libc::SIGTERM, "only a SIGTERM has a like on Windows");
    if !pill_hub::win_os::send_ctrl_break(child.id()) {
        pill_hub::win_os::terminate_process(child.id());
    }
}

/// On Windows, has `command` start in a process group of its own, so
/// [`signal`] reaches it and not this test. Nothing elsewhere.
fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, pill_hub::win_os::CREATE_NEW_PROCESS_GROUP);
    command
}

/// Stops it as a service manager does, and ends it at once if it has not
/// stopped within 20 s.
fn end(child: &mut Child) {
    signal(child, libc::SIGTERM);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
}

/// A program of the workspace's built beside the hub's (`name.exe` on
/// Windows), whether or not it is there.
pub fn beside_hub(name: &str) -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_pill-hub")).with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

// --- the hub, as a process ----------------------------------------------------

/// The hub's environment for a test written for the full tool surface
/// (every tool listed, the untiered opening): `PILL_HUB_TOOL_SURFACE=full`.
/// The shipped default lists every kind of thread tiered (MCP Surface
/// Phase 4), and the program's environment drops every `PILL_*` variable
/// the test's own process has.
pub const FULL_SURFACE: (&str, &str) = ("PILL_HUB_TOOL_SURFACE", "full");

/// What lets a hub of a test's take from its command socket what asks for a
/// paired device once one is paired (`socket::asks_a_device`): a second
/// device, another link, the last one revoked, an ask answered. A test whose
/// subject is any of those starts its hub with it, and one about the refusal
/// itself never does (`local_key_gate`).
pub const DEMO_SEATS: (&str, &str) = ("PILL_HUB_DEMO_SEATS", "1");

/// [`DEMO_SEATS`] for a hub in this process, before it starts.
pub fn demo_seats() {
    std::env::set_var(DEMO_SEATS.0, DEMO_SEATS.1);
}

pub struct HubProcess {
    child: Option<Child>,
    /// The hub's folder.
    pub data: PathBuf,
    /// The port nodes dial ([`hub_port`]). The same after a restart.
    pub port: u16,
    pub owner: String,
    env: Vec<(String, String)>,
    log: PathBuf,
}

impl HubProcess {
    fn program() -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_pill-hub"));
        for (name, _) in std::env::vars() {
            if name.starts_with("PILL_") {
                command.env_remove(name);
            }
        }
        // A test run's lowered RUST_MIN_STACK is for the test's own threads,
        // not the hub's: its threads keep their default stacks. A test's own
        // `env` is applied after and still wins.
        command.env_remove("RUST_MIN_STACK");
        command
    }

    /// Makes a workspace in `dir` and starts its hub. `env` is added to the
    /// hub's environment.
    pub fn start(dir: &Path, env: &[(&str, &str)]) -> HubProcess {
        let data = dir.join("hub");
        let made = Self::program()
            .args(["init", "--workspace", "A workspace", "--owner", "Its owner", "--timezone=UTC", "--data"])
            .arg(&data)
            .output()
            .expect("the hub's program runs");
        assert!(made.status.success(), "init: {}", String::from_utf8_lossy(&made.stderr));
        let answer: Value = serde_json::from_slice(&made.stdout).expect("init answers in JSON");
        let mut hub = HubProcess {
            child: None,
            data,
            port: hub_port(),
            owner: answer["owner"].as_str().expect("the owner's id").to_owned(),
            env: env.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(),
            log: dir.join("hub.log"),
        };
        hub.start_again();
        hub
    }

    /// Adds to the environment the hub is started with from its next start.
    pub fn set_env(&mut self, name: &str, value: &str) {
        self.env.push((name.to_owned(), value.to_owned()));
    }

    /// Starts a hub on a folder made otherwise (a moved hub's), with its
    /// owner as the folder says.
    pub fn start_on(dir: &Path, data: PathBuf, env: &[(&str, &str)]) -> HubProcess {
        let owner = std::fs::read_to_string(data.join("owner")).expect("the folder names its owner").trim().to_owned();
        let mut hub = HubProcess {
            child: None,
            data,
            port: hub_port(),
            owner,
            env: env.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(),
            log: dir.join("hub-moved.log"),
        };
        hub.start_again();
        hub
    }

    /// The hub's program with `args`, its standard output and whether it
    /// exited 0.
    pub fn run_program(args: &[&str]) -> (bool, String, String) {
        let out = Self::program().args(args).output().expect("the hub's program runs");
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    /// `pill-hub run` on `data` with `env`, for at most `within`: whether it
    /// exited, how, and what it said. Still running then, it is killed and
    /// answered `None`.
    pub fn run_briefly(data: &Path, env: &[(&str, &str)], within: Duration) -> Option<(bool, String)> {
        let log = data.with_extension("run.log");
        let out = std::fs::File::create(&log).expect("a log");
        let mut child = Self::program()
            .arg("run")
            .env("PILL_HUB_DATA", data)
            .env("PILL_HUB_NODES", "127.0.0.1:0")
            .env("PILL_HUB_GATEWAY", "off")
            .env("PILL_HUB_HARNESSES", "off")
            // No node of the hub's own, unless the test names its program (see
            // `start_again`).
            .env("PILL_HUB_LOCAL_NODE", "off")
            // Never asks releases.pill.dev, unless the test says otherwise.
            .env("PILL_HUB_RELEASE_CHECK_MS", "0")
            // Nor models.dev, unless the test names a stand-in: nothing answers here.
            .env("PILL_MODELS_DEV_URL", "http://127.0.0.1:9/api.json")
            // Never reconciles connected built-ins on mock nodes, unless the test asks for it.
            .env("PILL_HUB_INTEGRATION_RECONCILE", "off")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(out.try_clone().unwrap())
            .stderr(out)
            .spawn()
            .expect("the hub starts");
        let until = Instant::now() + within;
        loop {
            if let Some(status) = child.try_wait().expect("the hub's status") {
                return Some((status.success(), std::fs::read_to_string(&log).unwrap_or_default()));
            }
            if Instant::now() >= until {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Starts it again on the same folder and the same port, which is this
    /// test process's while the hub is stopped too ([`hub_port`]).
    pub fn start_again(&mut self) {
        assert!(self.child.is_none(), "the hub is still running");
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&self.log).expect("the hub's log");
        // No `ffmpeg` pinned, unless the test names its own: a hub set up
        // for chat audio never fetches one from the internet here.
        let no_ffmpeg = self.log.with_file_name("ffmpeg-none.json");
        std::fs::write(&no_ffmpeg, b"[]").expect("an empty ffmpeg catalog");
        // A run again after a passing provider fault waits half a minute and
        // more by default: here only the least wait the test set (a second
        // when it set none), unless it names this wait too.
        let least = self.env.iter().rev().find(|(name, _)| name == "PILL_HUB_RETRY_LEAST_MS").map_or("1000", |(_, ms)| ms.as_str());
        let started = Instant::now();
        let child = own_group(&mut Self::program())
            .arg("run")
            .env("PILL_HUB_TRANSIENT_RESUME_MS", least)
            .env("PILL_HUB_FFMPEG_CATALOG", &no_ffmpeg)
            .env("PILL_HUB_DATA", &self.data)
            .env("PILL_HUB_NODES", format!("127.0.0.1:{}", self.port))
            // No gateway for model requests, unless the test names its program.
            .env("PILL_HUB_GATEWAY", "off")
            // No harness rows from the defaults that ship, unless the test
            // names a folder of them.
            .env("PILL_HUB_HARNESSES", "off")
            // Sandbox plugins from the PATH alone: a `pill-sandbox-boat` the
            // workspace built beside `pill-hub` is not this test's.
            .env("PILL_HUB_SANDBOX_BESIDE", "off")
            // No node of the hub's own, unless the test names its program: left
            // unset, the hub starts a `pill-node` the workspace built beside
            // `pill-hub`, which takes work meant for a test's stand-in. `off`,
            // not `0`: any other value is a program's path.
            .env("PILL_HUB_LOCAL_NODE", "off")
            // Never asks releases.pill.dev for a release, unless the test
            // names a check (and, with it, a mirror of its own).
            .env("PILL_HUB_RELEASE_CHECK_MS", "0")
            // Nor models.dev for a provider's models, unless the test names a
            // stand-in: nothing answers here.
            .env("PILL_MODELS_DEV_URL", "http://127.0.0.1:9/api.json")
            // Never reconciles connected built-ins on mock nodes, unless the test asks for it.
            .env("PILL_HUB_INTEGRATION_RECONCILE", "off")
            .envs(self.env.iter().map(|(name, value)| (name.as_str(), value.as_str())))
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("the hub's log, again"))
            .stderr(log)
            .spawn()
            .expect("the hub starts");
        self.child = Some(child);
        let socket = self.socket();
        let within = Duration::from_secs(30);
        loop {
            if dial(&socket).is_ok() {
                break;
            }
            // Gone before it was up (its port taken, its folder refused):
            // said at once, with why, rather than waited out.
            if let Some(status) = self.child.as_mut().and_then(|child| child.try_wait().ok().flatten()) {
                self.child = None;
                panic!("the hub exited before its socket was up ({status}):\n{}", tail(&self.log, 40));
            }
            assert!(started.elapsed() < within, "waited {within:?} for the hub's socket:\n{}", tail(&self.log, 40));
            std::thread::sleep(Duration::from_millis(25));
        }
        eprintln!("the hub was up {:?} after it was started", started.elapsed());
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().map(Child::id).unwrap_or(0)
    }

    pub fn socket(&self) -> PathBuf {
        self.data.join("hub.sock")
    }

    /// Where a node dials.
    pub fn address(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    /// Ends it at once, as a crash does.
    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Sends it `signals` in turn, `between` apart, and gives how long it
    /// took to exit after the first; None when it had not within `within`
    /// (it is then ended).
    pub fn stop_timed(&mut self, signals: &[i32], between: Duration, within: Duration) -> Option<Duration> {
        let mut child = self.child.take()?;
        let started = Instant::now();
        for (n, signal) in signals.iter().enumerate() {
            if n > 0 {
                std::thread::sleep(between);
            }
            self::signal(&child, *signal);
        }
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return Some(started.elapsed()),
                Ok(None) if started.elapsed() < within => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }

    /// Stops it the way a service manager does.
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            end(&mut child);
        }
    }

    /// Runs the hub's own subcommand, as a person at a terminal would,
    /// and gives back its answer.
    pub fn cli(&self, args: &[&str]) -> Value {
        let out = Self::program().args(args).arg("--data").arg(&self.data).output().expect("the hub's program runs");
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("`pill-hub {}` did not answer in JSON: {}", args.join(" "), String::from_utf8_lossy(&out.stderr)))
    }

    /// The same, with `said` on the program's standard input.
    pub fn cli_with(&self, args: &[&str], said: &str) -> Value {
        let mut child = Self::program()
            .args(args)
            .arg("--data")
            .arg(&self.data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the hub's program runs");
        writeln!(child.stdin.take().expect("its standard input"), "{said}").expect("it reads what is said");
        let out = child.wait_with_output().expect("it ends");
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("`pill-hub {}` did not answer in JSON: {}", args.join(" "), String::from_utf8_lossy(&out.stderr)))
    }

    /// Pairs a node. Returns its id and the key it is to show.
    pub fn pair(&self, name: &str) -> (String, String) {
        let answer = self.cli(&["pair", name]);
        assert_eq!(answer["ok"], true, "{answer}");
        (answer["node"].as_str().unwrap().to_owned(), answer["key"].as_str().unwrap().to_owned())
    }

    /// Stages `profile` signed in, as a check of it that passed would (the
    /// hub's demo seat: started with `PILL_HUB_DEMO_SEATS=1`). A new profile
    /// whose way in signs in starts unchecked, never used until a check
    /// passes (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`).
    pub fn signed_in(&self, profile: &str) {
        let key = std::fs::read_to_string(self.data.join("local.key")).expect("the hub's local key");
        let mut seat = Client::connect(&self.socket(), json!({ "kind": "hub_seat", "key": key.trim() }));
        seat.done("hub.integration_profile_checked", json!({ "profile": profile, "auth_state": "ok" }));
    }

    /// A client that speaks as the workspace's owner.
    pub fn client(&self) -> Client {
        let key = std::fs::read_to_string(self.data.join("local.key")).expect("the hub's local key");
        Client::connect(&self.socket(), json!({ "kind": "member", "member": self.owner, "key": key.trim() }))
    }

    pub fn log_tail(&self) -> String {
        tail(&self.log, 60)
    }

    /// Everything the hub has logged so far.
    pub fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for HubProcess {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("--- the hub's log ---\n{}", self.log_tail());
            let gateway = tail(&self.data.join("gateway.log"), 40);
            if !gateway.is_empty() {
                eprintln!("--- the gateway's log ---\n{gateway}");
            }
        }
        self.stop();
        // A hub that stops leaves its gateway running: the test ends it.
        if self.data.join("gateway.pid").exists() {
            let _ = Self::program().args(["gateway", "stop", "--data"]).arg(&self.data).output();
        }
    }
}

// --- the command socket -------------------------------------------------------

/// A connection to the hub's command socket: a Unix socket, or on Windows
/// the owner-only named pipe that the pointer file in its place names.
#[cfg(unix)]
type CommandStream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type CommandStream = std::fs::File;

/// Connects to the hub's command socket at `socket`.
#[cfg(unix)]
fn dial(socket: &Path) -> std::io::Result<CommandStream> {
    CommandStream::connect(socket)
}

/// The same as the hub's own command line does on Windows: the pipe is
/// checked to be this user's alone before anything is written to it.
#[cfg(windows)]
fn dial(socket: &Path) -> std::io::Result<CommandStream> {
    pill_hub::win_os::connect_pipe_from_file_sync(socket, Duration::from_secs(5))
}

/// The setup discussions [`Client::created`] removes, which a stand-in node
/// never shows a test ([`StandIn::next`]).
static UNSEEN_SETUPS: std::sync::Mutex<Vec<ThreadId>> = std::sync::Mutex::new(Vec::new());

/// The id a new project's setup discussion is to have, noted as unseen
/// before the project is made. The hub gives a project made with no model
/// its default one, so with a node connected the setup discussion's first
/// turn can be sent before the command that removes it: noted any later, a
/// test could read that turn as its own.
pub fn unseen_setup() -> ThreadId {
    let id = ThreadId::from_ulid(IdGen::new().ulid(now_ms()));
    UNSEEN_SETUPS.lock().unwrap_or_else(PoisonError::into_inner).push(id.clone());
    id
}

/// Whether `frame` is about the running of a setup discussion a test never
/// sees ([`unseen_setup`]).
fn of_unseen_setup(frame: &HubFrame) -> bool {
    let thread = match frame {
        HubFrame::CreateThread(create) => &create.thread,
        HubFrame::Tools(order) => &order.thread,
        HubFrame::ToolsRef(reference) => &reference.thread,
        HubFrame::StartTurn(turn) => &turn.thread,
        HubFrame::Interrupt(order) | HubFrame::EndThread(order) => &order.thread,
        HubFrame::ArchiveThread(order) => &order.thread,
        _ => return false,
    };
    UNSEEN_SETUPS.lock().unwrap_or_else(PoisonError::into_inner).contains(thread)
}

pub struct Client {
    socket: PathBuf,
    reader: BufReader<CommandStream>,
    who: Value,
}

impl Client {
    /// A project whose Hive role is set as `fields` says, and that role's
    /// id. A thread the member starts in it with no role named is in that
    /// role: a member names no role himself.
    pub fn project_with(&mut self, name: &str, fields: Value) -> (String, String) {
        let project = self.created("project.create", json!({ "name": name }));
        let roles = self.get("rows", json!({ "kind": "role" }));
        let hive = roles
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == project.as_str() && row["row"]["project_role"] == "hive"))
            .and_then(|row| row["row"]["id"].as_str())
            .expect("the project's Hive role")
            .to_owned();
        let mut update = fields;
        update["role"] = json!(hive);
        self.done("role.update", update);
        (project, hive)
    }

    pub fn connect(socket: &Path, who: Value) -> Client {
        let stream = dial(socket).expect("the hub's socket");
        Client { socket: socket.to_path_buf(), reader: BufReader::new(stream), who }
    }

    /// Sends one request as this caller and reads its answer.
    pub fn ask(&mut self, mut request: Value) -> Value {
        request["as"] = self.who.clone();
        for attempt in 0..2 {
            let sent = writeln!(self.reader.get_mut(), "{request}");
            let mut line = String::new();
            if sent.is_ok() && self.reader.read_line(&mut line).is_ok() && !line.trim().is_empty() {
                return serde_json::from_str(&line).expect("an answer in JSON");
            }
            // The hub was started again since this client connected.
            assert!(attempt == 0, "the hub gave no answer");
            self.reader = BufReader::new(dial(&self.socket).expect("the hub's socket"));
        }
        unreachable!()
    }

    /// A command. `Ok` with its result, or `Err` with the whole refusal.
    pub fn cmd(&mut self, name: &str, args: Value) -> Result<Value, Value> {
        let answer = self.ask(json!({ "do": "command", "name": name, "args": args }));
        if answer["ok"] == true {
            Ok(answer["result"].clone())
        } else {
            Err(answer)
        }
    }

    /// A command that must be done. A refusal panics with all it says, at
    /// its caller's line.
    #[track_caller]
    pub fn done(&mut self, name: &str, args: Value) -> Value {
        match self.cmd(name, args) {
            Ok(result) => result,
            Err(refused) => panic!("`{name}` was refused: {refused}"),
        }
    }

    /// Adds a harness, so that roles and threads may name it.
    pub fn harness(&mut self, name: &str) {
        self.done("harness.add", json!({ "name": name, "version": "1" }));
    }

    /// A command that makes a row. Returns the row's id. A project's setup
    /// discussion is taken out with it ([`Client::without_setup`]), so its
    /// id is this helper's to pick: a test that names its own `setup_thread`
    /// makes its project with [`Client::done`].
    #[track_caller]
    pub fn created(&mut self, name: &str, mut args: Value) -> String {
        if name == "project.create" {
            assert!(args.get("setup_thread").is_none(), "`created` picks a project's `setup_thread` and removes it; make the project with `done` to name one: {args}");
            args["setup_thread"] = json!(unseen_setup());
        }
        let result = self.done(name, args);
        let id = result["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("`{name}` made no row: {result}")).to_owned();
        if name == "project.create" {
            self.without_setup(&id);
        }
        id
    }

    /// Removes a project's Project setup discussion (every project opens on
    /// one, its Hive woken on the hub's opening: pill-record's
    /// `project_setup.rs` holds that), so a test's own threads and turns are
    /// the only ones in it, as before projects opened on one. Its first turn
    /// may already be on a connected node by then: [`StandIn::next`] passes
    /// over it ([`unseen_setup`]).
    pub fn without_setup(&mut self, project: &str) {
        let projects = self.get("rows", json!({ "kind": "project" }));
        let setup = projects
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["row"]["id"] == project))
            .and_then(|row| row["row"]["setup_thread"].as_str())
            .map(str::to_owned);
        if let Some(thread) = setup {
            self.done("thread.remove", json!({ "thread": thread }));
        }
    }

    /// A query that must be answered. `rows` with no `limit` of its own is
    /// every row of the kind, however many pages that takes.
    pub fn get(&mut self, what: &str, mut request: Value) -> Value {
        request["do"] = json!(what);
        let every = what == "rows" && request["limit"].is_null();
        let mut answer = self.ask(request.clone());
        assert_eq!(answer["ok"], true, "`{what}`: {answer}");
        let mut result = answer["result"].take();
        while every && answer["has_more"] == true {
            request["after"] = answer["next_after"].clone();
            answer = self.ask(request.clone());
            assert_eq!(answer["ok"], true, "`{what}`: {answer}");
            result.as_array_mut().expect("rows").append(answer["result"].as_array_mut().expect("rows"));
        }
        result
    }

    /// A query: `Ok` with its answer, or `Err` with the whole refusal.
    pub fn try_get(&mut self, what: &str, mut request: Value) -> Result<Value, Value> {
        request["do"] = json!(what);
        let answer = self.ask(request);
        if answer["ok"] == true {
            Ok(answer["result"].clone())
        } else {
            Err(answer)
        }
    }

    /// A thread's row and what the hub knows beside it.
    pub fn thread(&mut self, thread: &str) -> (Value, Value) {
        let both = self.get("thread", json!({ "thread": thread }));
        (both["row"]["row"].clone(), both["hub"].clone())
    }

    /// A thread's whole list.
    pub fn list(&mut self, thread: &str) -> Vec<EntryFrame> {
        let mut list: Vec<EntryFrame> = Vec::new();
        loop {
            let after = list.last().map(|piece| piece.seq).unwrap_or(0);
            let more = self.get("transcript", json!({ "thread": thread, "after": after, "limit": 5000 }));
            let more: Vec<EntryFrame> = serde_json::from_value(more).expect("pieces");
            let last = more.len() < 5000;
            list.extend(more);
            if last {
                return list;
            }
        }
    }

    /// The whole history, as plain values.
    pub fn events(&mut self) -> Vec<Value> {
        let mut all: Vec<Value> = Vec::new();
        let mut request = json!({ "do": "events", "rev": 0, "limit": 5000 });
        loop {
            let answer = self.ask(request.clone());
            assert_eq!(answer["ok"], true, "`events`: {answer}");
            all.extend(answer["result"].as_array().cloned().unwrap_or_default());
            if answer["has_more"] != true {
                return all;
            }
            request["rev"] = answer["next_rev"].clone();
            request["after_seq"] = answer["next_seq"].clone();
        }
    }

    /// What a thread's harness has asked, as the record holds each ask.
    pub fn asks_of(&mut self, thread: &str) -> Vec<Value> {
        let rows = self.get("rows", json!({ "kind": "ask" }));
        rows.as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).filter(|ask| ask["thread"] == thread).collect()
    }

    /// Waits for an ask of a thread that is open and is not one of `seen`.
    pub fn open_ask(&mut self, thread: &str, seen: &[String]) -> Value {
        wait(&format!("an ask of thread {thread}"), SOON, || {
            self.asks_of(thread).into_iter().find(|ask| ask["state"] == "open" && !seen.iter().any(|id| ask["id"] == id.as_str()))
        })
    }

    /// One ask, as the record holds it now.
    pub fn ask_row(&mut self, ask: &str) -> Value {
        self.get("row", json!({ "kind": "ask", "id": ask }))["row"].clone()
    }

    /// Waits until a thread's last turn has ended and the record says so.
    /// Returns what the hub knows beside the row.
    pub fn at_rest(&mut self, thread: &str, after_seq: u64, within: Duration) -> Value {
        wait(&format!("thread {thread} at rest"), within, || {
            let (row, hub) = self.thread(thread);
            let ended = hub["ended_seq"].as_u64().unwrap_or(0);
            (row["state"] == "warm" && hub["turn_open"] == false && ended > after_seq).then_some(hub)
        })
    }
}

// --- a thread's client --------------------------------------------------------

/// How long a thread's token may take to be good.
pub const TOKEN_GOOD_WITHIN: Duration = Duration::from_secs(10);

/// Whether the hub takes the token `client` speaks with. It asks `reads`,
/// which the hub answers for any thread once its token is checked, whatever
/// the thread's tier: a worker is not offered `hub.status`, and a probe that
/// asked for it would wait out its time on a good token.
pub fn token_good(client: &mut Client) -> bool {
    client.ask(json!({ "do": "reads" }))["ok"] == true
}

/// Waits until the hub takes the token `client` speaks with.
pub fn wait_token_good(client: &mut Client) {
    wait("the thread's token to be good", TOKEN_GOOD_WITHIN, || token_good(client).then_some(()));
}

/// A client speaking as `thread`, with a token `hub` gave it at `at`, once
/// the hub takes it.
pub fn connect_thread(hub: &pill_hub::Hub, thread: &ThreadId, at: i64) -> Client {
    let token = hub.tokens.for_thread(thread, at).expect("a token for the thread");
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait_token_good(&mut client);
    client
}

// --- reading a list -----------------------------------------------------------

/// Fails unless the list is every piece from the first, in order.
pub fn assert_whole(list: &[EntryFrame]) {
    for (at, piece) in list.iter().enumerate() {
        assert_eq!(piece.seq, at as u64 + 1, "piece {} is at place {}", piece.seq, at + 1);
    }
}

/// A list block by block: streamed text joined, an action as it ended up.
pub fn joined(list: &[EntryFrame]) -> Vec<String> {
    let mut out: Vec<(u64, String)> = Vec::new();
    for piece in list {
        let line = match (&piece.entry, &piece.turn) {
            (_, Some(TurnMark::Started { .. })) => "started".to_owned(),
            (_, Some(TurnMark::Ended { outcome, .. })) => format!("ended:{outcome:?}"),
            (Some(EntryBody::Message { text, .. }), _) => format!("message:{text}"),
            (Some(EntryBody::Text { text }), _) | (Some(EntryBody::Thinking { text }), _) => {
                let word = if matches!(piece.entry, Some(EntryBody::Text { .. })) { "text" } else { "thinking" };
                match out.last_mut() {
                    Some((block, line)) if piece.block != 0 && *block == piece.block && line.starts_with(word) => {
                        line.push_str(text);
                        continue;
                    }
                    _ => format!("{word}:{text}"),
                }
            }
            (Some(EntryBody::Action { label, state, .. }), _) => {
                let line = format!("action:{label}:{state:?}");
                match out.last_mut() {
                    Some((block, last)) if piece.block != 0 && *block == piece.block && last.starts_with("action:") => {
                        *last = line;
                        continue;
                    }
                    _ => line,
                }
            }
            (Some(other), _) => {
                let kind = serde_json::to_value(other).ok().and_then(|value| value["kind"].as_str().map(str::to_owned));
                format!("{}:", kind.unwrap_or_default())
            }
            (None, None) => "nothing".to_owned(),
        };
        out.push((piece.block, line));
    }
    out.into_iter().map(|(_, line)| line).collect()
}

pub fn messages(list: &[EntryFrame]) -> Vec<String> {
    list.iter()
        .filter_map(|piece| match &piece.entry {
            Some(EntryBody::Message { text, .. }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

pub fn outcomes(list: &[EntryFrame]) -> Vec<TurnOutcome> {
    list.iter()
        .filter_map(|piece| match &piece.turn {
            Some(TurnMark::Ended { outcome, .. }) => Some(*outcome),
            _ => None,
        })
        .collect()
}

/// The events of one kind about one row, in order.
pub fn events_of<'a>(events: &'a [Value], kind: &str, id: &str) -> Vec<&'a Value> {
    events.iter().filter(|event| event["kind"] == kind && event["row"]["id"] == id).collect()
}

// --- the node, as a process ---------------------------------------------------

/// The node's program, when this run was given one.
pub fn node_program() -> PathBuf {
    let path = std::env::var_os("PILL_NODE_BIN").map(PathBuf::from).expect("PILL_NODE_BIN: the path of the node's program");
    assert!(path.exists(), "{}: no such program", path.display());
    path
}

pub struct NodeProcess {
    child: Option<Child>,
    pub data: PathBuf,
    pub engine_port: u16,
    /// Its home folder, where the test gives it one of its own.
    home: Option<PathBuf>,
    log: PathBuf,
    hub: String,
    pub id: String,
    key: String,
}

impl NodeProcess {
    /// Starts the node in `dir`, dialling `hub` as the paired node `id`
    /// with `key`. `env` is added to its environment: the knobs of the
    /// engine's stand-in agent go here.
    pub fn start(dir: &Path, hub: &str, id: &str, key: &str, env: &[(&str, &str)]) -> NodeProcess {
        let mut node = NodeProcess {
            child: None,
            data: dir.join("node"),
            engine_port: free_port(),
            home: Some(dir.join("home")),
            log: dir.join("node.log"),
            hub: hub.to_owned(),
            id: id.to_owned(),
            key: key.to_owned(),
        };
        node.start_again(env);
        node
    }

    /// As [`NodeProcess::start`], in the home folder this test runs in: the
    /// harnesses that are installed there are the node's to run.
    pub fn start_at_home(dir: &Path, hub: &str, id: &str, key: &str, env: &[(&str, &str)]) -> NodeProcess {
        let mut node = NodeProcess {
            child: None,
            data: dir.join("node"),
            engine_port: free_port(),
            home: None,
            log: dir.join("node.log"),
            hub: hub.to_owned(),
            id: id.to_owned(),
            key: key.to_owned(),
        };
        node.start_again(env);
        node
    }

    /// Starts it again in the same folder, as after a crash.
    pub fn start_again(&mut self, env: &[(&str, &str)]) {
        assert!(self.child.is_none(), "the node is still running");
        if let Some(home) = &self.home {
            std::fs::create_dir_all(home).expect("a home for the node");
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&self.log).expect("the node's log");
        let mut command = Command::new(node_program());
        for (name, _) in std::env::vars() {
            if name.starts_with("ZERON_") || name.starts_with("PILL_") {
                command.env_remove(name);
            }
        }
        // A lowered stack is for this test's threads, not the node's.
        command.env_remove("RUST_MIN_STACK");
        command
            .arg("run")
            .env("PILL_NODE_DATA", &self.data)
            .env("PILL_HUB", &self.hub)
            .env("PILL_NODE_ID", &self.id)
            .env("PILL_NODE_KEY", &self.key)
            .env("PILL_ENGINE_PORT", self.engine_port.to_string())
            .env("PILL_HEARTBEAT_MS", "300")
            // Its log says when a hub welcomed it ([`NodeProcess::ready`]):
            // its own filter, which keeps that line, in plain text.
            .env_remove("RUST_LOG")
            .env("NO_COLOR", "1")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("the node's log, again"))
            .stderr(log);
        if let Some(home) = &self.home {
            command.env("HOME", home);
            // Windows' own name for it.
            #[cfg(windows)]
            command.env("USERPROFILE", home);
        }
        self.child = Some(own_group(&mut command).spawn().expect("the node starts"));
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().map(Child::id).unwrap_or(0)
    }

    /// How many times its log says the hub welcomed it.
    pub fn welcomed(&self) -> usize {
        std::fs::read_to_string(&self.log).unwrap_or_default().matches(NODE_READY).count()
    }

    /// How many times its log says a connection to the hub ended.
    pub fn dropped(&self) -> usize {
        std::fs::read_to_string(&self.log).unwrap_or_default().matches("hub: not connected").count()
    }

    /// Waits for the node's own word that a hub welcomed it, more than
    /// `after` times in all (count them with [`NodeProcess::welcomed`]
    /// before the hub goes away). It waits as long as the node runs, so a
    /// slow machine is no failure; a node that ended fails at once, with
    /// its log. [`READY_AT_MOST`] is the net under a node that hangs.
    pub fn ready(&mut self, after: usize) {
        let deadline = Instant::now() + READY_AT_MOST;
        loop {
            if self.welcomed() > after {
                return;
            }
            if let Some(child) = self.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    panic!("the node ended ({status}) before a hub welcomed it:\n{}", self.log_tail());
                }
            }
            assert!(Instant::now() < deadline, "the node ran {READY_AT_MOST:?} and no hub welcomed it:\n{}", self.log_tail());
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Ends it at once, as a crash does: nothing is tidied.
    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            end(&mut child);
        }
    }

    /// The mark the node puts on every process started under it.
    pub fn mark(&self) -> String {
        std::fs::canonicalize(&self.data).unwrap_or_else(|_| self.data.clone()).to_string_lossy().into_owned()
    }

    pub fn log_tail(&self) -> String {
        tail(&self.log, 60)
    }
}

impl Drop for NodeProcess {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("--- the node's log ---\n{}", self.log_tail());
        }
        self.stop();
        // Whatever a killed node left behind: nothing of a test outlives it.
        // (On Windows the node's job objects end them with it.)
        #[cfg(unix)]
        for pid in marked(&self.mark()) {
            // SAFETY: a plain signal to a process this test's node started.
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        }
    }
}

/// A thread's token as the node's own store holds it now, read through a
/// connection that cannot write.
pub fn kept_token(node: &NodeProcess, thread: &str) -> Option<String> {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    db.query_row("SELECT token FROM threads WHERE thread = ?1", [thread], |row| row.get::<_, Option<String>>(0)).ok().flatten()
}

/// The live processes that carry a node's mark, by their environments in
/// `/proc`.
#[cfg(unix)]
pub fn marked(mark: &str) -> Vec<u32> {
    let wanted = format!("PILL_NODE_RUN={mark}");
    let mut found = Vec::new();
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return found;
    };
    for entry in processes.filter_map(Result::ok) {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(environment) = std::fs::read(entry.path().join("environ")) else {
            continue;
        };
        if environment.split(|byte| *byte == 0).any(|var| var == wanted.as_bytes()) {
            found.push(pid);
        }
    }
    found
}

/// A process's resident memory in kilobytes, its open files, and the
/// processor time it has used so far in milliseconds, as `/proc` says.
#[cfg(unix)]
pub fn footprint(pid: u32) -> (u64, usize, u64) {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let rss = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
        .unwrap_or(0);
    let files = std::fs::read_dir(format!("/proc/{pid}/fd")).map(|dir| dir.count()).unwrap_or(0);
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    // After the name, which is in brackets: the 12th and 13th fields are
    // the time in user and in system mode, in ticks of 10 ms.
    let ticks: u64 = stat
        .rsplit_once(") ")
        .map(|(_, rest)| rest.split_whitespace().skip(11).take(2).filter_map(|n| n.parse::<u64>().ok()).sum())
        .unwrap_or(0);
    (rss, files, ticks * 10)
}

// --- a stand-in node ----------------------------------------------------------

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

/// A node that is not one: it dials the hub, says hello, and sends what a
/// test tells it to. It keeps nothing.
pub struct StandIn {
    socket: Socket,
    pub node: NodeId,
    /// The last version of each folder of past sessions the hub said it
    /// holds, in its welcome.
    pub sources: Vec<pill_proto::wire::SourceHave>,
    /// Sessions the hub said to read again, in its welcome.
    pub retry: Vec<pill_proto::wire::SourceRetry>,
}

/// What became of a hello.
#[allow(clippy::large_enum_variant)]
pub enum Greeted {
    Welcomed(StandIn, Vec<pill_proto::wire::Ack>),
    /// The hub closed the line, with this reason.
    Refused(String),
}

impl StandIn {
    /// Dials and says hello.
    pub async fn hello(address: &str, node: &str, key: &str) -> Greeted {
        Self::hello_with(address, node, key, None).await
    }

    /// Dials and says hello as a node that sends past sessions' entries, and
    /// must be welcomed.
    pub async fn welcomed_sending_bodies(address: &str, node: &str, key: &str) -> StandIn {
        match Self::hello_as(address, node, key, None, true).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    /// Dials and says hello, naming the threads whose turns are live when
    /// `live` is given, and must be welcomed.
    pub async fn welcomed_live(address: &str, node: &str, key: &str, live: &[ThreadId]) -> (StandIn, Vec<pill_proto::wire::Ack>) {
        match Self::hello_with(address, node, key, Some(live)).await {
            Greeted::Welcomed(node, have) => (node, have),
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    pub async fn hello_with(address: &str, node: &str, key: &str, live: Option<&[ThreadId]>) -> Greeted {
        Self::hello_as(address, node, key, live, false).await
    }

    /// As a node of this build does for steers: it reads `ephemeral`
    /// (`durable_steer`), so the hub sends it durable steers of its own.
    pub async fn hello_as(address: &str, node: &str, key: &str, live: Option<&[ThreadId]>, sends_bodies: bool) -> Greeted {
        Self::hello_full(address, node, key, live, sends_bodies, &["durable_steer"]).await
    }

    /// Dials, says hello as a node that runs Isolated VMs (the `microvm`
    /// feature), and must be welcomed.
    pub async fn welcomed_with_vm(address: &str, node: &str, key: &str) -> (StandIn, Vec<pill_proto::wire::Ack>) {
        match Self::hello_full(address, node, key, None, false, &["microvm"]).await {
            Greeted::Welcomed(node, have) => (node, have),
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    /// Dials, says hello as a node that runs Isolated VMs on a machine of
    /// this memory and these CPUs, and must be welcomed.
    pub async fn welcomed_with_capacity(address: &str, node: &str, key: &str, capacity: pill_proto::HostCapacity) -> (StandIn, Vec<pill_proto::wire::Ack>) {
        match Self::hello_machine(address, node, key, None, false, &["microvm"], Some(capacity)).await {
            Greeted::Welcomed(node, have) => (node, have),
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    pub async fn hello_full(address: &str, node: &str, key: &str, live: Option<&[ThreadId]>, sends_bodies: bool, features: &[&str]) -> Greeted {
        Self::hello_machine(address, node, key, live, sends_bodies, features, None).await
    }

    pub async fn hello_machine(
        address: &str,
        node: &str,
        key: &str,
        live: Option<&[ThreadId]>,
        sends_bodies: bool,
        features: &[&str],
        capacity: Option<pill_proto::HostCapacity>,
    ) -> Greeted {
        Self::hello_carrying(address, node, key, live, sends_bodies, features, capacity, Carries::default()).await
    }

    /// Dials, says hello as a node that runs system jobs through a harness
    /// (`harness_ask_bare`) and has these harnesses installed, and must be
    /// welcomed.
    pub async fn welcomed_asking(address: &str, node: &str, key: &str, harnesses: &[&str]) -> StandIn {
        let carries = Carries {
            harnesses: harnesses.iter().map(|h| pill_proto::wire::HarnessState { name: (*h).to_owned(), installed: true, version: None }).collect(),
            ..Carries::default()
        };
        match Self::hello_carrying(address, node, key, None, false, &["harness_ask_bare"], None, carries).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    /// [`StandIn::welcomed_asking`], as a node that runs Isolated VMs too.
    /// The record is told its machine has one by [`has_a_vm`].
    pub async fn welcomed_asking_with_vm(address: &str, node: &str, key: &str, harnesses: &[&str]) -> StandIn {
        let carries = Carries {
            harnesses: harnesses.iter().map(|h| pill_proto::wire::HarnessState { name: (*h).to_owned(), installed: true, version: None }).collect(),
            ..Carries::default()
        };
        match Self::hello_carrying(address, node, key, None, false, &["harness_ask_bare", "microvm"], None, carries).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn hello_carrying(
        address: &str,
        node: &str,
        key: &str,
        live: Option<&[ThreadId]>,
        sends_bodies: bool,
        features: &[&str],
        capacity: Option<pill_proto::HostCapacity>,
        carries: Carries,
    ) -> Greeted {
        Self::hello_in(address, node, key, live, sends_bodies, features, capacity, carries, None).await
    }

    /// Dials, says hello as a node a sandbox provider started (its hello
    /// names `provider`), saying `features`, and must be welcomed.
    pub async fn welcomed_in_sandbox(address: &str, node: &str, key: &str, features: &[&str], provider: &str) -> StandIn {
        match Self::hello_in(address, node, key, None, false, features, None, Carries::default(), Some(provider)).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn hello_in(
        address: &str,
        node: &str,
        key: &str,
        live: Option<&[ThreadId]>,
        sends_bodies: bool,
        features: &[&str],
        capacity: Option<pill_proto::HostCapacity>,
        carries: Carries,
        sandbox: Option<&str>,
    ) -> Greeted {
        Self::hello_saying(address, node, key, live, sends_bodies, features, capacity, carries, sandbox, None, &[]).await
    }

    /// Dials and says hello with `features`, saying its machine's system is
    /// `os` (`Ubuntu 24.04`, `macOS 27`), as a real node's hello does.
    pub async fn hello_os(address: &str, node: &str, key: &str, features: &[&str], os: &str) -> Greeted {
        Self::hello_saying(address, node, key, None, false, features, None, Carries::default(), None, Some(os), &[]).await
    }

    /// Dials and says hello with `features`, as a node that runs `jobs` still.
    pub async fn hello_running(address: &str, node: &str, key: &str, features: &[&str], jobs: &[pill_proto::JobId]) -> Greeted {
        Self::hello_saying(address, node, key, None, false, features, None, Carries::default(), None, None, jobs).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn hello_saying(
        address: &str,
        node: &str,
        key: &str,
        live: Option<&[ThreadId]>,
        sends_bodies: bool,
        features: &[&str],
        capacity: Option<pill_proto::HostCapacity>,
        carries: Carries,
        sandbox: Option<&str>,
        os: Option<&str>,
        jobs: &[pill_proto::JobId],
    ) -> Greeted {
        let (mut socket, _) = tokio_tungstenite::connect_async(address).await.expect("the hub's port");
        let node = NodeId::parse(node).expect("a node's id");
        let hello = NodeFrame::Hello(Hello {
            microvm: None,
            computer_use: None,
            capacity,
            sandbox: sandbox.map(str::to_owned),
            jobs: jobs.to_vec(),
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
            features: features.iter().map(|f| (*f).to_owned()).collect(),
            node: node.clone(),
            key: key.to_owned(),
            engine: "stand-in".into(),
            version: "0".into(),
            carries,
            live: None,
            sends_bodies,
            join: None,
            machine: None,
            os: os.map(str::to_owned),
        });
        let mut hello = serde_json::to_value(&hello).unwrap();
        if let Some(live) = live {
            hello["live"] = serde_json::json!(live);
        }
        socket.send(Message::Text(hello.to_string())).await.expect("the hello is sent");
        loop {
            match tokio::time::timeout(Duration::from_secs(20), socket.next()).await.expect("an answer to the hello") {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<HubFrame>(&text) {
                    Ok(HubFrame::Welcome(welcome)) => return Greeted::Welcomed(StandIn { socket, node, sources: welcome.sources, retry: welcome.retry }, welcome.have),
                    other => panic!("the first frame is not a welcome: {other:?}"),
                },
                Some(Ok(Message::Close(frame))) => return Greeted::Refused(frame.map(|frame| frame.reason.to_string()).unwrap_or_default()),
                Some(Ok(_)) => continue,
                Some(Err(err)) => return Greeted::Refused(format!("the line broke: {err}")),
                None => return Greeted::Refused(String::new()),
            }
        }
    }

    /// Dials, says hello, and must be welcomed.
    pub async fn welcomed(address: &str, node: &str, key: &str) -> (StandIn, Vec<pill_proto::wire::Ack>) {
        match Self::hello(address, node, key).await {
            Greeted::Welcomed(node, have) => (node, have),
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    pub async fn send(&mut self, frame: &NodeFrame) {
        self.socket.send(Message::Text(serde_json::to_string(frame).unwrap())).await.expect("the frame is sent");
    }

    pub async fn feed(&mut self, frame: &NodeFrame) {
        self.socket.feed(Message::Text(serde_json::to_string(frame).unwrap())).await.expect("the frame is sent");
    }

    pub async fn flush(&mut self) {
        self.socket.flush().await.expect("the frames are sent");
    }

    pub async fn applied(&mut self, id: &str) {
        self.try_applied(id).await.expect("the frame is sent");
    }

    /// [`StandIn::applied`], or why the line did not take it, as
    /// [`StandIn::next`] says it.
    async fn try_applied(&mut self, id: &str) -> Result<(), String> {
        let done = NodeFrame::Applied(Applied { id: id.to_owned(), ok: true, error: None, stopped: false, rotated: false });
        self.socket.send(Message::Text(serde_json::to_string(&done).unwrap())).await.map_err(|err| format!("closed: {err}"))
    }

    /// Lets the line take nothing more from this node, while what the hub
    /// sends is still read: every answer after it fails.
    pub async fn stop_sending(&mut self) {
        use tokio::io::AsyncWriteExt;
        self.socket.get_mut().shutdown().await.expect("the sending half is shut");
    }

    /// The next frame from the hub, or why there is none: none in time, or
    /// the line closed (`closed: ` and the reason), whether that shows as it
    /// is read or as a frame is answered.
    ///
    /// An answer the line does not take is no end of reading: the hub's
    /// close, and its reason, may be behind the frame answered. Why it was
    /// not taken is given only when no frame and no close can be read after
    /// it. A `Ping` before the close is one such end: tungstenite's own pong
    /// fails on the next read, which ends the stream, so why the answer was
    /// not taken is returned and the close's reason is still lost.
    ///
    /// Those about running a setup discussion [`Client::created`] removes
    /// ([`of_unseen_setup`]) are passed over: its making and its tools
    /// (whole or by hash) are answered as done, its turn and the orders that
    /// end it are not. A `ToolCatalog` names no thread and is never passed
    /// over, even one first sent for a setup discussion.
    pub async fn next(&mut self, within: Duration) -> Result<HubFrame, String> {
        let mut untaken: Option<String> = None;
        loop {
            let Ok(message) = tokio::time::timeout(within, self.socket.next()).await else {
                return Err(untaken.unwrap_or_else(|| "no frame in time".into()));
            };
            match message {
                Some(Ok(Message::Text(text))) => {
                    let frame: HubFrame = serde_json::from_str(&text).map_err(|err| err.to_string())?;
                    if !of_unseen_setup(&frame) {
                        return Ok(frame);
                    }
                    let id = match &frame {
                        HubFrame::CreateThread(create) => &create.id,
                        HubFrame::Tools(order) => &order.id,
                        HubFrame::ToolsRef(reference) => &reference.id,
                        _ => continue,
                    };
                    if let Err(why) = self.try_applied(id).await {
                        untaken.get_or_insert(why);
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    return Err(format!("closed: {}", frame.map(|frame| frame.reason.to_string()).unwrap_or_default()))
                }
                Some(Ok(_)) => continue,
                Some(Err(err)) => return Err(untaken.unwrap_or_else(|| format!("closed: {err}"))),
                None => return Err(untaken.unwrap_or_else(|| "closed: ".into())),
            }
        }
    }

    /// Reads frames until `wanted` picks one. Frames that ask for something
    /// are answered as done on the way.
    pub async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&HubFrame) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = self.next(left).await.unwrap_or_else(|why| panic!("waiting for {what}: {why}"));
            if let Some(found) = wanted(&frame) {
                return found;
            }
            let id = match &frame {
                HubFrame::CreateThread(create) => Some(create.id.clone()),
                HubFrame::Settings(settings) => Some(settings.id.clone()),
                HubFrame::Tools(tools) => Some(tools.id.clone()),
                _ => None,
            };
            if let Some(id) = id {
                self.applied(&id).await;
            }
        }
    }

    pub async fn close(mut self) {
        self.hang_up().await;
    }

    /// Closes its connection, its place kept for the one it dials next.
    pub async fn hang_up(&mut self) {
        let _ = self.socket.close(None).await;
    }

    /// Hands the node to a task that answers every look the hub asks for,
    /// as a real node does: with `answer`, its id filled in. Frames that ask
    /// to be acknowledged are acknowledged on the way.
    ///
    /// The hub asks a node it has just met what it has, unasked
    /// (`nodes.rs`). A test that answers one look by hand while a read
    /// waits on another can answer the hub's own instead, before the read
    /// has asked at all; the read's look then goes unanswered until the
    /// hub gives up on it. Answering them all leaves no look to pick.
    pub fn answering_looks(mut self, answer: impl Fn(&LookAround) -> FoundFrame + Send + 'static) -> Looks {
        let (count, counted) = tokio::sync::watch::channel(0usize);
        let (stop, mut stopped) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            loop {
                let frame = tokio::select! {
                    _ = &mut stopped => break,
                    frame = self.next(Duration::from_secs(24 * 3600)) => frame,
                };
                let Ok(frame) = frame else { break };
                let id = match &frame {
                    HubFrame::LookAround(look) => {
                        // Counted before it is answered: once the hub has
                        // the answer, the count already says so.
                        count.send_modify(|n| *n += 1);
                        let found = FoundFrame { id: look.id.clone(), ..answer(look) };
                        self.send(&NodeFrame::Found(found)).await;
                        None
                    }
                    HubFrame::CreateThread(create) => Some(create.id.clone()),
                    HubFrame::Settings(settings) => Some(settings.id.clone()),
                    HubFrame::Tools(tools) => Some(tools.id.clone()),
                    _ => None,
                };
                if let Some(id) = id {
                    self.applied(&id).await;
                }
            }
            self
        });
        Looks { counted, stop, task }
    }
}

/// A stand-in node answering every look ([`StandIn::answering_looks`]).
pub struct Looks {
    counted: tokio::sync::watch::Receiver<usize>,
    stop: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<StandIn>,
}

impl Looks {
    /// How many looks the node has answered so far.
    pub fn answered(&self) -> usize {
        *self.counted.borrow()
    }

    /// Waits until the node has answered `n` looks in all.
    pub async fn at_least(&mut self, n: usize, within: Duration) {
        match tokio::time::timeout(within, self.counted.wait_for(|got| *got >= n)).await.map(|got| got.is_ok()) {
            Ok(true) => {}
            Ok(false) => panic!("the stand-in node stopped after {} looks, before {n}", self.answered()),
            Err(_) => panic!("waited {within:?} for {n} looks; {} answered", self.answered()),
        }
    }

    pub async fn close(self) {
        let _ = self.stop.send(());
        self.task.await.expect("the stand-in node answered its looks").close().await;
    }
}

pub fn text_piece(thread: &ThreadId, seq: u64, block: u64, open: bool, words: &str) -> EntryFrame {
    EntryFrame {
        thread: thread.clone(),
        seq,
        at: now_ms(),
        block,
        open,
        entry: Some(EntryBody::Text { text: words.to_owned() }),
        detail: None,
        turn: None,
        ask: None,
        retract: false,
    }
}

pub fn mark_piece(thread: &ThreadId, seq: u64, turn: TurnMark) -> EntryFrame {
    EntryFrame { thread: thread.clone(), seq, at: now_ms(), block: 0, open: false, entry: None, detail: None, turn: Some(turn), ask: None, retract: false }
}

pub fn started() -> TurnMark {
    TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None }
}

pub fn ended(outcome: TurnOutcome) -> TurnMark {
    TurnMark::Ended { outcome, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None }
}

/// The acknowledgement of `seq` in `thread`, or of a later piece.
pub fn acked(frame: &HubFrame, thread: &ThreadId, seq: u64) -> Option<u64> {
    match frame {
        HubFrame::Ack(ack) if &ack.thread == thread && ack.seq >= seq => Some(ack.seq),
        _ => None,
    }
}

/// A program the hub keeps as its gateway that never connects to it: a
/// `/bin/sh` script.
#[cfg(unix)]
pub fn stand_in_gateway(scratch: &Scratch) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = scratch.dir.join("stand-in-gateway");
    std::fs::write(&path, "#!/bin/sh\nexec sleep 120\n").expect("the stand-in gateway is written");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("it runs");
    path.display().to_string()
}

/// The gateway's end of the link, connected to `hub` and welcomed.
#[cfg(unix)]
pub async fn gateway_back(hub: &HubProcess) -> pill_gateway::link::GatewayLink {
    use pill_gateway::link::{GatewayLink, LinkSettings};
    let path = hub.data.join("gateway.sock");
    tokio::task::spawn_blocking(move || GatewayLink::connect(LinkSettings { path, ..LinkSettings::default() }))
        .await
        .expect("the link's task")
        .expect("the gateway is welcomed")
}

pub fn thread_id(text: &str) -> ThreadId {
    ThreadId::parse(text).expect("a thread's id")
}

// --- the engine's local socket, as an agent's tool bridge uses it -------------

/// A plain client of the local protocol of the node's engine: one JSON
/// object for each WebSocket text message. It speaks only what an agent's
/// tool bridge speaks, with the key the engine gives a bridge.
pub struct EngineSocket {
    socket: Socket,
    next: u64,
}

impl EngineSocket {
    pub async fn connect(node: &NodeProcess) -> EngineSocket {
        Self::connect_to(node.engine_port, &node.data.join("engine").join("ipc-token-agent"), None).await
    }

    /// Connects as the tool bridge of the thread the engine knows by `serves`,
    /// with that thread's own key.
    pub async fn connect_for(node: &NodeProcess, serves: &str) -> EngineSocket {
        Self::connect_to(node.engine_port, &node.data.join("engine").join("ipc-token"), Some(serves)).await
    }

    /// The engine's answer to a dial with the key of the thread `holds` (none:
    /// the one all agents share) that names the thread `names`: the status it
    /// is refused with, or `None` where it is let in.
    pub async fn dial_as(node: &NodeProcess, holds: Option<&str>, names: &str) -> Option<u16> {
        use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Error};
        let file = if holds.is_some() { "ipc-token" } else { "ipc-token-agent" };
        let key = std::fs::read_to_string(node.data.join("engine").join(file)).expect("the engine's key");
        let key = holds.map_or_else(|| key.trim().to_owned(), |holds| key_of_thread(key.trim(), holds));
        let mut request = format!("ws://127.0.0.1:{}/", node.engine_port).into_client_request().expect("the engine's address");
        request.headers_mut().insert("Authorization", format!("Bearer {key}").parse().expect("a header value"));
        request.headers_mut().insert("x-zeron-chat", names.parse().expect("a header value"));
        match tokio_tungstenite::connect_async(request).await {
            Ok(_) => None,
            Err(Error::Http(answer)) => Some(answer.status().as_u16()),
            Err(err) => panic!("the engine's socket: {err}"),
        }
    }

    async fn connect_to(port: u16, key_file: &Path, serves: Option<&str>) -> EngineSocket {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let attempt = async {
                let key = std::fs::read_to_string(key_file).map_err(|err| err.to_string())?;
                let mut request = format!("ws://127.0.0.1:{port}/").into_client_request().map_err(|err| err.to_string())?;
                let key = serves.map_or_else(|| key.trim().to_owned(), |serves| key_of_thread(key.trim(), serves));
                let value = format!("Bearer {key}").parse().map_err(|_| "the key is not a header value".to_owned())?;
                request.headers_mut().insert("Authorization", value);
                if let Some(serves) = serves {
                    let value = serves.parse().map_err(|_| "the thread's id is not a header value".to_owned())?;
                    request.headers_mut().insert("x-zeron-chat", value);
                }
                tokio_tungstenite::connect_async(request).await.map(|(socket, _)| socket).map_err(|err| err.to_string())
            };
            match attempt.await {
                Ok(socket) => return EngineSocket { socket, next: 0 },
                Err(err) if Instant::now() >= deadline => panic!("the engine's socket: {err}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }

    /// One call. `within` is how long its answer may take.
    pub async fn call_within(&mut self, method: &str, params: Value, within: Duration) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let request = json!({ "id": id, "method": method, "params": params });
        self.socket.send(Message::Text(request.to_string())).await.map_err(|err| err.to_string())?;
        let answer = async {
            loop {
                let message = self.socket.next().await.ok_or("the engine closed its socket")?.map_err(|err| err.to_string())?;
                let Message::Text(text) = message else {
                    continue;
                };
                let reply: Value = serde_json::from_str(&text).map_err(|err| err.to_string())?;
                if reply.get("id").and_then(Value::as_u64) != Some(id) {
                    continue;
                }
                if let Some(err) = reply.get("err") {
                    return Err(err.to_string());
                }
                return Ok(reply.get("ok").or_else(|| reply.get("item")).cloned().unwrap_or(Value::Null));
            }
        };
        let answer = tokio::time::timeout(within, answer).await.map_err(|_| format!("{method}: no answer"))?;
        // A stream goes on after its first item: tell the engine to stop it.
        let _ = self.socket.send(Message::Text(json!({ "id": id, "cancel": true }).to_string())).await;
        answer
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.call_within(method, params, Duration::from_secs(30)).await
    }

    /// The engine's row for the thread titled `title`.
    pub async fn thread_titled(&mut self, title: &str) -> Option<Value> {
        match self.call("WatchChats", json!({ "changes": true })).await {
            Ok(Value::Array(rows)) => rows.into_iter().find(|row| row.get("title").and_then(Value::as_str) == Some(title)),
            other => panic!("the engine's list of threads: {other:?}"),
        }
    }
}

/// The engine's key for the thread `chat` alone, as its `ipc_auth::chat_token`
/// makes it from the engine's full one.
fn key_of_thread(full: &str, chat: &str) -> String {
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, full.as_bytes());
    let proof = ring::hmac::sign(&key, format!("zeron-agent-chat-v1\0{chat}").as_bytes());
    format!("zchat1.{}.{}", hex(chat.as_bytes()), hex(proof.as_ref()))
}

/// An id in the engine's own shape, made from what it is for.
pub fn uuid_like(a: &str, b: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (a, b).hash(&mut hasher);
    let n = hasher.finish();
    format!("{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", n as u32, (n >> 32) as u16, (n >> 48) as u16 & 0xfff, n as u16 & 0xfff, n & 0xffff_ffff_ffff)
}

/// What an agent's tool bridge does when its agent starts another thread:
/// it says which thread it serves, makes the new thread under that one,
/// names it, and gives it its task. The call that gives a task is answered
/// when the hub has allowed or refused the run, or the turn that asked has
/// ended.
pub struct Asker {
    bridge: EngineSocket,
    parent: String,
    device: String,
    folder: PathBuf,
}

impl Asker {
    /// The bridge of the thread the engine holds under `title`.
    pub async fn of(node: &NodeProcess, dir: &Path, title: &str) -> Asker {
        let mut engine = EngineSocket::connect(node).await;
        let row = engine.thread_titled(title).await.expect("the engine holds the thread under its title");
        let parent = row["id"].as_str().expect("the engine's id of the thread").to_owned();
        let device = engine.call("LocalDevice", json!({})).await.expect("the engine's device")["deviceId"].as_str().unwrap_or_default().to_owned();
        let bridge = EngineSocket::connect_for(node, &parent).await;
        let folder = dir.join("helper-folder");
        std::fs::create_dir_all(&folder).expect("a folder for helpers");
        Asker { bridge, parent, device, folder }
    }

    /// The engine's id of the thread served.
    pub fn serves(&self) -> &str {
        &self.parent
    }

    fn run(&self, chat: &str, prompt: &str) -> Value {
        json!({ "chatId": chat, "command": { "kind": "run", "messageId": uuid_like(chat, prompt),
            "request": { "prompt": prompt, "harness": STAND_IN, "model": null, "reasoning": null, "cwd": self.folder,
                         "sandbox": "workspace-write", "autoApprove": true, "resume": null } } })
    }

    /// Makes a thread under the one served, names it and gives it its
    /// task. What the call that gives the task came to.
    pub async fn start(&mut self, chat: &str, title: &str, prompt: &str, within: Duration) -> Result<Value, String> {
        let config = json!({ "harness": STAND_IN, "model": null, "reasoning": null, "sandbox": "workspace-write" });
        let make = json!({ "op": "createChat", "chatId": chat, "deviceId": self.device, "cwd": self.folder, "config": config,
                           "parentChatId": self.parent, "childKind": "subagent" });
        self.bridge.call("Mutate", make).await?;
        self.bridge.call("Mutate", json!({ "op": "renameChat", "chatId": chat, "title": title })).await?;
        let run = self.run(chat, prompt);
        self.bridge.call_within("QueueCommand", run, within).await
    }

    /// Gives a thread there is already another task.
    pub async fn again(&mut self, chat: &str, prompt: &str, within: Duration) -> Result<Value, String> {
        let run = self.run(chat, prompt);
        self.bridge.call_within("QueueCommand", run, within).await
    }

    /// The engine's id of the question `chat` waits on, if any does.
    pub async fn pending(&mut self, chat: &str) -> Option<String> {
        let list = self.bridge.call("WatchDocMessages", json!({ "chatId": chat, "window": { "limit": 1 } })).await.expect("the engine's list of the thread");
        list["window"]["pendingInput"]["requestId"].as_str().map(str::to_owned)
    }

    /// Answers the question `request` of a thread: each of its questions' ids,
    /// with what is chosen.
    pub async fn answer(&mut self, chat: &str, request: &str, answers: &[(&str, &[&str])], within: Duration) -> Result<Value, String> {
        let answers: Vec<Value> = answers.iter().map(|(question, labels)| json!({ "questionId": question, "labels": labels })).collect();
        let command = json!({ "kind": "respondInput", "requestId": request, "answers": answers });
        self.bridge.call_within("QueueCommand", json!({ "chatId": chat, "command": command }), within).await
    }

    /// Stops a thread's turn.
    pub async fn stop(&mut self, chat: &str, within: Duration) -> Result<Value, String> {
        self.bridge.call_within("QueueCommand", json!({ "chatId": chat, "command": { "kind": "interrupt" } }), within).await
    }
}

// --- a harness's side of the tool protocol ---------------------------------

/// What the node gives a thread's harness to reach the node's own tool
/// server: where it listens and the thread's key. Read from the node's
/// store through a connection that cannot write. `None` until the thread
/// has had a run.
pub fn tool_server_of(node: &NodeProcess, thread: &str) -> Option<(String, String)> {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let at: String = db.query_row("SELECT value FROM meta WHERE key = 'tools_at'", [], |row| row.get(0)).ok()?;
    let key = db.query_row("SELECT tools_key FROM threads WHERE thread = ?1", [thread], |row| row.get::<_, Option<String>>(0)).ok().flatten()?;
    Some((at, key))
}

/// A stand-in for a harness's side of the tool protocol. It starts
/// the node's tool server as a harness does, the node's own executable with
/// `tools`, and speaks to it over its input and output.
pub struct ToolClient {
    _child: tokio::process::Child,
    input: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
    next: u64,
}

impl ToolClient {
    /// Starts the server for `thread` and says hello.
    pub async fn start(node: &NodeProcess, thread: &str) -> ToolClient {
        use tokio::io::AsyncBufReadExt;
        let deadline = Instant::now() + Duration::from_secs(20);
        let (at, key) = loop {
            match tool_server_of(node, thread) {
                Some(found) => break found,
                None if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
                None => panic!("the node made no tool server for {thread}"),
            }
        };
        let mut command = tokio::process::Command::new(node_program());
        for (name, _) in std::env::vars() {
            if name.starts_with("ZERON_") || name.starts_with("PILL_") {
                command.env_remove(name);
            }
        }
        // A lowered stack is for this test's threads, not the node's.
        command.env_remove("RUST_MIN_STACK");
        let mut child = command
            .arg("tools")
            .env("PILL_TOOLS_AT", at)
            .env("PILL_TOOLS_KEY", key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("the node's tool server starts");
        let input = child.stdin.take().expect("its input");
        let lines = tokio::io::BufReader::new(child.stdout.take().expect("its output")).lines();
        let mut client = ToolClient { _child: child, input, lines, next: 0 };
        let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "a-stand-in-harness", "version": "0" } });
        let said = client.request("initialize", hello).await.expect("the node's tool server answers a hello");
        assert!(!said["capabilities"]["tools"].is_null(), "not the hello of a tool server: {said}");
        client.write(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;
        client
    }

    async fn write(&mut self, message: Value) {
        use tokio::io::AsyncWriteExt;
        let mut line = serde_json::to_vec(&message).expect("a message as JSON");
        line.push(b'\n');
        self.input.write_all(&line).await.expect("the tool server takes a line");
        self.input.flush().await.expect("the tool server takes a line");
    }

    /// One request: its result, or its error as text.
    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await;
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
            let line = tokio::time::timeout(left, self.lines.next_line())
                .await
                .map_err(|_| format!("the tool server said nothing about `{method}`"))?
                .map_err(|err| err.to_string())?
                .ok_or("the tool server ended")?;
            let message: Value = serde_json::from_str(&line).map_err(|err| format!("{err}: {line}"))?;
            // Notices come in between; an answer carries the request's id.
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return match message.get("error") {
                Some(error) => Err(error.to_string()),
                None => Ok(message["result"].clone()),
            };
        }
    }

    /// The tools the server lists, as it lists them.
    pub async fn list(&mut self) -> Vec<Value> {
        let listed = self.request("tools/list", json!({})).await.expect("the list of tools");
        listed["tools"].as_array().cloned().expect("a list")
    }

    /// One call: the text the tool returned, or the text of its error.
    pub async fn call(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        let result = self.request("tools/call", json!({ "name": tool, "arguments": arguments })).await.expect("a call is answered with a result, failed or not");
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_owned();
        if result["isError"].as_bool().unwrap_or(false) {
            Err(text)
        } else {
            Ok(text)
        }
    }
}

/// Stages `profile` signed in on a hub run in the test's own process, as a
/// check of it that passed would: a new profile whose way in signs in
/// starts unchecked, never used until a check passes
/// (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`).
pub async fn signed_in(hub: &pill_hub::Hub, profile: &str) {
    let profile: pill_proto::IntegrationProfileId = profile.parse().unwrap_or_else(|_| panic!("a profile's id: {profile}"));
    let checked = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(profile.clone(), pill_proto::ProfileAuthState::Ok, None));
    hub.record.hub(format!("test-signed-in:{profile}"), checked).await.unwrap_or_else(|why| panic!("{profile} not signed in: {why:?}"));
}

/// Connects `integration` on `node`, on a hub run in the test's own process,
/// as one connected before it was held back
/// (`pill_hub::integrations::HIDDEN_BUILT_IN_INTEGRATIONS`): straight to the
/// record, past the way in that refuses it a new connection now.
pub async fn connected_before(hub: &pill_hub::Hub, integration: &str, node: &str) {
    let owner = hub.record.read(|store| Ok(store.all::<pill_proto::Member>()?.into_iter().find(|m| m.role == pill_proto::MemberRole::Owner).map(|m| m.id))).await.unwrap().expect("an owner");
    let mut connect: pill_proto::IntegrationConnect = serde_json::from_value(json!({ "integration_id": integration, "default_node": node })).unwrap();
    pill_hub::integrations::connect_tiers_in(pill_hub::integrations::catalog(), &mut connect);
    let envelope = pill_proto::Envelope::new(format!("test-connected-before:{integration}"), pill_proto::Actor::Member { member: owner }, pill_proto::Command::IntegrationConnect(connect));
    hub.record.apply(envelope).await.unwrap_or_else(|why| panic!("{integration} not connected: {why:?}"));
}

/// The most a welcomed node is given to be said connected: a safety net
/// for a machine under load, not a measure of anything.
pub const CONNECTED_WITHIN: Duration = Duration::from_secs(30);

/// Waits until the hub says `node` is connected (`Nodes::connected_now`),
/// on a hub run in the test's own process.
///
/// Not merely until its line takes frames (`Outbox::connected`): its files'
/// and skills' gates are noted before the line is put, in one step
/// (`note_and_put`), but the hub then looks once more whether the node is
/// still let in (`still_in`), and only after that shows it connected. What
/// `Nodes` says of it (its features, its sandbox, what it carries) is set in
/// that last step, so a call that asks `Nodes` in between finds it away, or
/// as its last connection left it.
///
/// Nodes only, never a cloud sandbox's link: `Nodes::connected_now` never
/// lists a link (`Nodes::with_now` keeps nothing of one among the nodes),
/// so waiting here on a link panics after [`CONNECTED_WITHIN`]. Wait on a
/// link with `outbox().connected` or `Nodes::says`, as `sandbox_threads.rs`
/// does.
pub async fn said_connected(hub: &pill_hub::Hub, node: &NodeId) {
    said_connected_when(hub, node, "connected", |_| true).await;
}

/// [`said_connected`], and `ready` of what the hub says of its nodes, both
/// in the same poll: for a node that comes back saying something else, which
/// may still show connected as its last connection said it. One that times
/// out says which of the two it was still waiting for, `ready` by `what`:
/// the feature it waits for, or a few words.
pub async fn said_connected_when(hub: &pill_hub::Hub, node: &NodeId, what: &str, ready: impl Fn(&pill_hub::nodes::Nodes) -> bool) {
    let deadline = tokio::time::Instant::now() + CONNECTED_WITHIN;
    let mut seen = false;
    loop {
        let connected = hub.nodes.connected_now().iter().any(|(id, _)| id == node);
        if connected && ready(&hub.nodes) {
            return;
        }
        seen |= connected;
        if tokio::time::Instant::now() >= deadline {
            let why = match (connected, seen) {
                (true, _) => format!("is said to be connected, but never met `{what}`"),
                (false, true) => format!("was said to be connected, but never met `{what}` and is not connected now"),
                (false, false) => "was never said to be connected".to_owned(),
            };
            panic!("{node} {why}, within {CONNECTED_WITHIN:?}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Waits until the hub shows `node` connected: [`said_connected`], for a
/// hub run as a process of its own, asked as any client may.
///
/// A node's welcome is sent before the hub notes what it said it takes, so
/// a call gated on that (its own skill folders, its storage) made right
/// after the welcome may be refused as if it were away or ran an older
/// pill.dev. What it takes is noted before it is shown connected.
pub fn shown_connected(client: &mut Client, node: &str) {
    wait(&format!("node {node}, shown connected"), SOON, || {
        let nodes = client.get("nodes", json!({}));
        nodes["nodes"].as_array()?.iter().any(|row| row["id"] == node && row["connected"] == true).then_some(())
    });
}

/// Waits until the hub no longer says `node` is connected: the other way
/// round from [`said_connected`], after its line is closed. As there, nodes
/// only: a cloud sandbox's link is never listed, so it is gone at once.
pub async fn said_gone(hub: &pill_hub::Hub, node: &NodeId) {
    let deadline = tokio::time::Instant::now() + CONNECTED_WITHIN;
    while hub.nodes.connected_now().iter().any(|(id, _)| id == node) {
        assert!(tokio::time::Instant::now() < deadline, "{node} is still said to be connected, {CONNECTED_WITHIN:?} on");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// What a machine answers to an order for a run's `input_files`: a page of a
/// folder or a piece of a file, read off the disk by the node's own code,
/// held to what the hub sent with it (its places, the threads it may see)
/// and, for a path that is not absolute, to `own`, the folder that machine
/// gave the thread. None for any other order. The hub never asks for more
/// than the thread itself may read there.
pub fn reads_inputs(own: Option<&Path>, thread: &ThreadId, frame: &HubFrame) -> Option<NodeFrame> {
    let held = |unrestricted: bool, of: &Option<ThreadId>, allowed: &Option<Vec<String>>| {
        assert!(!unrestricted, "never any file of the machine: {frame:?}");
        assert_eq!(of.as_ref(), Some(thread));
        assert_eq!(allowed.as_deref(), Some(&[thread.to_string()][..]), "held to the threads it sees");
        pill_files::Walls::of(Path::new("/no-such-node-data"), allowed.as_deref().unwrap_or_default())
    };
    let placed = |path: &str| match own {
        Some(own) if !path.starts_with('/') => own.join(path).to_string_lossy().into_owned(),
        _ => path.to_owned(),
    };
    match frame {
        HubFrame::ListFolder(order) => {
            let walls = held(order.unrestricted, &order.thread, &order.allowed_threads);
            let asked = pill_proto::wire::ListFolder { path: placed(&order.path), ..order.clone() };
            Some(NodeFrame::FolderPage(pill_files::list_in_walled(&asked, own, None, Some(&walls))))
        }
        HubFrame::ReadFile(order) => {
            let walls = held(order.unrestricted, &order.thread, &order.allowed_threads);
            let asked = pill_proto::wire::ReadFile { path: placed(&order.path), ..order.clone() };
            Some(NodeFrame::FilePiece(pill_files::read_in_walled(&asked, own, None, Some(&walls))))
        }
        _ => None,
    }
}

/// The token every run's files are staged under by [`InputsTaken`].
pub const INPUTS_TOKEN: &str = "00112233445566778899aabbccddeeff";

/// The files a stand-in machine is given for a run, as its order carries
/// them or staged first.
#[derive(Default)]
pub struct InputsTaken {
    pub files: std::collections::BTreeMap<String, Vec<u8>>,
    /// Those that came whole, held to their SHA-256.
    whole: std::collections::BTreeSet<String>,
    pub pieces: usize,
    pub released: bool,
}

impl InputsTaken {
    /// The answer to an order that stages a piece or lets go of them; none
    /// for any other.
    pub fn take(&mut self, op: &pill_proto::integrations_exec::IntegrationOp) -> Option<pill_proto::integrations_exec::IntegrationResult> {
        use base64::Engine as _;
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, EXEC_INPUT_PIECE_MOST};
        use sha2::Digest as _;
        match op {
            IntegrationOp::StageInputPiece { token, path, offset, base64, last, sha256 } => {
                assert_eq!(token.as_deref(), (self.pieces > 0).then_some(INPUTS_TOKEN));
                self.pieces += 1;
                let piece = base64::engine::general_purpose::STANDARD.decode(base64).unwrap();
                assert!(piece.len() <= EXEC_INPUT_PIECE_MOST && !self.whole.contains(path));
                let file = self.files.entry(path.clone()).or_default();
                assert_eq!(*offset, file.len() as u64, "{path}: each piece in turn");
                file.extend(piece);
                let sha: String = sha2::Sha256::digest(&*file).iter().map(|b| format!("{b:02x}")).collect();
                assert_eq!(sha256.as_deref(), last.then_some(sha.as_str()), "{path}");
                if *last {
                    self.whole.insert(path.clone());
                }
                Some(IntegrationResult::InputStaged { token: INPUTS_TOKEN.into(), bytes: self.files.values().map(|file| file.len() as u64).sum() })
            }
            IntegrationOp::ReleaseInputSpool { token } => {
                assert_eq!(token, INPUTS_TOKEN);
                self.released = true;
                Some(IntegrationResult::InputReleased)
            }
            IntegrationOp::Exec { input_files, input_spool, .. } => {
                assert_eq!(input_spool.as_deref(), (self.pieces > 0).then_some(INPUTS_TOKEN));
                assert_eq!(self.whole.len(), self.files.len(), "every file whole before the run");
                assert!(input_files.is_empty() || self.pieces == 0, "in the order or staged, never both");
                for file in input_files {
                    self.files.insert(file.path.clone(), base64::engine::general_purpose::STANDARD.decode(&file.base64).unwrap());
                }
                None
            }
            _ => None,
        }
    }
}

/// Files made under `root`, folders and all.
pub fn made_under(root: &Path, files: &[(&str, &[u8])]) {
    for (path, bytes) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
}

/// The hub says `node`'s machine can run an Isolated VM.
pub fn has_a_vm(node: &NodeId) -> pill_proto::Command {
    let report = pill_proto::vm::VmReport {
        available: true,
        reason: None,
        driver: pill_proto::vm::VmDriverKind::VirtualizationFramework,
        settings: pill_proto::vm::VmSettings::default(),
        active: Vec::new(),
    };
    pill_proto::Command::HubNodeVmReported(pill_proto::command::NodeVmReported { node: node.clone(), report })
}
