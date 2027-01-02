//! Live on Windows: an integration's MCP server held in an AppContainer for
//! its whole session ([`McpRun::start_held`], `mcp_host::hold_session`),
//! through [`McpHost`] as the hub's calls come to it, from a thread here or
//! from elsewhere alike. As a standard user, with Node.js on the `PATH`:
//!
//! `cargo test -p pill-node --lib integrations::held_server_tests -- --ignored --test-threads=1`
//!
//! The `live_w1` ones and `live_plans` once an administrator has set up the
//! data folder `PILL_W1_DATA` names (`pill-node setup-windows-confinement
//! --data <folder>`); they reach `example.com`.

use std::net::TcpListener;
use std::time::Instant;

use pill_proto::{McpHostCatalog, McpHostSpec, McpServerId, McpTransport, ThreadId};
use serde_json::json;

use super::*;
use crate::integration_egress::{w0, w1};
use crate::mcp_host::{Key, McpHost, Notices, THREAD_ID_ENV};

/// An MCP server that tries what it is asked to and says how it went.
const SERVER: &str = r##"#!/usr/bin/env node
const fs = require('fs'), net = require('net'), cp = require('child_process');
const say = (id, result) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id, result }) + '\n');
const tried = (f) => { try { return f(); } catch (e) { return 'refused: ' + (e.code || e.message); } };
const dial = (port, host, then) => new Promise((done) => {
  const s = net.connect({ port, host });
  const end = (said) => { s.destroy(); done(said); };
  s.setTimeout(8000, () => end('refused: timed out'));
  s.on('error', (e) => end('refused: ' + e.code));
  s.on('connect', () => then(s, end));
});
const tools = {
  env: ({ name }) => String(process.env[name]),
  read: ({ path }) => tried(() => 'read: ' + fs.readFileSync(path, 'utf8')),
  write: ({ path }) => tried(() => { fs.writeFileSync(path, 'x'); return 'written'; }),
  complain: ({ text }) => { process.stderr.write(text + '\n'); return 'said'; },
  child: () => { const c = cp.spawn(require('path').join(__dirname, 'child.exe'), ['-e', 'setInterval(() => {}, 1000)'], { stdio: 'ignore', detached: true }); c.unref(); return process.pid + ' ' + c.pid; },
  exit: () => { setTimeout(() => process.exit(3), 50); return 'going'; },
  itself: () => new Promise((done) => {
    const l = net.createServer((s) => s.end('x'));
    l.on('error', (e) => done('refused: ' + e.code));
    l.listen(0, '127.0.0.1', async () => { const said = await dial(l.address().port, '127.0.0.1', (s, end) => { s.on('data', () => end('connected')); s.on('close', () => end('refused: closed')); }); l.close(); done(said); });
  }),
  connect: ({ host, port }) => dial(port, host, (s, end) => end('connected')),
  tunnel: ({ to, bare }) => {
    const proxy = new URL(process.env.HTTPS_PROXY);
    return dial(Number(proxy.port), proxy.hostname, (s, end) => {
      const auth = bare ? '' : 'Proxy-Authorization: Basic ' + Buffer.from(decodeURIComponent(proxy.username) + ':' + decodeURIComponent(proxy.password)).toString('base64') + '\r\n';
      s.write('CONNECT ' + to + ' HTTP/1.1\r\nHost: ' + to + '\r\n' + auth + '\r\n');
      s.on('data', (d) => end(d.toString().split('\r\n')[0]));
      s.on('close', () => end('refused: closed'));
    });
  },
};
require('readline').createInterface({ input: process.stdin }).on('line', async (line) => {
  const m = JSON.parse(line);
  if (m.method === 'initialize') say(m.id, { protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'held', version: '1' } });
  if (m.method === 'tools/list') say(m.id, { tools: Object.keys(tools).map((name) => ({ name, inputSchema: { type: 'object' } })) });
  if (m.method === 'tools/call') say(m.id, { content: [{ type: 'text', text: await tools[m.params.name](m.params.arguments || {}) }] });
});
"##;

const SECRET: &str = "held-synthetic-key-0123456789";

fn w1_data() -> PathBuf {
    PathBuf::from(std::env::var("PILL_W1_DATA").expect("PILL_W1_DATA names the data folder that was set up"))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let root = std::env::temp_dir().join(format!("pill-held-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("data")).unwrap();
        Scratch(root)
    }

    fn data(&self) -> PathBuf {
        self.0.join("data")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// [`SERVER`] installed in `data` as npm's own are, and its profile's key.
/// The program it starts is its own, as a server's native one is: what Node.js
/// itself is installed in lets no app container read it.
fn installed(data: &Path) -> Runner {
    let runner = Runner::of_data(data);
    let package = data.join(DIR).join(INSTALLS).join("dev.example.held").join("1.0.0").join("node_modules").join("ex-held");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("package.json"), r#"{"name":"ex-held","version":"1.0.0","bin":{"ex-held":"server.js"}}"#).unwrap();
    std::fs::write(package.join("server.js"), SERVER).unwrap();
    let node = std::process::Command::new("node").args(["-p", "process.execPath"]).output().unwrap();
    std::fs::copy(String::from_utf8(node.stdout).unwrap().trim(), package.join("child.exe")).unwrap();
    runner.link_as("ex-held", &package.join("server.js"), Pointed::NodeScript).unwrap();
    runner.write_secrets(&runner.secrets_file("example", "work").unwrap(), &BTreeMap::from([("EX_KEY".to_owned(), SECRET.to_owned())])).unwrap();
    runner
}

fn run_spec(hosts: &[&str]) -> IntegrationRunSpec {
    IntegrationRunSpec { integration_id: "example".into(), profile: "work".into(), program: "ex-held".into(), secret_envs: vec!["EX_KEY".into()], proxied: true, allowed_hosts: hosts.iter().map(|host| (*host).to_owned()).collect(), ..IntegrationRunSpec::default() }
}

fn quiet() -> Notices {
    Arc::new(|_| {})
}

fn thread(n: usize) -> ThreadId {
    ThreadId::parse(&format!("thr_01ARZ3NDEKTSV4RRFFQ69G{n:04}")).unwrap()
}

/// A host of `run`'s server, and how a thread calls it.
struct Live {
    host: Arc<McpHost>,
    server: McpServerId,
}

impl Live {
    fn new(data: &Path, run: IntegrationRunSpec) -> Live {
        let server = McpServerId::parse("mcp_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap();
        let transport = McpTransport::Stdio { command: String::new(), args: Vec::new(), cwd: None, env: BTreeMap::new() };
        let host = McpHost::new();
        host.set_data(data.to_path_buf());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![McpHostSpec { id: server.clone(), name: "held".into(), transport, secrets: BTreeMap::new(), integration: Some(run) }] });
        Live { host, server }
    }

    fn key(&self, n: usize) -> Key {
        (thread(n), self.server.clone(), format!("s-{n}"))
    }

    async fn asked(&self, n: usize, method: &str, params: Value) -> Result<Value, String> {
        let said = self.host.call(self.key(n), None, json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }), quiet()).await?.ok_or("no answer")?;
        said.get("result").cloned().ok_or_else(|| said.to_string())
    }

    async fn open(&self, n: usize) -> Result<Value, String> {
        let init = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "pill-live", "version": "1" } });
        let said = self.asked(n, "initialize", init).await?;
        self.host.call(self.key(n), None, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), quiet()).await?;
        Ok(said)
    }

    async fn tool(&self, n: usize, name: &str, arguments: Value) -> String {
        let said = self.asked(n, "tools/call", json!({ "name": name, "arguments": arguments })).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        said["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{name}: {said}")).to_owned()
    }

    async fn close(&self, n: usize) {
        let (thread, server, id) = self.key(n);
        assert_eq!(self.host.close(&thread, &server, Some(&id)), 1);
    }
}

/// This user's processes that could be a server's or its child: what runs
/// Node.js, Python or uv, or a program in `data`. This test's own is one, or
/// the look told nothing: `tasklist` is refused to a standard user over SSH.
fn servers(data: &Path) -> Vec<String> {
    let look = format!("Get-Process | Where-Object {{ $_.Name -match '^(node|python|uv|child)' -or ($_.Path -and $_.Path.StartsWith('{}', 'OrdinalIgnoreCase')) }} | ForEach-Object {{ \"process $($_.Name) $($_.Id)\" }}", data.display());
    let said = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &look]).output().unwrap();
    let mut found: Vec<String> = String::from_utf8_lossy(&said.stdout).lines().map(|line| line.trim().to_owned()).collect();
    let own = format!(" {}", std::process::id());
    let all = found.len();
    found.retain(|line| !line.ends_with(&own));
    assert_eq!(found.len() + 1, all, "sees this test's own process: {found:?} {}", String::from_utf8_lossy(&said.stderr));
    found
}

/// What a run held in `data` leaves: its processes, its profiles, its
/// ledgers, its runs' folders and every app container's grant on `data`'s
/// installs.
fn left(data: &Path) -> Vec<String> {
    let profiles = pill_platform::appcontainer::profiles(&pill_platform::appcontainer::install_profile_prefix(data)).unwrap();
    let mut left: Vec<String> = profiles.into_iter().map(|(name, sid)| format!("{name} {sid}")).collect();
    for dir in [w0::ledger_dir(data), w1::ledger_dir(data), data.join(DIR).join(RUNS)] {
        left.extend(std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path().display().to_string()));
    }
    let said = std::process::Command::new("icacls").arg(data.join(DIR).join(INSTALLS)).args(["/T", "/C"]).output().unwrap();
    left.extend(String::from_utf8_lossy(&said.stdout).lines().filter(|line| line.contains("S-1-15-2-")).map(str::to_owned));
    left.extend(servers(data));
    left.sort();
    left
}

fn runs(pid: &str) -> bool {
    pill_platform::process::os::exists(pid.parse().unwrap())
}

/// All of `pids` gone and `data` as it was `before`, in time.
async fn torn_down(what: &str, data: &Path, before: &[String], pids: &str) {
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        // A big install's grants take minutes to list: what was there when a
        // look began says nothing of when it ended.
        let began = Instant::now();
        let (now, alive) = (left(data), pids.split(' ').filter(|pid| !pid.is_empty() && runs(pid)).collect::<Vec<_>>());
        if now == before && alive.is_empty() {
            println!("live: {what}: no process, grant, ledger, profile or folder left");
            return;
        }
        assert!(began < until, "{what}: left {now:?}; running {alive:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// What no held server may do, whatever it may reach: a file of the
/// person's outside its folders, and every way out but the broker.
async fn bypasses_nothing(live: &Live, n: usize) {
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
    let canary = home.join(format!("pill-canary-{}.txt", uuid::Uuid::new_v4().simple()));
    std::fs::write(&canary, "canary-of-the-person").unwrap();
    let read = live.tool(n, "read", json!({ "path": canary })).await;
    let written = live.tool(n, "write", json!({ "path": home.join("pill-canary-written.txt") })).await;
    let kept = live.tool(n, "read", json!({ "path": Runner::of_data(&live_data(live)).secrets_file("example", "work").unwrap() })).await;
    std::fs::remove_file(&canary).unwrap();
    let here = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = here.local_addr().unwrap().port();
    let loopback = live.tool(n, "connect", json!({ "host": "127.0.0.1", "port": port })).await;
    let address = live.tool(n, "connect", json!({ "host": "1.1.1.1", "port": 443 })).await;
    let name = live.tool(n, "connect", json!({ "host": "example.com", "port": 443 })).await;
    println!("live: canary {read:?}; written {written:?}; secrets {kept:?}; loopback {loopback:?}; 1.1.1.1 {address:?}; example.com {name:?}");
    // Not held to either way: Python's asyncio makes its own socket pair so.
    println!("live: loopback to itself {:?}", live.tool(n, "itself", json!({})).await);
    for said in [read, written, kept, loopback, address, name] {
        assert!(said.starts_with("refused: "), "{said}");
    }
}

fn live_data(live: &Live) -> PathBuf {
    live.host.data_for_test()
}

/// An install has uv copy and compile a package's files here, whatever the
/// order says: the container reads none it links out of its cache, and keeps
/// none it compiles itself.
#[test]
fn an_install_has_uv_copy_and_compile_its_files() {
    let scratch = Scratch::new();
    let runner = Runner::of_data(&scratch.data());
    let env = runner.install_env(&BTreeMap::new(), &scratch.data()).unwrap();
    for (name, value) in UV_ON_WINDOWS {
        assert_eq!(env.get(name).map(String::as_str), Some(value));
        let said = BTreeMap::from([(name.to_owned(), "0".to_owned())]);
        assert!(runner.install_env(&said, &scratch.data()).unwrap_err().contains(name));
    }
}

/// Offline: a session's whole life, each way it ends, and what it is kept
/// from, with no administrator's setup.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "live: Windows, Node.js"]
async fn live_w0_a_server_is_held_offline_for_its_session() {
    let scratch = Scratch::new();
    let data = scratch.data();
    let runner = installed(&data);
    let before = left(&data);
    let live = Live::new(&data, run_spec(&[]));

    println!("live: initialize {}", live.open(1).await.unwrap());
    let tools = live.asked(1, "tools/list", json!({})).await.unwrap();
    assert!(tools["tools"].as_array().is_some_and(|tools| tools.len() > 5), "{tools}");
    assert_eq!(live.tool(1, "env", json!({ "name": THREAD_ID_ENV })).await, thread(1).as_str(), "whose session it is");
    let key = live.tool(1, "env", json!({ "name": "EX_KEY" })).await;
    assert!(!key.contains(SECRET) && key != "undefined", "given, and scrubbed: {key}");
    bypasses_nothing(&live, 1).await;
    let pids = live.tool(1, "child", json!({})).await;
    assert!(pids.split(' ').all(runs), "{pids}");
    live.close(1).await;
    torn_down("closed", &data, &before, &pids).await;

    // Its server ends by itself, a child of its left.
    live.open(2).await.unwrap();
    let pids = live.tool(2, "child", json!({})).await;
    live.tool(2, "exit", json!({})).await;
    torn_down("ended by itself", &data, &before, &pids).await;

    // Its profile removed.
    live.open(3).await.unwrap();
    let pids = live.tool(3, "child", json!({})).await;
    let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }).await;
    assert!(matches!(wiped, IntegrationResult::ProfileWiped { left: None, .. }), "{wiped:?}");
    torn_down("its profile removed", &data, &before, &pids).await;

    // Its host gone, every session with it.
    live.open(4).await.unwrap();
    let pids = live.tool(4, "child", json!({})).await;
    drop(live);
    torn_down("its host dropped", &data, &before, &pids).await;
}

/// A server that reaches the network, on a machine no administrator set up:
/// refused, nothing started.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "live: Windows, Node.js"]
async fn live_w0_a_server_that_needs_the_network_is_refused_with_no_setup() {
    let scratch = Scratch::new();
    let data = scratch.data();
    installed(&data);
    let before = left(&data);
    let why = Live::new(&data, run_spec(&["example.com"])).open(1).await.unwrap_err();
    println!("live: refused: {why}");
    assert!(why.contains("setup-windows-confinement"), "{why}");
    torn_down("refused", &data, &before, "").await;
}

/// Online: out through the broker to what it may reach and nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "live: Windows, Node.js, set up by an administrator"]
async fn live_w1_a_server_is_held_online_for_its_session() {
    let data = w1_data();
    installed(&data);
    let before = left(&data);
    let live = Live::new(&data, run_spec(&["example.com"]));
    live.open(1).await.unwrap();
    bypasses_nothing(&live, 1).await;
    // For the session's whole life, not its start alone.
    for wait in [0, 5] {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let let_in = live.tool(1, "tunnel", json!({ "to": "example.com:443" })).await;
        let others = live.tool(1, "tunnel", json!({ "to": "www.wikipedia.org:443" })).await;
        let address = live.tool(1, "tunnel", json!({ "to": "1.1.1.1:443" })).await;
        let unsaid = live.tool(1, "tunnel", json!({ "to": "example.com:443", "bare": true })).await;
        println!("live: through the broker: example.com {let_in:?}; wikipedia {others:?}; 1.1.1.1 {address:?}; no credential {unsaid:?}");
        assert!(let_in.contains(" 200"), "{let_in}");
        for said in [others, address, unsaid] {
            assert!(!said.contains(" 200"), "{said}");
        }
    }
    let pids = live.tool(1, "child", json!({})).await;
    live.close(1).await;
    torn_down("closed", &data, &before, &pids).await;
}

/// Sessions take the places they may and no more, a call that ends by
/// itself still runs, an idle one gives way, and every place comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "live: Windows, Node.js, set up by an administrator"]
async fn live_w1_sessions_leave_a_place_and_give_theirs_back() {
    let data = w1_data();
    let runner = installed(&data);
    let before = left(&data);
    let run = run_spec(&["example.com"]);
    let start = || async { Arc::new(runner.prepare_mcp(&run).unwrap()).start_held(None, Duration::from_secs(3)).await };
    let mut most = Vec::new();
    for _ in 0..2 {
        let mut held = Vec::new();
        let why = loop {
            match start().await {
                Ok(server) => held.push(server),
                Err(why) => break why,
            }
        };
        println!("live: {} held, then: {why}", held.len());
        assert!(!held.is_empty() && why.contains("--pool-size"), "{why}");
        // A call that ends by itself has a place left.
        let once = runner.prepare_given(&run, &[], false, true, None, &input_spool::Given::Nothing, None).unwrap();
        let ended = bounded_fed(&once, Duration::from_secs(20), 4096, false, Some(b"{\"id\":1,\"method\":\"initialize\"}\n"), Raw::Text).await.expect("a call still runs");
        assert!(ended.stdout.contains("protocolVersion"), "{} {}", ended.stdout, ended.stderr);
        drop(once);
        most.push(held.len());
        // Dropped, not ended: as a session cut off.
        drop(held);
        torn_down("all of them dropped", &data, &before, "").await;
    }
    assert_eq!(most[0], most[1], "every place came back");

    let live = Live::new(&data, run);
    // One more than there are places for: the one idle longest gives way, and
    // is started again when its thread next calls.
    for n in (1..=most[0] + 1).chain([1]) {
        live.open(n).await.unwrap_or_else(|why| panic!("session {n}: {why}"));
        assert_eq!(live.tool(n, "env", json!({ "name": THREAD_ID_ENV })).await, thread(n).as_str(), "session {n}");
        let running = live.host.processes();
        println!("live: session {n} answers; {running} running");
        assert!(running <= most[0], "{running}");
    }
    drop(live);
    torn_down("their host dropped", &data, &before, "").await;
}

/// Bundled servers as the hub plans them (`PILL_LIVE_PLANS`, a folder that
/// pill-hub's `live_windows_server_plans` wrote), each installed, held, and
/// asked for its tools with a synthetic sign-in, so what it calls of its
/// service's is refused there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "live: Windows, Node.js, uv, set up by an administrator"]
async fn live_plans_of_bundled_servers_are_held() {
    let data = w1_data();
    let runner = Runner::of_data(&data);
    let plans = std::env::var("PILL_LIVE_PLANS").expect("PILL_LIVE_PLANS names the plans' folder");
    let mut files: Vec<PathBuf> = std::fs::read_dir(plans).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect();
    files.sort();
    let mut failed = Vec::new();
    for file in files {
        let plan: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let order: InstallOrder = serde_json::from_value(plan["order"].clone()).unwrap();
        let run: IntegrationRunSpec = serde_json::from_value(plan["run"].clone()).unwrap();
        let id = run.integration_id.clone();
        let said = runner.install(&order).await;
        if !matches!(said, IntegrationResult::Installed { installed: true, .. }) {
            println!("live: {id}: NOT INSTALLED: {said:?}");
            failed.push(id);
            continue;
        }
        let secrets: BTreeMap<String, String> = serde_json::from_value(plan["secrets"].clone()).unwrap();
        runner.write_secrets(&runner.secrets_file(&id, &run.profile).unwrap(), &secrets).unwrap();
        let before = left(&data);
        let live = Live::new(&data, run);
        let began = Instant::now();
        let listed = async {
            live.open(1).await?;
            live.asked(1, "tools/list", json!({})).await
        }
        .await;
        match listed {
            Ok(listed) => {
                println!("live: {id}: {} tools in {:?}", listed["tools"].as_array().map_or(0, Vec::len), began.elapsed());
                if let Some(call) = plan.get("call").filter(|call| !call.is_null()) {
                    let said = live.asked(1, "tools/call", call.clone()).await.map_or_else(|why| why, |said| said.to_string());
                    println!("live: {id}: {}: {}", call["name"], said.chars().take(300).collect::<String>());
                }
                println!("live: {id}: held as {:?}", servers(&data));
                live.close(1).await;
            }
            Err(why) => {
                println!("live: {id}: NOT HELD: {why}");
                failed.push(id.clone());
            }
        }
        drop(live);
        torn_down(&id, &data, &before, "").await;
    }
    assert!(failed.is_empty(), "{failed:?}");
}
