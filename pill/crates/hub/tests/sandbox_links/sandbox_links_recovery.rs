//! A thread's cloud sandbox link that drops is reached again, and a turn
//! it cut is picked up, however it went (HC-R2 FU-2):
//!
//! - F1: a link that drops after a turn's message was handed, before the
//!   turn began, or while only a helper's turn runs over it, is dialled
//!   again, and the turn goes on.
//! - F2: a sandbox is never put to sleep while a helper over its link runs
//!   a turn or was busy lately, however idle its own thread is.
//! - F3: a sandbox that stays away past the away wait is woken (or made
//!   again, under a new link) for the turn it cut mid-flight, and for a
//!   message whose turn it never began; a hub restart arms that again, and
//!   past its time to live it is let go with one note.
//! - A sandbox that outlives a rollback of the hub's databases sends again
//!   what the hub lost of its threads, and goes on from there.
//! - A thread at rest whose sandbox is let go for good, and a helper that
//!   ran over its link, is told what an `op_wait` it made there between
//!   turns waited for or took, never only with its next turn.
//! - A terminal's shell open in a sandbox with no turn has it reached again
//!   after a hub restart too, its server never restarted for it.
//! - A sandbox reached again for a helper or a terminal never takes back its
//!   thread, moved to a machine since; nor is one reached for that thread.
//!
//! The provider is a stand-in plugin (as `sandbox_threads.rs`'s) that keeps
//! each sandbox as a folder; `down` beside it makes the whole provider and
//! its sandbox server unreachable until it is removed.
//!
//! Run with `cargo test -p pill-hub --test sandbox_links sandbox_links_recovery::`.
//!
//! Unix only: its stand-in sandbox provider is a `/bin/sh` script.
#![cfg(unix)]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::sandbox_links::{BindingState, EnsureOpts};
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_proto::terminal::{HubTerminalFrame, NodeTerminalFrame, TerminalReply, TerminalSessionInfo, TERMINAL_PTY_FEATURE};
use pill_proto::wire::{Ack, Applied, AskHarness, Carries, EntryFrame, HarnessAnswer, Hello, HubFrame, LiveTurn, NodeFrame, StartTurn, ToolCallFrame, ToolResult, TurnEnd, TurnMark, TurnOutcome, CONSULT_DETACH_FEATURE, HUB_RESTORE_RECENT_MS, THREAD_BASES_FEATURE, THREAD_ENTRY_FEATURE, WIRE_VERSION};
use pill_proto::{IdGen, NodeId, SandboxProvider, ThreadId, TurnId, Workspace, WORKSPACE_KEY};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const WITHIN: Duration = Duration::from_secs(30);

/// The stand-in provider: each sandbox a folder under `boxes/`, its state
/// in `state`, the secret its bootstrap was given in `secret`; every
/// `create` noted in `created-args`. `down` beside it: every call but
/// `describe`, `list` and `count` fails as unavailable, or with the error
/// `down` holds when it holds one, after the seconds `slow` holds when it
/// is there (and the sandbox server refuses every link). `hold` beside it:
/// a `create` makes nothing until it is gone. Every call is noted in `calls`.
const PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
echo "$c $*" >> "$here/calls"
gone() { echo "{\"error\":{\"code\":\"not_found\",\"message\":\"no such sandbox\"}}"; exit 1; }
if [ -f "$here/down" ]; then case "$c" in describe|list|count) ;; *) if [ -f "$here/slow" ]; then sleep "$(cat "$here/slow")"; fi
  if [ -s "$here/down" ]; then cat "$here/down"; else echo '{"error":{"code":"unavailable","message":"the provider is down"}}'; fi; exit 1 ;; esac; fi
case "$c" in
describe)
  echo "{\"api\":1,\"name\":\"Mock Cloud\",\"create\":[\"project\",\"ttl\",\"from\",\"inbound\",\"isolated\"],\"fields\":{\"live_sandboxes\":true,\"stop_action\":true},\"capabilities\":{\"endpoint\":true,\"resume\":true}}" ;;
create)
  sleep 0.2; while [ -f "$here/hold" ]; do sleep 0.05; done
  echo "$*" >> "$here/created-args"
  n="sb-$$"; mkdir "$root/$n"; echo running > "$root/$n/state"
  echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; [ -d "$root/$1" ] || gone; echo "{\"id\":\"$1\",\"state\":\"$(cat "$root/$1/state")\"}" ;;
endpoint) shift; id="$1"; [ -d "$root/$id" ] || gone
  echo "{\"url\":\"http://127.0.0.1:$(cat "$here/port")/?_token=tok-$id\",\"port\":41932,\"public\":false}" ;;
exec) shift; id="$1"; [ -d "$root/$id" ] || exit 1
  case "$*" in *sandbox-secret*) cat > "$root/$id/secret"
    if [ "$(cat "$here/mute" 2>/dev/null)" = wedged ]; then rm -f "$here/mute"; fi ;; *) cat > /dev/null ;; esac ;;
resume) shift; id="$1"; sleep 0.2; [ -d "$root/$id" ] || gone
  echo running > "$root/$id/state"; echo "{\"id\":\"$id\",\"state\":\"running\"}" ;;
stop) shift; id="$1"; [ -d "$root/$id" ] || gone
  echo stopped > "$root/$id/state"; echo "$id" >> "$here/stops"; echo "{\"id\":\"$id\",\"state\":\"stopped\"}" ;;
destroy) shift; rm -rf "$root/$1"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
list) echo '{"sandboxes":[],"next":null}' ;;
count) echo '{"active":0}' ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// A gateway that answers every request with `hello`.
async fn gateway() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello").await;
            });
        }
    });
    base
}

/// A link the hub dialled to a stand-in sandbox server, welcomed.
struct Conn {
    socket: WebSocketStream<TcpStream>,
    sandbox: String,
    have: Vec<Ack>,
    /// Beside the plugin: `shells` there, it holds a terminal's open shell.
    here: PathBuf,
}

/// The stand-in sandbox server: takes `/ws` only with the secret put in the
/// sandbox its key names, and only while the provider is not `down`; says
/// hello as a node does and hands each welcomed link to the test. It takes
/// terminals where `shells` is beside it, consults' own entries where
/// `consults` is, and is of the release `version` there says, else the hub's.
/// Where `live` is, it says the turns of the threads named there, a line each,
/// and no other are live.
async fn sandboxd(here: &Path) -> mpsc::UnboundedReceiver<Conn> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    std::fs::write(here.join("port"), listener.local_addr().unwrap().port().to_string()).unwrap();
    let (tx, conns) = mpsc::unbounded_channel();
    let here = here.to_path_buf();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let (here, tx) = (here.clone(), tx.clone());
            tokio::spawn(async move {
                let which = Arc::new(std::sync::Mutex::new(None::<String>));
                let noted = which.clone();
                let dir = here.clone();
                #[allow(clippy::result_large_err)]
                let check = move |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                    use tokio_tungstenite::tungstenite::http;
                    let sandbox = req.uri().query().and_then(|q| q.strip_prefix("_token=tok-")).unwrap_or_default().to_owned();
                    let kept = std::fs::read_to_string(dir.join("boxes").join(&sandbox).join("secret")).unwrap_or_default();
                    let given = req.headers().get("x-pill-sandbox-secret").and_then(|v| v.to_str().ok()).unwrap_or_default();
                    if !dir.join("down").exists() && req.uri().path() == "/ws" && !kept.trim().is_empty() && given == kept.trim() {
                        *noted.lock().unwrap() = Some(sandbox);
                        Ok(resp)
                    } else {
                        Err(http::Response::builder().status(503).body(Some(format!("refused {sandbox}"))).unwrap())
                    }
                };
                let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, check).await else { return };
                // `mute` beside it: the link taken, then nothing said (a
                // server wedged as it woke) until the hub lets it go;
                // `once` in it, for this link alone; `wedged`, until its
                // server is started anew (the plugin's `exec`).
                let mute = here.join("mute");
                if mute.exists() {
                    if std::fs::read_to_string(&mute).unwrap_or_default().trim() == "once" {
                        let _ = std::fs::remove_file(&mute);
                    }
                    while let Some(Ok(_)) = socket.next().await {}
                    return;
                }
                let sandbox = which.lock().unwrap().clone().unwrap_or_default();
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
                    features: ["gateway_tunnel", THREAD_BASES_FEATURE].into_iter().chain(here.join("shells").exists().then_some(TERMINAL_PTY_FEATURE)).chain(here.join("consults").exists().then_some([THREAD_ENTRY_FEATURE, CONSULT_DETACH_FEATURE]).into_iter().flatten()).map(str::to_owned).collect(),
                    node: IdGen::new().id(1),
                    key: "a-sandbox-servers-own-key".into(),
                    engine: "stand-in".into(),
                    version: std::fs::read_to_string(here.join("version")).unwrap_or_else(|_| pill_hub::config::VERSION.to_owned()),
                    carries: Carries::default(),
                    live: std::fs::read_to_string(here.join("live")).ok().map(|ids| ids.lines().map(|id| LiveTurn { thread: ThreadId::parse(id).unwrap(), turn: None, running: true }).collect()),
                    sends_bodies: true,
                    join: None,
                    machine: None,
                    os: None,
                });
                socket.send(Message::Text(serde_json::to_string(&hello).unwrap())).await.unwrap();
                loop {
                    match tokio::time::timeout(WITHIN, socket.next()).await {
                        Ok(Some(Ok(Message::Text(text)))) => {
                            if let Ok(HubFrame::Welcome(welcome)) = serde_json::from_str::<HubFrame>(&text) {
                                let _ = tx.send(Conn { socket, sandbox, have: welcome.have, here });
                                return;
                            }
                        }
                        Ok(Some(Ok(_))) => continue,
                        _ => return,
                    }
                }
            });
        }
    });
    conns
}

impl Conn {
    async fn send(&mut self, frame: &NodeFrame) {
        self.socket.send(Message::Text(serde_json::to_string(frame).unwrap())).await.expect("sent");
    }

    async fn next(&mut self) -> Result<HubFrame, String> {
        loop {
            match tokio::time::timeout(WITHIN, self.socket.next()).await.map_err(|_| "no frame in time".to_owned())? {
                Some(Ok(Message::Text(text))) => return serde_json::from_str(&text).map_err(|e| e.to_string()),
                Some(Ok(Message::Close(_))) | None => return Err("closed".into()),
                Some(Ok(_)) => continue,
                Some(Err(err)) => return Err(format!("closed: {err}")),
            }
        }
    }

    /// Reads until `wanted` picks a frame, answering what asks to be.
    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&HubFrame) -> Option<T>) -> T {
        loop {
            let frame = self.next().await.unwrap_or_else(|why| panic!("waiting for {what}: {why}"));
            if let Some(found) = wanted(&frame) {
                return found;
            }
            if let HubFrame::Terminal(HubTerminalFrame::List { req }) = &frame {
                let shell = TerminalSessionInfo {
                    id: "pty-1".into(),
                    node: IdGen::new().id(1),
                    cwd: "/workspace".into(),
                    shell: "bash".into(),
                    cols: 80,
                    rows: 24,
                    title: None,
                    program: None,
                    busy: false,
                    exited: false,
                    exit_code: None,
                    created_at: 1,
                    host_replies: true,
                    clipboard_read: false,
                };
                let sessions = if self.here.join("shells").exists() { vec![shell] } else { Vec::new() };
                self.send(&NodeFrame::Terminal(NodeTerminalFrame::Reply { req: *req, reply: TerminalReply::Sessions { sessions } })).await;
            }
            let id = match &frame {
                HubFrame::CreateThread(create) => Some(create.id.clone()),
                HubFrame::Settings(settings) => Some(settings.id.clone()),
                HubFrame::Tools(tools) => Some(tools.id.clone()),
                _ => None,
            };
            if let Some(id) = id {
                self.send(&NodeFrame::Applied(Applied { id, ok: true, error: None, stopped: false, rotated: false })).await;
            }
        }
    }

    /// `work`, this link answering what the hub asks meanwhile.
    async fn answering<T>(&mut self, work: impl std::future::Future<Output = T>) -> T {
        tokio::select! {
            done = work => done,
            () = self.until("nothing", |_| None) => unreachable!(),
        }
    }

    /// Waits for the hub to close the link.
    async fn closed(&mut self) {
        loop {
            match self.next().await {
                Err(why) if why.starts_with("closed") => return,
                Err(why) => panic!("the link was not closed: {why}"),
                Ok(_) => continue,
            }
        }
    }

    /// Reads what the hub sends for `quiet`: no turn of `thread` among it.
    async fn hands_no_turn_of(&mut self, thread: &ThreadId, quiet: Duration) {
        let until = tokio::time::Instant::now() + quiet;
        while let Ok(Ok(frame)) = tokio::time::timeout_at(until, self.next()).await {
            if let HubFrame::StartTurn(turn) = &frame {
                assert_ne!(&turn.thread, thread, "a turn handed: {:?}", turn.message.text);
            }
        }
    }

    /// The next turn the hub hands, not taken yet.
    async fn handed(&mut self, thread: &ThreadId) -> StartTurn {
        let turn = self.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
        assert_eq!(&turn.thread, thread);
        turn
    }

    /// Takes the turn `turn` and begins it. Its first piece's number.
    async fn begin(&mut self, thread: &ThreadId, turn: &StartTurn) -> u64 {
        self.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
        let seq = self.have.iter().find(|a| &a.thread == thread).map(|a| a.seq).unwrap_or(0) + 1;
        self.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        seq
    }

    /// Ends the turn open after piece `seq`. The last piece's number.
    async fn finish(&mut self, thread: &ThreadId, seq: u64) -> u64 {
        self.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, "Done."))).await;
        self.send(&NodeFrame::Entry(mark_piece(thread, seq + 2, ended(TurnOutcome::Completed)))).await;
        seq + 2
    }

    /// The turn the hub hands next, begun and ended. Its message's words
    /// and the last piece's number.
    async fn run(&mut self, thread: &ThreadId) -> (StartTurn, u64) {
        let turn = self.handed(thread).await;
        let seq = self.begin(thread, &turn).await;
        let last = self.finish(thread, seq).await;
        (turn, last)
    }
}

struct Setup {
    _scratch: Scratch,
    config: Config,
    owner: String,
    here: PathBuf,
    hub: Hub,
    clock: Arc<ManualClock>,
    member: Client,
    conns: mpsc::UnboundedReceiver<Conn>,
    provider: SandboxProvider,
    /// The links of hubs since stopped, kept open ([`Setup::restart_keeping`]).
    kept: Vec<Conn>,
}

async fn setup(name: &str, tweak: impl FnOnce(&mut Config)) -> Setup {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let here = scratch.dir.join("plugin");
    std::fs::create_dir_all(&here).unwrap();
    let program = here.join("pill-sandbox-mock");
    std::fs::write(&program, PLUGIN).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let conns = sandboxd(&here).await;
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.models_address = Some(gateway().await);
    config.sandbox_loopback_endpoints = true;
    config.sandbox_idle_ms = 60_000;
    config.sandbox_check_ms = 3_600_000;
    // A stand-in that never answers a sleep's barrier holds its sleep up
    // this long, not the hub's own wait.
    config.sandbox_revoke_ms = 1_000;
    tweak(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Mock Cloud" }));
    let provider = hub.record.read(|s| s.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == "Mock Cloud").expect("the provider");
    Setup { _scratch: scratch, config, owner, here, hub, clock, member, conns, provider, kept: Vec::new() }
}

/// Quick to say a sandbox is away, and to wake it again: a turn cut so is
/// woken for within a second or two.
fn quick(config: &mut Config) {
    config.node_away_ms = 400;
    config.no_node_ms = 400;
    config.crash_resume_ms = 400;
    config.retry_most_ms = 1_500;
    config.sandbox_wake_ms = 400;
    config.sandbox_wake_retry_ms = 400;
}

impl Setup {
    /// The hub stopped and started again on what it kept.
    async fn restart(self) -> Setup {
        self.restart_over(|_| {}).await
    }

    /// [`Setup::restart`], with `conn`, the link the hub had, kept open to
    /// the test's end. A stopped hub's process is gone, but here its tasks
    /// live on: nothing it does as it hears its link drop can then come in
    /// among what the new hub does. It dials none again itself
    /// ([`a_stopped_hub_never_dials_its_dropped_links_again`]).
    async fn restart_keeping(mut self, conn: Conn) -> Setup {
        self.kept.push(conn);
        self.restart().await
    }

    /// [`Setup::restart`], with `between` done to the hub's folder while it
    /// is stopped.
    async fn restart_over(self, between: impl FnOnce(&Path)) -> Setup {
        let Setup { _scratch, config, owner, here, hub, clock, member, conns, provider, kept } = self;
        drop(member);
        hub.stop().await;
        between(&config.data);
        let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        Setup { _scratch, config, owner, here, hub, clock, member, conns, provider, kept }
    }

    fn thread(&mut self, title: &str) -> ThreadId {
        self.thread_with(title, json!({}))
    }

    /// [`Setup::thread`], made with `fields` too (its project, its role).
    /// One in a project's role is made by a thread of that project (its
    /// lead, `"by"` in `fields`): a member starts none there but its Hive.
    fn thread_with(&mut self, title: &str, fields: serde_json::Value) -> ThreadId {
        let mut create = json!({ "title": title, "harness": "a-harness" });
        let mut by = None;
        if let (Some(create), Some(more)) = (create.as_object_mut(), fields.as_object()) {
            for (key, value) in more {
                if key == "by" {
                    by = value.as_str().and_then(|id| ThreadId::parse(id).ok());
                } else {
                    create.insert(key.clone(), value.clone());
                }
            }
        }
        let thread = match by {
            Some(lead) => connect_thread(&self.hub, &lead, self.clock.now()).created("thread.create", create),
            None => self.member.created("thread.create", create),
        };
        self.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", self.provider.id) }));
        ThreadId::parse(&thread).unwrap()
    }

    async fn dialled(&mut self) -> Conn {
        tokio::time::timeout(WITHIN, self.conns.recv()).await.expect("the hub dialled the sandbox").expect("the server runs")
    }

    /// The provider down, every call failing with `error` (its plugin's
    /// JSON answer).
    fn refuse(&self, error: &str) {
        std::fs::write(self.here.join("down"), error).unwrap();
    }

    /// How many times the hub asked the provider to make a sandbox.
    fn creates(&self) -> usize {
        lines(&self.here.join("calls")).iter().filter(|call| call.starts_with("create ")).count()
    }

    fn down(&self, down: bool) {
        if down {
            std::fs::write(self.here.join("down"), "").unwrap();
        } else {
            let _ = std::fs::remove_file(self.here.join("down"));
        }
    }

    /// The sandbox server takes each link and says nothing on it (no
    /// hello): `once`, for the next link alone.
    fn mute(&self, once: bool) {
        std::fs::write(self.here.join("mute"), if once { "once" } else { "" }).unwrap();
    }

    /// [`Setup::mute`], for every link until the server is started anew.
    fn wedge(&self) {
        std::fs::write(self.here.join("mute"), "wedged").unwrap();
    }

    fn unmute(&self) {
        let _ = std::fs::remove_file(self.here.join("mute"));
    }

    /// How many times the hub started a sandbox's server (its bootstrap,
    /// which puts the secret in).
    fn bootstraps(&self) -> usize {
        lines(&self.here.join("calls")).iter().filter(|line| line.contains("cat > \"$d/sandbox-secret\"")).count()
    }

    /// How the thread's last turn ended, as its row says.
    fn how_ended(&mut self, thread: &ThreadId) -> String {
        self.member.thread(thread.as_str()).0["last_turn"]["how"].as_str().unwrap_or_default().to_owned()
    }

    fn link(&self, thread: &ThreadId) -> NodeId {
        self.hub.sandbox_links.binding(thread).expect("its binding").link
    }

    /// How many times the hub asked the provider to reach, wake or make a
    /// sandbox.
    fn reaches(&self) -> usize {
        lines(&self.here.join("calls")).iter().filter(|call| ["endpoint ", "resume ", "create "].iter().any(|c| call.starts_with(c))).count()
    }

    /// The thread's queue, as its row holds it.
    fn queued(&mut self, thread: &ThreadId) -> String {
        self.member.thread(thread.as_str()).0["queued"].to_string()
    }

    fn notices(&mut self) -> String {
        self.member.get("rows", json!({ "kind": "notice" })).to_string()
    }

    fn state(&mut self, thread: &ThreadId) -> String {
        self.member.thread(thread.as_str()).0["state"].as_str().unwrap_or_default().to_owned()
    }

    /// A turn of `thread` open in its sandbox: its link, the piece it
    /// began at.
    async fn turn_open(&mut self, thread: &ThreadId, text: &str) -> (Conn, u64) {
        self.member.done("thread.send", json!({ "thread": thread, "text": text }));
        let mut conn = self.dialled().await;
        let turn = conn.handed(thread).await;
        let seq = conn.begin(thread, &turn).await;
        wait_for("the turn to be open", || self.hub.transcripts.view(thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
        (conn, seq)
    }

    /// `thread`'s sandbox made and linked, a first turn run in it to its
    /// end, and nothing of either left for the runner to take: for a test
    /// that drops the link the moment a turn is handed on it.
    ///
    /// Linked here, not by a turn's own wake. A wake's link is handed its
    /// turn as the runner takes its `NodeUp`, and the wake's own
    /// `SandboxReady` is taken after, in the midst of what the test does
    /// (`a_wake_come_after_its_turns_link_dropped_never_starts_the_count_afresh`
    /// is what comes of that). The turn run first has the runner past this link's `NodeUp` as well (it
    /// takes its messages in order).
    async fn linked(&mut self, thread: &ThreadId) -> Conn {
        let (links, id, provider) = (self.hub.sandbox_links.clone(), thread.clone(), self.provider.clone());
        let made = tokio::spawn(async move { links.ensure_ready(&id, std::slice::from_ref(&provider), EnsureOpts::default()).await });
        let mut conn = self.dialled().await;
        made.await.unwrap().expect("its sandbox linked");
        self.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
        let (_, last) = conn.run(thread).await;
        self.member.at_rest(thread.as_str(), last - 1, WITHIN);
        conn
    }

    /// Waits until `thread`, its last piece `last`, and `asker` (itself, or a
    /// helper over the same link) are at rest. A helper's end may wake its
    /// parent, whichever of the two the hub takes to have ended first: a turn
    /// `thread` is woken for meanwhile is run to its end.
    async fn rests(&mut self, conn: &mut Conn, thread: &ThreadId, mut last: u64, asker: &ThreadId) {
        let until = tokio::time::Instant::now() + WITHIN;
        loop {
            let woken = conn.until("a turn it is woken for", |f| if let HubFrame::StartTurn(turn) = f { Some(turn.clone()) } else { None });
            if let Ok(turn) = tokio::time::timeout(Duration::from_millis(1_000), woken).await {
                assert_eq!(&turn.thread, thread, "{:?}", turn.message.text);
                conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
                conn.send(&NodeFrame::Entry(mark_piece(thread, last + 1, started()))).await;
                last = conn.finish(thread, last + 1).await;
                continue;
            }
            let at_rest = |view: Option<pill_hub::transcripts::ThreadView>| view.is_some_and(|v| !v.turn_open);
            let (parent, helper) = (self.member.thread(thread.as_str()), self.member.thread(asker.as_str()));
            if parent.0["state"] == "warm" && parent.1["ended_seq"].as_u64() >= Some(last) && helper.0["state"] != "running" && at_rest(self.hub.transcripts.view(thread)) && at_rest(self.hub.transcripts.view(asker)) {
                return;
            }
            assert!(tokio::time::Instant::now() < until, "left at work: {} {}, {}", parent.0, parent.1, helper.0);
        }
    }

    /// Waits until the hub keeps the turn it cut, to take up again. A first
    /// start slower than the hub's wait leaves its message kept too, as not
    /// yet started, which may still stand as the link drops: not the cut.
    async fn waits_for_pickup(&self, thread: &ThreadId) {
        wait_for("the cut turn kept to take up", || self.hub.transcripts.view(thread).and_then(|v| v.pending_recovery).is_some_and(|p| !p.unstarted)).await;
    }
}

/// Moves the hub's clock on as time passes, a second every quarter
/// second, while the returned task runs: what the hub keys by when it
/// happened (each failed start's end, say) is told apart as it would be.
fn ticking(clock: &Arc<ManualClock>) -> tokio::task::JoinHandle<()> {
    let clock = clock.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            clock.advance(1_000);
        }
    })
}

async fn wait_for(what: &str, mut look: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + WITHIN;
    while !look() {
        assert!(tokio::time::Instant::now() < until, "waited for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// (a) F1: a link that drops after the turn's message was handed, before
/// its sandbox began the turn, is dialled again at once (not left for the
/// away wait to cut), and the same message is handed again on the new
/// link, under the same frame id, which the sandbox's server runs once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_dropped_before_its_turn_began_is_dialled_again_and_the_turn_runs() {
    let mut s = setup("sbx-redial-unbegun", |_| {}).await;
    let thread = s.thread("Handed, not begun");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.dialled().await;
    let first = conn.handed(&thread).await;
    let (sandbox, link) = (conn.sandbox.clone(), s.link(&thread));
    assert!(!s.hub.transcripts.view(&thread).unwrap().turn_open);
    drop(conn);
    // Well within the away wait (two minutes): dialled again.
    let mut conn = s.dialled().await;
    assert_eq!((conn.sandbox.clone(), s.link(&thread)), (sandbox, link), "the same sandbox, over the same link");
    let (again, last) = conn.run(&thread).await;
    assert_eq!((again.id.as_str(), again.message.id.as_str(), again.message.text.as_str()), (first.id.as_str(), first.message.id.as_str(), "Go"), "the same frame handed again");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(!s.notices().contains("interrupted"), "{}", s.notices());
    assert_eq!(lines(&s.here.join("created-args")).len(), 1);
}

/// (b) F1 + F2: while a helper over the link has a turn open, the sandbox
/// is never put to sleep, however idle its own thread, and a link that
/// drops is dialled again for it. Once the helper's turn ends, its recent
/// pieces keep the sandbox awake until it too has been idle long enough.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_turn_keeps_the_link_up_and_the_sandbox_awake() {
    let mut s = setup("sbx-helper-active", |_| {}).await;
    let thread = s.thread("With a helper");
    let (mut conn, seq) = s.turn_open(&thread, "Start").await;
    let (sandbox, link) = (conn.sandbox.clone(), s.link(&thread));
    let helper: ThreadId = IdGen::new().id(now_ms());
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: thread.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(asked)).await;
    let granted = conn
        .until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if g.helper == helper || g.thread == helper => Some(Ok(())),
            HubFrame::HelperRefused(r) if r.helper == helper => Some(Err(r.reason.clone())),
            _ => None,
        })
        .await;
    assert!(granted.is_ok(), "refused: {granted:?}");
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
    wait_for("the helper's turn to be open", || s.hub.transcripts.view(&helper).is_some_and(|v| v.turn_open)).await;
    // Its own turn ends; the helper's goes on.
    let last = conn.finish(&thread, seq).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);

    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "never put to sleep under a helper's open turn");
    assert!(lines(&s.here.join("stops")).is_empty());

    drop(conn);
    let mut conn = s.dialled().await;
    assert_eq!((conn.sandbox.clone(), s.link(&thread)), (sandbox, link), "dialled again for the helper's turn");

    // The helper's turn ends later than the link was last used (by the
    // hub's clock): busy lately, though its own thread is not.
    let at = s.clock.now() + 50_000;
    conn.send(&NodeFrame::Entry(EntryFrame { at, ..text_piece(&helper, 2, 1, false, "Found it.") })).await;
    conn.send(&NodeFrame::Entry(EntryFrame { at, ..mark_piece(&helper, 3, ended(TurnOutcome::Completed)) })).await;
    wait_for("the helper's turn to end", || s.hub.transcripts.view(&helper).is_some_and(|v| !v.turn_open && v.last_seq >= 3)).await;
    // Its thread is told what its helper found, in a turn of its own.
    let (_, last) = conn.run(&thread).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let until = tokio::time::Instant::now() + WITHIN;
    while s.state(&helper) == "running" {
        assert!(tokio::time::Instant::now() < until, "the helper's turn never ended in the record");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.clock.advance(70_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "a helper busy lately keeps it awake");
    s.clock.advance(60_000);
    let states = (s.state(&thread), s.state(&helper), s.hub.transcripts.view(&thread).map(|v| (v.turn_open, v.last_at)), s.hub.transcripts.view(&helper).map(|v| (v.turn_open, v.last_at)), s.hub.sandbox_links.binding(&thread).map(|b| (b.state, b.last_active_at)), s.clock.now());
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1, "idle everywhere: asleep: {states:?}");
}

/// (c) F3: a turn cut mid-flight by its sandbox staying away past the away
/// wait is woken for (nothing else would bring a hub-dialled link back),
/// tried again while the provider stays down, and picked up in the same
/// sandbox, over the same link, once it is back. Nobody is told it was
/// interrupted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_cut_mid_flight_is_picked_up_when_its_sandbox_comes_back() {
    let mut s = setup("sbx-pickup-same", quick).await;
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    let (sandbox, link) = (conn.sandbox.clone(), s.link(&thread));
    let _tick = ticking(&s.clock);
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    // Woken for, and not reached, a few times.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    s.down(false);
    let mut conn = s.dialled().await;
    assert_eq!((conn.sandbox.clone(), s.link(&thread)), (sandbox, link), "the same sandbox, over the same link");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, s.config.carry_on, "told to carry on");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    wait_for("nothing kept to take up", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    let notices = s.notices();
    assert!(!notices.contains("interrupted") && !notices.contains("not picked up"), "{notices}");
    assert_eq!(lines(&s.here.join("created-args")).len(), 1, "never made again");
}

/// (c) F3: a sandbox gone for good while away is made again, under a new
/// link, for the turn it cut: the pickup never waits on the old link.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_cut_mid_flight_is_picked_up_in_a_sandbox_made_again_under_a_new_link() {
    let mut s = setup("sbx-pickup-new", quick).await;
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    let (sandbox, link) = (conn.sandbox.clone(), s.link(&thread));
    let _tick = ticking(&s.clock);
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    std::fs::remove_dir_all(s.here.join("boxes").join(&sandbox)).unwrap();
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    s.down(false);
    let mut conn = s.dialled().await;
    assert_ne!(conn.sandbox, sandbox, "a fresh sandbox");
    assert_ne!(s.link(&thread), link, "under a new link");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, s.config.carry_on);
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(lines(&s.here.join("created-args")).len(), 2);
    assert!(!s.notices().contains("interrupted"), "{}", s.notices());
}

/// (c) F3: a hub restarted while a turn cut in a sandbox waits to be taken
/// up wakes the sandbox for it again; nothing else would.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_cut_mid_flight_is_woken_for_again_after_a_hub_restart() {
    let mut s = setup("sbx-pickup-restart", |config| {
        quick(config);
        // Not woken for before the restart.
        config.crash_resume_ms = 60_000;
        config.no_node_ms = 60_000;
        config.retry_most_ms = 60_000;
    })
    .await;
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    let sandbox = conn.sandbox.clone();
    let _tick = ticking(&s.clock);
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    // The hub started again quick to wake: only the restart arms it.
    quick(&mut s.config);
    let mut s = s.restart().await;
    s.down(false);
    assert!(s.hub.transcripts.view(&thread).unwrap().pending_recovery.is_some(), "kept across the restart");
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox);
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, s.config.carry_on);
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
}

/// (c) F3: a sandbox that never comes back is woken for only until the
/// pickup's time to live is out: then it is let go with one note.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_cut_mid_flight_is_let_go_with_one_note_past_its_time() {
    let mut s = setup("sbx-pickup-ttl", quick).await;
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("not picked up again") {
        assert!(tokio::time::Instant::now() < until, "never let go: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    wait_for("nothing kept to take up", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    let notices = s.notices();
    assert_eq!(notices.matches("not picked up again").count(), 1, "one note: {notices}");
    assert!(!notices.contains("interrupted"), "{notices}");
    assert_eq!(s.how_ended(&thread), "failed", "its turn given up for good (#52850 Minor 3)");
}

impl Setup {
    /// A peer thread speaking for itself (a seat): its messages are no
    /// person's, so a worker it hands work to may be fenced by its claims.
    fn peer(&mut self) -> (ThreadId, Client) {
        // A seat is taken only while this is set (each test its own process
        // under nextest).
        std::env::set_var("PILL_HUB_DEMO_SEATS", "1");
        let peer = self.member.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
        let seat = Client::connect(&self.hub.config.socket, json!({ "kind": "seat", "thread": peer, "key": self.hub.keys.local_key() }));
        (ThreadId::parse(&peer).unwrap(), seat)
    }

    /// A worker in a sandbox, its item claimed by it (its id, the item's),
    /// holding "The release lock" (its id), its turn handed by a peer
    /// (`seat`) and open in its sandbox: its link.
    async fn claimed_worker_holding_a_lock(&mut self, seat: &mut Client) -> (ThreadId, String, String, Conn) {
        let (worker, item, lock, conn) = self.worker_in_sandbox(seat, true, false).await;
        (worker, item.expect("claimed"), lock, conn)
    }

    /// A worker in a sandbox (its id), its item claimed by it when
    /// `claimed` (the item's id), holding "The release lock" (its id), its
    /// turn handed by a peer (`seat`) and open in its sandbox: its link.
    /// `warm`: a turn of the peer's ran to its end first, so its end is
    /// the last its sandbox wrote before this one.
    async fn worker_in_sandbox(&mut self, seat: &mut Client, claimed: bool, warm: bool) -> (ThreadId, Option<String>, String, Conn) {
        self.worker_in_sandbox_as(seat, claimed, warm, json!({})).await
    }

    /// [`Setup::worker_in_sandbox`], the worker made with `fields` too.
    async fn worker_in_sandbox_as(&mut self, seat: &mut Client, claimed: bool, warm: bool, fields: serde_json::Value) -> (ThreadId, Option<String>, String, Conn) {
        let worker = self.thread_with("Build the release", fields);
        let item = claimed.then(|| {
            let filed = self.member.done("item.file", json!({ "thread": worker, "title": "Build the release", "claim": { "thread": worker, "lease": 3_600_000 } }));
            filed["output"]["item"].as_str().expect("the item's id").to_owned()
        });
        let lock = self.member.created("resource.add", json!({ "name": "The release lock", "at_once": 1 }));
        let took = self.member.done("resource.take", json!({ "resource": lock, "by": { "kind": "thread", "thread": worker } }));
        assert_ne!(took["output"]["kind"], "queued", "the worker holds the lock: {took}");
        let mut warmed = None;
        if warm {
            seat.done("thread.send", json!({ "thread": worker, "text": "Warm up" }));
            let mut first = self.dialled().await;
            let (_, last) = first.run(&worker).await;
            self.member.at_rest(worker.as_str(), last - 1, WITHIN);
            warmed = Some((first, last));
        }
        seat.done("thread.send", json!({ "thread": worker, "text": "Build the release" }));
        let (mut conn, after) = match warmed {
            Some((conn, last)) => (conn, Some(last)),
            None => (self.dialled().await, None),
        };
        let turn = conn.handed(&worker).await;
        assert!(matches!(turn.message.from, pill_proto::transcript::MessageFrom::Thread { .. }), "the peer's, no person's: {:?}", turn.message.from);
        // Begun past the pieces its warm-up wrote (`begin` numbers from what
        // its link said it had as it connected).
        let seq = match after {
            Some(last) => {
                conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
                conn.send(&NodeFrame::Entry(mark_piece(&worker, last + 1, started()))).await;
                last + 1
            }
            None => conn.begin(&worker, &turn).await,
        };
        wait_for("the turn to be open", || self.hub.transcripts.view(&worker).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
        (worker, item, lock, conn)
    }

    /// The claims `item` holds now: its id and claim epoch.
    async fn claim_of(&self, item: &str) -> (pill_proto::ItemId, u64) {
        let id = item.to_owned();
        let row = self.hub.record.read(move |store| store.find::<pill_proto::Item>(&id)).await.unwrap().expect("the item");
        (row.id.clone(), row.claim.as_ref().expect("claimed").epoch)
    }

    /// `thread`'s cut turn parked: its carry-on queued at the head for the
    /// sandbox, its turn let out for it ended for want of the sandbox.
    /// Not merely its pickup marked parked (written before the turn let out
    /// for it even starts): that turn ran and ended for want of the sandbox,
    /// so its last turn is no longer the cut one.
    async fn parked(&mut self, thread: &ThreadId) {
        let until = tokio::time::Instant::now() + WITHIN;
        loop {
            let pending = self.hub.transcripts.view(thread).and_then(|v| v.pending_recovery);
            let (row, _) = self.member.thread(thread.as_str());
            let parked = pending.as_deref().is_some_and(|p| {
                p.parked
                    && p.queued.is_some()
                    && row["state"] != "running"
                    && row["state"] != "queued"
                    && row["last_turn"]["turn"].as_str().is_some_and(|turn| turn != p.turn)
            });
            if parked {
                return;
            }
            assert!(tokio::time::Instant::now() < until, "never parked: {row}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn close_item(&mut self, item: &str) {
        self.member.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    }

    /// The threads holding `resource` now.
    fn holders_of(&mut self, resource: &str) -> Vec<String> {
        let rows = self.member.get("rows", json!({ "kind": "resource" }));
        rows.as_array()
            .and_then(|rows| rows.iter().find(|row| row["row"]["id"] == resource))
            .and_then(|row| row["row"]["holders"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|holder| holder["by"]["thread"].as_str().map(str::to_owned))
            .collect()
    }
}

/// #25188 (R2b-2's sibling): a claimed worker's turn cut mid-flight by its
/// sandbox staying away, holding a lock; its item closes before the wake
/// for it. The wake fences it: nothing is taken up, nobody is told, and the
/// lock is given back: a fenced worker never keeps another waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fenced_turn_cut_mid_flight_gives_back_what_it_held() {
    let mut s = setup("sbx-pickup-fenced-lock", |config| {
        quick(config);
        // Its first wake comes after its item closed.
        config.crash_resume_ms = 2_000;
    })
    .await;
    let (_peer, mut seat) = s.peer();
    let (worker, item, lock, conn) = s.claimed_worker_holding_a_lock(&mut seat).await;
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&worker).await;
    assert!(s.hub.transcripts.view(&worker).unwrap().pending_recovery.unwrap().claims.is_some_and(|claims| !claims.is_empty()), "kept with its claim");
    s.close_item(&item);
    wait_for("the cut turn let go", || s.hub.transcripts.view(&worker).is_some_and(|v| v.pending_recovery.is_none())).await;
    wait_for("the lock, given back", || !s.holders_of(&lock).contains(&worker.to_string())).await;
    assert!(!s.queued(&worker).contains(&s.config.carry_on), "nothing queued to take it up: {}", s.queued(&worker));
    let notices = s.notices();
    assert!(!notices.contains("not picked up") && !notices.contains("interrupted"), "{notices}");
}

/// Review 2b Minor 4: a claimed worker's turn cut mid-flight in its
/// sandbox is taken up: its carry-on parked in its queue while the sandbox
/// stays away. Its item closes; then, the sandbox reachable again, a
/// peer's new message lets the parked carry-on out before the next wake.
/// The carry-on is fenced as it is handed: never handed, its turn ended
/// saying why; the peer's message runs, as any does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_carry_on_let_out_by_a_peers_message_after_its_item_closed_is_fenced() {
    let mut s = setup("sbx-parked-let-out-fenced", parked_quick).await;
    let _tick = ticking(&s.clock);
    let (_peer, mut seat) = s.peer();
    let (worker, item, _lock, conn) = s.claimed_worker_holding_a_lock(&mut seat).await;
    let sandbox = conn.sandbox.clone();
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&worker).await;
    // Woken for, its carry-on queued and parked for the sandbox.
    let carry_on = s.config.carry_on.clone();
    s.parked(&worker).await;
    assert!(s.queued(&worker).contains(&carry_on), "parked in its queue: {}", s.queued(&worker));
    s.close_item(&item);
    s.down(false);
    seat.done("thread.send", json!({ "thread": worker, "text": "Count the links instead" }));

    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox");
    let (turn, last) = conn.run(&worker).await;
    assert_eq!(turn.message.text, "Count the links instead", "the peer's message runs, never the fenced carry-on");
    s.member.at_rest(worker.as_str(), last - 1, WITHIN);
    assert!(!s.queued(&worker).contains(&carry_on), "the hub's words left its queue: {}", s.queued(&worker));
    wait_for("nothing kept to take up", || s.hub.transcripts.view(&worker).is_some_and(|v| v.pending_recovery.is_none())).await;
    conn.hands_no_turn_of(&worker, Duration::from_millis(1_500)).await;
    let notices = s.notices();
    assert!(!notices.contains("not picked up"), "{notices}");
}

/// Step 4 config for a parked carry-on let out before its next wake.
fn parked_quick(config: &mut Config) {
    quick(config);
    // Wakes far apart once parked: a let-out comes first. The first wakes
    // too (2 s, then 4 s once parked): never racing the test's own steps.
    config.crash_resume_ms = 2_000;
    config.retry_most_ms = 60_000;
}

/// Review 1 P1: as above, but the worker's sandbox ran a turn of the peer's
/// to its end first: the end its sandbox wrote last is that turn's. The
/// fenced let-out's turn still ends (under its own turn's id, never the
/// earlier end's, which would be refused as reused and leave it running),
/// and the peer's message runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_carry_on_fenced_after_a_completed_turn_ends_and_the_peers_message_runs() {
    let mut s = setup("sbx-parked-fenced-after-warm", parked_quick).await;
    let _tick = ticking(&s.clock);
    let (_peer, mut seat) = s.peer();
    let (worker, item, _lock, conn) = s.worker_in_sandbox(&mut seat, true, true).await;
    assert!(s.hub.transcripts.view(&worker).is_some_and(|v| v.ended_seq > 0), "an earlier end, written by its sandbox");
    let sandbox = conn.sandbox.clone();
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&worker).await;
    s.parked(&worker).await;
    s.close_item(&item.expect("claimed"));
    s.down(false);
    seat.done("thread.send", json!({ "thread": worker, "text": "Count the links instead" }));

    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox);
    let (turn, last) = conn.run(&worker).await;
    assert_eq!(turn.message.text, "Count the links instead", "the peer's message runs, never the fenced carry-on");
    s.member.at_rest(worker.as_str(), last - 1, WITHIN);
    let (row, _) = s.member.thread(worker.as_str());
    assert!(!row["queued"].to_string().contains(&s.config.carry_on), "the hub's words left its queue: {row}");
}

/// Invariant (control): a member's message lets the parked carry-on of a
/// worker whose item closed out: a person's words bypass the fence, so the
/// carry-on is handed (it heads the queue), then the member's message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_carry_on_let_out_by_a_members_message_is_never_fenced() {
    let mut s = setup("sbx-parked-member-let-out", parked_quick).await;
    let _tick = ticking(&s.clock);
    let (_peer, mut seat) = s.peer();
    let (worker, item, _lock, conn) = s.claimed_worker_holding_a_lock(&mut seat).await;
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&worker).await;
    s.parked(&worker).await;
    s.close_item(&item);
    s.down(false);
    s.member.done("thread.send", json!({ "thread": worker, "text": "Count the links instead" }));

    let mut conn = s.dialled().await;
    let (turn, _) = conn.run(&worker).await;
    assert_eq!(turn.message.text, s.config.carry_on, "the carry-on runs: a person waits");
    let (next, _) = conn.run(&worker).await;
    assert_eq!(next.message.text, "Count the links instead");
    let (row, _) = s.member.thread(worker.as_str());
    assert!(!row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "never fenced: {row}");
}

/// Accepted decision (Step 3): a parked carry-on of a worker waiting in
/// line for a resource, its item closed and past its time to live, is
/// fenced, never let go as expired: its turn ends saying why (or it is let
/// go with no note), nothing is handed, the carry-on leaves its queue and
/// the resource it was let in with is given back. A resource wait leaves
/// its thread warm with a queue entry on the resource, neither running nor
/// waiting for room, so the expiry sweep does look at it, and its fence
/// comes before its time: whichever looks first (the sweep, its wake, the
/// resource letting it in) fences it. The sweep's skip of a thread waiting
/// for room (`ThreadState::Queued`) is
/// [`a_parked_carry_on_waiting_for_room_past_its_time_is_fenced_only_once_let_in`]'s.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_carry_on_waiting_for_a_resource_is_fenced_when_it_comes() {
    let mut s = setup("sbx-parked-resource-fenced", parked_quick).await;
    let _tick = ticking(&s.clock);
    let (_peer, mut seat) = s.peer();
    let (worker, item, _lock, conn) = s.claimed_worker_holding_a_lock(&mut seat).await;
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&worker).await;
    s.parked(&worker).await;
    let holder = s.member.created("thread.create", json!({ "title": "Print the report", "harness": "a-harness" }));
    let printer = s.member.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    s.member.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let took = s.member.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": worker } }));
    assert_eq!(took["output"]["kind"], "queued", "in line behind the holder: {took}");
    s.close_item(&item);
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    s.member.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));

    // Fenced as the printer lets it in (its turn ended saying why), or by
    // its wake: either way its carry-on leaves its queue and it runs none.
    let until = tokio::time::Instant::now() + WITHIN;
    loop {
        let (row, _) = s.member.thread(worker.as_str());
        if row["state"] != "running" && row["state"] != "queued" && !row["queued"].to_string().contains(&s.config.carry_on) {
            break;
        }
        assert!(tokio::time::Instant::now() < until, "never fenced: {row}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    wait_for("the printer, given back", || !s.holders_of(&printer).contains(&worker.to_string())).await;
    assert!(!s.notices().contains("not picked up"), "{}", s.notices());
}

/// Review 2 Residual 2: a parked carry-on of a worker waiting for room
/// (its role full: `ThreadState::Queued`), its item closed and past its
/// time to live, is left be by the expiry sweep: it keeps its place, its
/// carry-on and its pickup, and nobody is told it waited too long (a
/// bounded trade-off: what it holds is held until it is let in). Once room
/// opens and it is let in, it is fenced as it is handed: its turn ends
/// saying why, the carry-on is never handed and leaves its queue, and the
/// peer's message that let it out runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_carry_on_waiting_for_room_past_its_time_is_fenced_only_once_let_in() {
    let mut s = setup("sbx-parked-room-wait-fenced", |config| {
        parked_quick(config);
        // The expiry sweep looks every half second.
        config.ghost_turn_ms = 2_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let (_peer, mut seat) = s.peer();
    // A role that runs two at once: the worker, and another of its threads
    // that holds its room throughout, on a link of its own.
    let (project, _) = s.member.project_with("Releases", json!({ "harness": "a-harness" }));
    let builders = s.member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Builders", "harness": "a-harness" }));
    s.member.done("role.update", json!({ "role": builders, "at_once": 2 }));
    // Started in the role by a thread of the project (a member names no
    // role there), as its Hive starts them.
    let lead = s.member.created("thread.create", json!({ "title": "Lead", "project": project }));
    let in_role = json!({ "project": project, "role": builders, "by": lead });
    let (worker, item, _lock, conn) = s.worker_in_sandbox_as(&mut seat, true, false, in_role.clone()).await;
    let item = item.expect("claimed");
    let holder = s.thread_with("Hold the room", in_role);
    let (mut holder_conn, holder_seq) = s.turn_open(&holder, "Hold the room").await;

    // The worker's link goes (the holder's stays), its turn is cut, and its
    // carry-on parks in its queue for the sandbox.
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&worker).await;
    s.parked(&worker).await;
    let carry_on = s.config.carry_on.clone();
    assert!(s.queued(&worker).contains(&carry_on), "parked in its queue: {}", s.queued(&worker));
    // The role runs one at once now, the holder in it. The worker's item
    // closes; a peer's message lets its carry-on out, and it waits for room.
    s.member.done("role.update", json!({ "role": builders, "at_once": 1 }));
    s.close_item(&item);
    seat.done("thread.send", json!({ "thread": worker, "text": "Count the links instead" }));
    wait_for("the worker, waiting for room", || s.state(&worker) == "queued").await;

    // Past its time to live, the sweep looking again and again: it keeps
    // its place, its carry-on and its pickup, with no note.
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(s.state(&worker), "queued", "still waiting for room");
    assert!(s.queued(&worker).contains(&carry_on), "its carry-on kept: {}", s.queued(&worker));
    let pending = s.hub.transcripts.view(&worker).and_then(|v| v.pending_recovery);
    assert!(pending.as_deref().is_some_and(|p| p.parked && !p.unstarted), "its pickup kept: {pending:?}");
    assert!(!s.notices().contains("not picked up"), "{}", s.notices());

    // Room opens: the holder's turn ends. Let in, the worker is fenced as
    // it is handed; the peer's message runs in its sandbox, never the
    // carry-on.
    s.down(false);
    let last = holder_conn.finish(&holder, holder_seq).await;
    s.member.at_rest(holder.as_str(), last - 1, WITHIN);
    let mut conn = s.dialled().await;
    let (turn, last) = conn.run(&worker).await;
    assert_eq!(turn.message.text, "Count the links instead", "the peer's message runs, never the fenced carry-on");
    s.member.at_rest(worker.as_str(), last - 1, WITHIN);
    assert!(!s.queued(&worker).contains(&carry_on), "the hub's words left its queue: {}", s.queued(&worker));
    wait_for("nothing kept to take up", || s.hub.transcripts.view(&worker).is_some_and(|v| v.pending_recovery.is_none())).await;
    let events = s.member.events();
    let ends = events_of(&events, "thread.turn_ended", worker.as_str());
    assert!(ends.iter().any(|end| end.to_string().contains("claim was settled or taken back")), "its turn ended saying why: {ends:?}");
    conn.hands_no_turn_of(&worker, Duration::from_millis(1_500)).await;
    assert!(!s.notices().contains("not picked up"), "{}", s.notices());
}

/// Review 1 P2: a stale pickup (a turn ended away, kept with the claim it
/// held) of a thread that moved on (a newer turn ran to its end since),
/// its item closed: past its time to live it is let go with no note, and
/// the lock the thread holds now (its newer turn's) is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_pickup_of_a_thread_that_moved_on_is_let_go_past_its_time_keeping_its_lock() {
    let mut s = setup("sbx-moved-on-expiry", |config| {
        quick(config);
        // Nothing wakes it: only the expiry sweep looks at it.
        config.crash_resume_ms = 600_000;
    })
    .await;
    let (_peer, mut seat) = s.peer();
    let (worker, item, lock, mut conn) = s.claimed_worker_holding_a_lock(&mut seat).await;
    let seq = s.hub.transcripts.view(&worker).unwrap().last_seq;
    let last = conn.finish(&worker, seq).await;
    s.member.at_rest(worker.as_str(), last - 1, WITHIN);
    let claim = s.claim_of(&item).await;
    let stale = pill_hub::transcripts::PendingRecovery { turn: "turn-from-before".into(), seq: 1, at: s.clock.now(), why: "its node could not be reached".into(), claims: Some(vec![claim]), ..Default::default() };
    s.hub.transcripts.set_durable(&worker, pill_hub::transcripts::Meta::PendingRecovery(Some(Box::new(stale)))).await;
    s.close_item(&item);
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    wait_for("the stale pickup let go", || s.hub.transcripts.view(&worker).is_some_and(|v| v.pending_recovery.is_none())).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(s.holders_of(&lock).contains(&worker.to_string()), "its newer turn's lock is kept");
    let notices = s.notices();
    assert!(!notices.contains("not picked up"), "{notices}");
}

/// Review 1 P2: the same stale pickup, woken for after a hub restart: its
/// wake finds it fenced and lets it go, and the lock the thread holds now
/// is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_pickup_of_a_thread_that_moved_on_is_let_go_at_its_wake_keeping_its_lock() {
    let mut s = setup("sbx-moved-on-wake", quick).await;
    let (_peer, mut seat) = s.peer();
    let (worker, item, lock, mut conn) = s.claimed_worker_holding_a_lock(&mut seat).await;
    let seq = s.hub.transcripts.view(&worker).unwrap().last_seq;
    let last = conn.finish(&worker, seq).await;
    s.member.at_rest(worker.as_str(), last - 1, WITHIN);
    let claim = s.claim_of(&item).await;
    let stale = pill_hub::transcripts::PendingRecovery { turn: "turn-from-before".into(), seq: 1, at: s.clock.now(), why: "its node could not be reached".into(), claims: Some(vec![claim]), ..Default::default() };
    s.hub.transcripts.set_durable(&worker, pill_hub::transcripts::Meta::PendingRecovery(Some(Box::new(stale)))).await;
    s.close_item(&item);
    drop(conn);
    // A restart arms a wake for it.
    let mut s = s.restart().await;
    wait_for("the stale pickup let go", || s.hub.transcripts.view(&worker).is_some_and(|v| v.pending_recovery.is_none())).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(s.holders_of(&lock).contains(&worker.to_string()), "its newer turn's lock is kept");
}

/// Review 1 Minor 1: an unclaimed worker's turn cut mid-flight is kept
/// with no claims known (it held none as its sandbox went). Its wake finds
/// it clear of its fence (the record read), so it parks with the claims
/// its thread holds now pinned (`Some` of none): no later look reads every
/// item. A member's turn cut so (a person's words in it: nothing looked
/// at) keeps none known.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pickup_verified_clear_of_its_fence_parks_with_its_claims_pinned() {
    let mut s = setup("sbx-pinned-claims", parked_quick).await;
    let _tick = ticking(&s.clock);
    let (_peer, mut seat) = s.peer();
    let (worker, item, _lock, conn) = s.worker_in_sandbox(&mut seat, false, false).await;
    assert!(item.is_none());
    let member = s.thread("A member's");
    let (member_conn, _) = s.turn_open(&member, "Start").await;
    s.down(true);
    drop(conn);
    drop(member_conn);
    s.waits_for_pickup(&worker).await;
    assert_eq!(s.hub.transcripts.view(&worker).unwrap().pending_recovery.unwrap().claims, None, "none known as it went");
    s.parked(&worker).await;
    let parked = s.hub.transcripts.view(&worker).unwrap().pending_recovery.unwrap();
    assert_eq!(parked.claims, Some(Vec::new()), "pinned once verified clear: {parked:?}");

    s.waits_for_pickup(&member).await;
    s.parked(&member).await;
    let parked = s.hub.transcripts.view(&member).unwrap().pending_recovery.unwrap();
    assert_eq!(parked.claims, None, "a person's words in it: never looked at, never pinned: {parked:?}");
}

/// Backlog Minor M1: as above, but the worker claims an item after its
/// turn was cut (kept with no claims known) and before its wake. The wake
/// reads the record through the real `pickup_fence_check` (no claims kept:
/// every item read), finds it holding that open claim, so clear of its
/// fence, and parks with that very claim (item and epoch) pinned, not none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pickup_verified_clear_holding_a_claim_taken_after_the_cut_parks_with_it_pinned() {
    let mut s = setup("sbx-pinned-claims-held", parked_quick).await;
    let _tick = ticking(&s.clock);
    let (_peer, mut seat) = s.peer();
    let (worker, item, _lock, conn) = s.worker_in_sandbox(&mut seat, false, false).await;
    assert!(item.is_none());
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&worker).await;
    assert_eq!(s.hub.transcripts.view(&worker).unwrap().pending_recovery.unwrap().claims, None, "none known as it went");
    let filed = s.member.done("item.file", json!({ "thread": worker, "title": "Ship the release", "claim": { "thread": worker, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    let claim = s.claim_of(&item).await;
    s.parked(&worker).await;
    let parked = s.hub.transcripts.view(&worker).unwrap().pending_recovery.unwrap();
    assert_eq!(parked.claims, Some(vec![claim]), "pinned once verified clear, with the claim it holds: {parked:?}");
}

/// (d) F3: a message whose turn its sandbox never began (the link went,
/// and the provider with it, before the turn started) waits in its queue
/// for the sandbox, woken for now and then, rather than refused for good
/// with an interruption notice; it runs once the sandbox is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_its_sandbox_never_began_runs_once_the_sandbox_is_back() {
    let mut s = setup("sbx-unstarted", quick).await;
    let thread = s.thread("Never begun");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.dialled().await;
    let first = conn.handed(&thread).await;
    let sandbox = conn.sandbox.clone();
    let _tick = ticking(&s.clock);
    s.down(true);
    drop(conn);
    wait_for("the message parked for its sandbox", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted)).await;
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    assert!(!s.notices().contains("interrupted"), "{}", s.notices());
    s.down(false);
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox);
    let (turn, last) = conn.run(&thread).await;
    assert_eq!((turn.message.id.as_str(), turn.message.text.as_str()), (first.message.id.as_str(), "Go"), "its own message, run");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    let notices = s.notices();
    assert!(!notices.contains("interrupted") && !notices.contains("could not start"), "{notices}");
}

/// (d) F3: a message waiting for a sandbox that never comes back is refused
/// past its time to live with one note, and stays queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_its_sandbox_never_began_is_refused_with_one_note_past_its_time() {
    let mut s = setup("sbx-unstarted-ttl", quick).await;
    let thread = s.thread("Never begun");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.dialled().await;
    conn.handed(&thread).await;
    s.down(true);
    drop(conn);
    wait_for("the message parked for its sandbox", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted)).await;
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("stayed away too long") {
        assert!(tokio::time::Instant::now() < until, "never let go: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    let notices = s.notices();
    assert_eq!(notices.matches("stayed away too long").count(), 1, "one note: {notices}");
    assert!(!notices.contains("interrupted"), "{notices}");
    assert_ne!(s.state(&thread), "running");
    let queued = s.member.thread(thread.as_str()).0["queued"].to_string();
    assert!(queued.contains("Go"), "still queued: {queued}");
}

/// Grants `helper` leave to run over `conn`'s link, as a sub-agent of
/// `thread`, and begins its turn.
async fn link_helper(s: &Setup, conn: &mut Conn, thread: &ThreadId) -> ThreadId {
    let helper = grant_helper(conn, thread).await;
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
    wait_for("the helper's turn to be open", || s.hub.transcripts.view(&helper).is_some_and(|v| v.turn_open)).await;
    helper
}

/// Grants a helper of `thread` leave to run over `conn`'s link, nothing of
/// it begun.
async fn grant_helper(conn: &mut Conn, thread: &ThreadId) -> ThreadId {
    let helper: ThreadId = IdGen::new().id(now_ms());
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: thread.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(asked)).await;
    let granted = conn
        .until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if g.helper == helper || g.thread == helper => Some(Ok(())),
            HubFrame::HelperRefused(r) if r.helper == helper => Some(Err(r.reason.clone())),
            _ => None,
        })
        .await;
    assert!(granted.is_ok(), "refused: {granted:?}");
    helper
}

/// P2-1: a member who stops a thread's sandbox while a turn runs in it is
/// never undone by the hub: the cut turn is kept, the sandbox is not woken
/// for it, and the thread's next message wakes it and runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_its_member_stopped_mid_turn_is_never_woken_by_the_hub() {
    let mut s = setup("sbx-member-stop", quick).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Stopped by its member");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let sandbox = conn.sandbox.clone();
    s.member.done("sandbox.stop", json!({ "provider": s.provider.id, "sandbox": sandbox, "kill": false }));
    conn.closed().await;
    assert!(s.hub.sandbox_links.is_member_stopped(&thread));
    s.waits_for_pickup(&thread).await;
    let before = s.reaches();
    // Well past the away wait and several wakes' worth.
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    assert_eq!(s.reaches(), before, "the hub woke a sandbox its member stopped");
    assert!(s.conns.try_recv().is_err(), "dialled again");
    assert!(s.hub.transcripts.view(&thread).unwrap().pending_recovery.is_some(), "the cut turn is kept");
    // Its member's next message wakes it, and runs.
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox);
    wait_for("reached again: no longer a member's stop", || !s.hub.sandbox_links.is_member_stopped(&thread)).await;
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Again");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    wait_for("nothing kept to take up", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    conn.hands_no_turn_of(&thread, Duration::from_millis(1_500)).await;
}

/// P2-2: a sub-agent run over a thread's sandbox link is cut with it and
/// left to its parent: only the parent's turn is picked up, in the
/// parent's own sandbox; the helper is never handed a turn, never kept to
/// take up, nor made a sandbox of its own, even where helpers run in
/// sandboxes by default.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_helpers_cut_turn_is_left_to_its_parent() {
    let mut s = setup("sbx-link-helper", quick).await;
    let _tick = ticking(&s.clock);
    s.member.done("workspace.set_target", json!({ "target": format!("sandbox:{}", s.provider.id) }));
    let thread = s.thread("With a sub-agent");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let sandbox = conn.sandbox.clone();
    let helper = link_helper(&s, &mut conn, &thread).await;
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    wait_for("the helper's turn cut", || s.hub.transcripts.view(&helper).is_some_and(|v| !v.turn_open)).await;
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    assert!(s.hub.transcripts.view(&helper).unwrap().pending_recovery.is_none(), "a sub-agent is never kept to take up on its own");
    s.down(false);
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "its parent's sandbox");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, s.config.carry_on);
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    conn.hands_no_turn_of(&helper, Duration::from_millis(2_500)).await;
    assert_eq!(lines(&s.here.join("created-args")).len(), 1, "no sandbox made for the helper");
    assert!(s.conns.try_recv().is_err(), "no other sandbox dialled");
    assert!(s.hub.transcripts.view(&helper).unwrap().pending_recovery.is_none());
    let notices = s.notices();
    assert!(!notices.contains(helper.as_str()), "{notices}");
}

/// F3.2 guard: a message a member stopped before its sandbox began it is
/// never parked for the sandbox: it is said interrupted, as before, and
/// the sandbox is not woken for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_its_member_stopped_is_never_woken_for() {
    let mut s = setup("sbx-unstarted-stopped", quick).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Stopped before it began");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.dialled().await;
    conn.handed(&thread).await;
    s.down(true);
    drop(conn);
    s.member.done("thread.interrupt", json!({ "thread": thread }));
    // Past the away wait and any redial of the dropped link.
    tokio::time::sleep(Duration::from_millis(4_000)).await;
    assert!(!s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.unstarted), "parked for its sandbox");
    let before = s.reaches();
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    assert_eq!(s.reaches(), before, "woken for a stopped message");
    assert!(!s.notices().contains("stayed away too long"), "{}", s.notices());
}

/// F3.2 guard: a member cancels the message parked for its sandbox: the
/// park is let go at its next wake, and the rest of its queue is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_message_its_member_cancels_is_let_go_and_the_queue_kept() {
    let mut s = setup("sbx-unstarted-cancel", quick).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Changed its mind");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.dialled().await;
    let first = conn.handed(&thread).await;
    s.down(true);
    drop(conn);
    wait_for("the message parked for its sandbox", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted)).await;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    s.member.done("thread.queued_cancel", json!({ "thread": thread, "message": first.message.id }));
    wait_for("the park let go", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_none_or(|p| p.queued.as_deref() != Some(first.message.id.as_str()))).await;
    let queued = s.queued(&thread);
    assert!(queued.contains("Second") && !queued.contains("\"Go\""), "{queued}");
}

/// F3.2 guard: a thread archived while its message waits for its sandbox
/// is never woken for: no note, and the message stays in its queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_message_of_a_thread_archived_is_never_woken_for() {
    let mut s = setup("sbx-unstarted-archived", |config| {
        quick(config);
        // Its first wake comes after it is archived, never while archiving.
        config.crash_resume_ms = 2_500;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Put away");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.dialled().await;
    conn.handed(&thread).await;
    s.down(true);
    drop(conn);
    wait_for("the message parked for its sandbox", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted)).await;
    s.member.done("thread.archive", json!({ "thread": thread }));
    wait_for("the park let go", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    let before = s.reaches();
    // Past its first wake.
    tokio::time::sleep(Duration::from_millis(4_000)).await;
    assert_eq!(s.reaches(), before, "woken for an archived thread");
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("stayed away") && !notices.contains("interrupted"), "{notices}");
    assert!(s.queued(&thread).contains("Go"), "{}", s.queued(&thread));
}

/// F3.1 guard: a member's message sent before the wake for a turn cut
/// mid-flight runs, and the cut turn is let go as moved on from: no
/// carry-on runs after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_message_before_the_wake_runs_and_the_cut_turn_is_let_go() {
    let mut s = setup("sbx-pickup-moved-on", |config| {
        quick(config);
        // Not woken for within the test.
        config.crash_resume_ms = 600_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Moved on");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    let sandbox = conn.sandbox.clone();
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    s.down(false);
    s.member.done("thread.send", json!({ "thread": thread, "text": "New" }));
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox);
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "New");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    wait_for("the cut turn let go", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    conn.hands_no_turn_of(&thread, Duration::from_millis(1_500)).await;
}

/// A member stops the turn a parked carry-on waits for its sandbox in,
/// with a message of theirs queued behind it: the carry-on goes with the
/// turn, and what then heads the queue is their message, never taken for
/// the stopped turn's own. It runs once the sandbox is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_parked_carry_on_waits_for_its_sandbox_keeps_the_message_behind_it() {
    let mut s = setup("sbx-parked-stopped-waking", |config| {
        parked_quick(config);
        // Only the provider's own failure ends a wait for the sandbox.
        config.sandbox_wake_ms = 60_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    s.parked(&thread).await;
    // Let out by the member's message, its wake slow to fail, and only for
    // now. A moment on by the hub's clock, which keys each failed start.
    s.refuse(UNREACHED);
    std::fs::write(s.here.join("slow"), "4").unwrap();
    s.clock.advance(1_000);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Count the links" }));
    wait_for("the carry-on's turn to wait for the sandbox", || s.member.thread(thread.as_str()).0["sandbox_status"].is_string()).await;
    let (row, _) = s.member.thread(thread.as_str());
    let turn = row["turn"].as_str().expect("its turn").to_owned();
    assert!(row["queued"][0]["text"].as_str().is_some_and(|text| text.contains(&s.config.carry_on)), "the carry-on heads the queue: {row}");

    s.clock.advance(1_000);
    s.member.done("thread.interrupt", json!({ "thread": thread }));
    wait_for("the stopped turn to end", || s.member.thread(thread.as_str()).0["last_turn"]["turn"].as_str() == Some(turn.as_str())).await;
    let (row, _) = s.member.thread(thread.as_str());
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    let queued = row["queued"].to_string();
    assert!(!queued.contains(&s.config.carry_on), "the hub's words went with the stop: {row}");
    assert!(queued.contains("Count the links"), "the member's message was taken for the stopped turn's: {row}");

    // That wake fails under the message's own turn: it waits for the sandbox.
    wait_for("the member's message parked for the sandbox", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted)).await;
    let _ = std::fs::remove_file(s.here.join("slow"));
    s.down(false);
    let mut conn = s.dialled().await;
    let (next, last) = conn.run(&thread).await;
    assert_eq!(next.message.text, "Count the links");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
}

/// The same with nothing of anyone's behind it, the carry-on let out by the
/// hub's own next try: stopped while that try waits for its sandbox, the
/// turn ends, the carry-on with it, and the sandbox back runs neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_carry_on_waits_for_its_sandbox_lets_it_go_for_good() {
    let mut s = setup("sbx-carry-on-stopped-waking", |config| {
        parked_quick(config);
        config.sandbox_wake_ms = 60_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    s.parked(&thread).await;
    s.refuse(UNREACHED);
    std::fs::write(s.here.join("slow"), "4").unwrap();
    wait_for("the carry-on's turn to wait for the sandbox", || {
        let (row, _) = s.member.thread(thread.as_str());
        row["state"] == "running" && row["sandbox_status"].is_string()
    })
    .await;
    let turn = s.member.thread(thread.as_str()).0["turn"].as_str().expect("its turn").to_owned();

    s.member.done("thread.interrupt", json!({ "thread": thread }));
    wait_for("the stopped turn to end", || s.member.thread(thread.as_str()).0["last_turn"]["turn"].as_str() == Some(turn.as_str())).await;
    let (row, _) = s.member.thread(thread.as_str());
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(!row["queued"].to_string().contains(&s.config.carry_on), "the hub's words went with the stop: {row}");

    // The wake under way fails first (it takes the 4 s of `slow`): a message
    // sent before it does would wait on that wake, and be refused with it.
    tokio::time::sleep(Duration::from_secs(6)).await;
    let _ = std::fs::remove_file(s.here.join("slow"));
    s.down(false);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_ne!(s.member.thread(thread.as_str()).0["state"], "running", "taken up again after its stop");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Count the links" }));
    let mut conn = s.dialled().await;
    let (next, _) = conn.run(&thread).await;
    assert!(next.message.text.contains("Count the links") && !next.message.text.contains(&s.config.carry_on), "{}", next.message.text);
}

/// P1-1: a message its sandbox was handed and never began, whose next
/// start finds the sandbox still away before the away wait (here: the hub
/// restarted, and its look at every thread starts it again), parks for
/// its sandbox and stays in its queue: never taken for delivered as that
/// failed start ends. It runs, once, when the sandbox is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handed_message_a_start_finds_no_sandbox_for_stays_queued_and_runs_once() {
    let mut s = setup("sbx-unstarted-no-node", |config| {
        quick(config);
        // The away wait never comes first.
        config.node_away_ms = 600_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Handed, then restarted");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.dialled().await;
    let first = conn.handed(&thread).await;
    let sandbox = conn.sandbox.clone();
    s.down(true);
    // Stopped with the link up, so nothing of the stopping hub races the
    // start the next one makes.
    let mut s = s.restart_keeping(conn).await;
    wait_for("the message parked for its sandbox", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted)).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let queued = s.queued(&thread);
    assert!(queued.contains(first.message.id.as_str()), "taken out of its queue: {queued}");
    s.down(false);
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox);
    let (turn, last) = conn.run(&thread).await;
    assert_eq!((turn.message.id.as_str(), turn.message.text.as_str()), (first.message.id.as_str(), "Go"));
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    conn.hands_no_turn_of(&thread, Duration::from_millis(1_500)).await;
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("interrupted"), "{notices}");
}

/// P2-A: a sub-agent's turn running over a link whose sandbox is found
/// gone as the link is dialled again ends with the link, never left
/// running for good with nothing to end it (its link forgotten, no away
/// wait ever cuts it).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_helpers_turn_ends_when_its_link_is_let_go() {
    let mut s = setup("sbx-helper-let-go", |config| {
        quick(config);
        // The redial finds the sandbox gone before any away wait cuts the
        // helper's turn itself.
        config.node_away_ms = 600_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Its sandbox goes");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let helper = link_helper(&s, &mut conn, &thread).await;
    let sandbox = conn.sandbox.clone();
    std::fs::remove_dir_all(s.here.join("boxes").join(&sandbox)).unwrap();
    drop(conn);
    // Dialled again for the turns open over it, found gone and let go: its
    // thread is made a fresh sandbox.
    let conn = s.dialled().await;
    assert_ne!(conn.sandbox, sandbox);
    // Its own turn runs: made again by the redial (HC-R2 FU-2 R2).
    assert_eq!(lines(&s.here.join("created-args")).len(), 2);
    let until = tokio::time::Instant::now() + WITHIN;
    while s.state(&helper) == "running" || s.hub.transcripts.view(&helper).is_some_and(|v| v.turn_open) {
        assert!(tokio::time::Instant::now() < until, "the helper's turn was left running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(s.hub.transcripts.view(&helper).is_some_and(|v| v.link.is_none()), "no longer its link's");
}

impl Conn {
    /// `thread` calls the hub's `tool` over this link, as call `call`.
    async fn tool(&mut self, thread: &ThreadId, call: &str, tool: &str, arguments: serde_json::Value) {
        self.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.to_owned(), thread: thread.clone(), tool: tool.to_owned(), arguments, at: now_ms() })).await;
    }

    /// The answer to `call`, nothing said of it to the hub.
    async fn result(&mut self, call: &str) -> ToolResult {
        self.until("the tool's answer", |f| match f {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        })
        .await
    }
}

/// A thread whose turn is over asks for the outcome of a consult it began in
/// it, over its sandbox's link, with no turn running.
struct Waits {
    s: Setup,
    _tick: tokio::task::JoinHandle<()>,
    conn: Conn,
    /// Whose sandbox it is.
    thread: ThreadId,
    /// Who waits: the thread, or its helper over the same link.
    asker: ThreadId,
    /// The machine the consult runs on, and its job there.
    laptop: StandIn,
    job: AskHarness,
    consult: String,
}

/// `laptop` answers the consult's `job`.
async fn settles(laptop: &mut StandIn, job: &AskHarness) {
    let answer = HarnessAnswer { id: job.id.clone(), text: Some("Outer first.".into()), error: None, node_trouble: false, ..HarnessAnswer::default() };
    laptop.send(&NodeFrame::HarnessAnswer(answer)).await;
}

const ASKED_MODEL: &str = "test-model-x";

impl Waits {
    /// `by_helper`: a helper of the thread's, run over its link, is who
    /// asks and waits. No away wait of the link's comes within the test.
    async fn open(name: &str, by_helper: bool) -> Waits {
        let mut s = setup(name, |config| {
            quick(config);
            config.node_away_ms = 600_000;
        })
        .await;
        let _tick = ticking(&s.clock);
        std::fs::write(s.here.join("consults"), "").unwrap();
        s.member.harness("claude-code");
        s.member.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
        s.member.done("model.add", json!({ "name": ASKED_MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": ASKED_MODEL }] }, "accounts": ["Plain"] }));
        let node: NodeId = IdGen::new().id(now_ms());
        s.member.done("node.pair", json!({ "id": node, "name": "the laptop", "public_key": pill_hub::keys::digest("the laptop's key") }));
        let mut laptop = StandIn::welcomed_asking(&format!("ws://{}", s.hub.node_address()), node.as_str(), "the laptop's key", &["claude-code"]).await;

        let thread = s.thread("Waits at rest");
        let (mut conn, seq) = s.turn_open(&thread, "Start").await;
        let asker = if by_helper { link_helper(&s, &mut conn, &thread).await } else { thread.clone() };
        conn.tool(&asker, "c-ask", "consult_model", json!({ "question": "Which lock first?", "model": ASKED_MODEL, "harness": "claude-code", "blocking": false })).await;
        let asked = conn.result("c-ask").await;
        assert_eq!(asked.error, None, "{asked:?}");
        let said: serde_json::Value = serde_json::from_str(&asked.content).unwrap();
        let consult = said["consult_id"].as_str().unwrap_or_else(|| panic!("no consult: {said}")).to_owned();
        conn.send(&NodeFrame::Applied(Applied { id: asked.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
        let job = laptop
            .until("the consult's job", |f| match f {
                HubFrame::AskHarness(ask) if ask.id.starts_with("ask:consult:") => Some(ask.clone()),
                _ => None,
            })
            .await;
        if by_helper {
            conn.finish(&asker, 1).await;
        }
        let last = conn.finish(&thread, seq).await;
        s.rests(&mut conn, &thread, last, &asker).await;
        conn.tool(&asker, "c-wait", "op_wait", json!({ "id": consult, "wait_ms": 120_000 })).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        Waits { s, _tick, conn, thread, asker, laptop, job, consult }
    }

    /// The wait answers with the outcome, its node saying nothing of it, and
    /// nothing is said into the thread.
    async fn answered(&mut self) {
        let result = self.conn.result("c-wait").await;
        let said: serde_json::Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!((said["status"].as_str(), said["answer"].as_str()), (Some("done"), Some("Outer first.")), "{said}");
        self.s.hub.settle().await;
        let asker = self.asker.clone();
        assert!(!self.s.queued(&asker).contains(&self.consult), "held for its node's word");
    }
}

/// #88513 P2-1: a thread at rest whose sandbox is let go for good is told
/// what an `op_wait` it made there between turns took, or still waited for,
/// at once: nothing over its link says so, and mostly no away wait looks at
/// it. Once. Let go each way there is: its member kills it (`teardown`), its
/// member's stop finds it gone at its provider (`expire_gone`), and its
/// dropped link, dialled again, does (`expire`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_between_turns_is_let_go_with_its_sandbox_and_its_thread_told() {
    for (how, in_flight) in [("killed", true), ("killed", false), ("gone", true), ("gone", false), ("lost", true), ("lost", false)] {
        let mut w = Waits::open(&format!("sbx-wait-{how}-{in_flight}"), false).await;
        let (thread, sandbox) = (w.thread.clone(), w.conn.sandbox.clone());
        if !in_flight {
            settles(&mut w.laptop, &w.job).await;
            w.answered().await;
        }
        if how != "killed" {
            std::fs::remove_dir_all(w.s.here.join("boxes").join(&sandbox)).unwrap();
        }
        if how != "lost" {
            // Refused, where it is gone: said so, and let go all the same.
            let stopped = w.s.member.cmd("sandbox.stop", json!({ "provider": w.s.provider.id, "sandbox": sandbox, "kill": how == "killed" }));
            assert_eq!(stopped.is_ok(), how == "killed", "{stopped:?}");
        } else {
            let links = w.s.hub.sandbox_links.clone();
            drop(w.conn);
            wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
            assert!(links.redial_for_tests(&thread, &w.s.provider, EnsureOpts::default()).await.is_err(), "{how}: found gone");
        }
        assert!(w.s.hub.sandbox_links.binding(&thread).is_none_or(|b| b.sandbox_id != sandbox), "{how}: let go");
        w.s.hub.settle().await;
        if in_flight {
            settles(&mut w.laptop, &w.job).await;
        }
        // Woken for it, in a sandbox made for that turn.
        let mut fresh = w.s.dialled().await;
        assert_ne!(fresh.sandbox, sandbox);
        let (turn, last) = fresh.run(&thread).await;
        assert!(turn.message.text.contains("Outer first.") && turn.message.text.contains(&w.consult), "{how}, in flight {in_flight}: {}", turn.message.text);
        w.s.member.at_rest(thread.as_str(), last - 1, WITHIN);
        fresh.hands_no_turn_of(&thread, Duration::from_millis(1_500)).await;
    }
}

/// #88513 P2-1: a helper that ran over the link, at rest, is told too as its
/// thread's sandbox is let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_wait_between_turns_is_let_go_with_its_threads_sandbox() {
    let mut w = Waits::open("sbx-wait-helper", true).await;
    let (helper, sandbox) = (w.asker.clone(), w.conn.sandbox.clone());
    w.s.member.done("sandbox.stop", json!({ "provider": w.s.provider.id, "sandbox": sandbox, "kill": true }));
    assert!(w.s.hub.transcripts.view(&helper).is_some_and(|v| v.link.is_none()), "no longer its link's");
    w.s.hub.settle().await;
    settles(&mut w.laptop, &w.job).await;
    let until = tokio::time::Instant::now() + WITHIN;
    while !w.s.member.thread(helper.as_str()).0.to_string().contains("Outer first.") {
        assert!(tokio::time::Instant::now() < until, "the helper was never told: {}", w.s.member.thread(helper.as_str()).0);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Config for the drop-loop tests: the away wait comes a few seconds after
/// a drop that is not dialled again (never between drops that are, each
/// dialled again within a second or two, or a few on a loaded machine), and
/// nothing wakes the sandbox for a message parked by it within the test.
fn drop_loop(config: &mut Config) {
    config.node_away_ms = 8_000;
    config.no_node_ms = 600_000;
    config.crash_resume_ms = 600_000;
    config.retry_most_ms = 600_000;
    config.sandbox_wake_ms = 600_000;
}

/// How many drops in a row, with no turn over the link moving on, the hub
/// dials again (`sandbox_links::DROP_REDIALS`).
const DROP_REDIALS: usize = 5;

/// HC-R2 FU-2 R1: a sandbox server that drops its link each time the turn
/// is handed again (a message that crashes it, say) is dialled again only
/// so many times in a row: then the link is left down, the away wait takes
/// the turn's message (parked for the sandbox), and nothing dials it again.
/// The sandbox asked for while its redialled link is up, as the runner does
/// when it takes the link's `NodeUp` before the redial has it marked
/// welcomed, starts no fresh count.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_that_drops_each_time_its_turn_is_handed_is_left_to_the_away_wait() {
    let mut s = setup("sbx-redial-bounded", drop_loop).await;
    // Each drop's away wait its own (by when the link went), as it would be.
    let _tick = ticking(&s.clock);
    let thread = s.thread("Dropped as handed");
    let mut conn = s.linked(&thread).await;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let first = conn.handed(&thread).await;
    let sandbox = conn.sandbox.clone();
    for drop_at in 0..DROP_REDIALS {
        drop(conn);
        conn = s.dialled().await;
        assert_eq!(conn.sandbox, sandbox, "drop {drop_at}: the same sandbox");
        let again = conn.handed(&thread).await;
        assert_eq!(again.id, first.id, "drop {drop_at}: the same frame handed again");
        let link = s.hub.sandbox_links.ensure_ready(&thread, std::slice::from_ref(&s.provider), EnsureOpts::default()).await;
        assert_eq!(link, Ok(s.link(&thread)), "drop {drop_at}: found up");
    }
    let before = s.reaches();
    drop(conn);
    wait_for("the message parked for its sandbox by the away wait", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted)).await;
    // Well past every try a redial would have made.
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    assert!(s.conns.try_recv().is_err(), "dialled again past the bound");
    assert_eq!(s.reaches(), before, "reached again past the bound");
    assert_eq!(lines(&s.here.join("created-args")).len(), 1);
    assert!(!s.notices().contains("interrupted"), "{}", s.notices());
}

/// M1 (itm_01MAG0C4F1YXNDR6SBFQTKRT2A): the late `SandboxReady` of the wake
/// that made a link, taken once that link has dropped with its turn handed
/// and not begun, has the runner wake the sandbox again. Such a wake (made
/// here at every drop, as the runner makes it) leaves the turn to the
/// link's redial: it never dials beside it, nor starts the count of drops
/// in a row afresh, nor dials once that count is spent. The away wait then
/// parks the message, which is woken for as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_come_after_its_turns_link_dropped_never_starts_the_count_afresh() {
    let mut s = setup("sbx-redial-late-ready", drop_loop).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Woken late");
    let links = s.hub.sandbox_links.clone();
    let mut conn = s.linked(&thread).await;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let first = conn.handed(&thread).await;
    for drop_at in 0..DROP_REDIALS {
        drop(conn);
        wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
        links.wake(&thread, vec![s.provider.clone()], EnsureOpts::default());
        conn = s.dialled().await;
        assert_eq!(conn.handed(&thread).await.id, first.id, "drop {drop_at}: the same frame handed again");
    }
    let before = s.reaches();
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    // Before the redial finds the count spent, and after.
    links.wake(&thread, vec![s.provider.clone()], EnsureOpts::default());
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    links.wake(&thread, vec![s.provider.clone()], EnsureOpts::default());
    wait_for("the message parked for its sandbox by the away wait", || parked_unstarted(&s, &thread)).await;
    assert!(s.conns.try_recv().is_err(), "dialled again past the bound");
    assert_eq!(s.reaches(), before, "reached again past the bound");
    assert_eq!(s.creates(), 1);

    // Parked, it is no longer the redial's: a wake reaches the sandbox.
    links.wake(&thread, vec![s.provider.clone()], EnsureOpts::default());
    s.dialled().await;
    assert!(!s.notices().contains("interrupted"), "{}", s.notices());
}

/// A wake of a thread whose link dropped with no turn handed on it is no
/// redial's to make: it dials at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_after_an_idle_link_dropped_dials_at_once() {
    let mut s = setup("sbx-redial-idle-wake", drop_loop).await;
    let thread = s.thread("Idle, dropped, woken");
    let links = s.hub.sandbox_links.clone();
    let conn = s.linked(&thread).await;
    let sandbox = conn.sandbox.clone();
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    // Idle, so the redial never dials: only this wake does.
    links.wake(&thread, vec![s.provider.clone()], EnsureOpts::default());
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Next" }));
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Next");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.creates(), 1);
}

/// HC-R2 FU-2 R1: drops with a turn begun and ended over the link between
/// each are each dialled again, past the bound on drops in a row: a run is
/// counted only while nothing moves on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drops_with_turns_run_between_them_are_each_dialled_again() {
    let mut s = setup("sbx-redial-progress", drop_loop).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Busy, and dropped");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Turn 0" }));
    let mut conn = s.dialled().await;
    let sandbox = conn.sandbox.clone();
    for round in 0..DROP_REDIALS + 2 {
        let first = conn.handed(&thread).await;
        drop(conn);
        conn = s.dialled().await;
        assert_eq!(conn.sandbox, sandbox, "round {round}: dialled again, the same sandbox");
        let (again, last) = conn.run(&thread).await;
        assert_eq!((again.id.as_str(), again.message.text.as_str()), (first.id.as_str(), format!("Turn {round}").as_str()), "round {round}");
        s.member.at_rest(thread.as_str(), last - 1, WITHIN);
        if round + 1 < DROP_REDIALS + 2 {
            s.member.done("thread.send", json!({ "thread": thread, "text": format!("Turn {}", round + 1) }));
        }
    }
    assert_eq!(lines(&s.here.join("created-args")).len(), 1);
    assert!(!s.notices().contains("interrupted"), "{}", s.notices());
}

/// HC-R2 FU-2 R2: a dropped link's redial that finds the sandbox of a
/// thread with no turn of its own gone lets it go and makes it none: the
/// thread is made one only for a turn of its own. Driven through the
/// redial's own path (`redial_for_tests`, as `ended()` makes it) with the
/// thread provably idle, so nothing races its gate. (A helper's turn over
/// the link ends as the sandbox is let go, and a thread whose own turn runs
/// is made one again by the redial itself:
/// `a_link_helpers_turn_ends_when_its_link_is_let_go`.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_redial_that_finds_an_idle_threads_sandbox_gone_makes_it_none() {
    let mut s = setup("sbx-redial-gone-idle", |config| {
        quick(config);
        config.node_away_ms = 600_000;
    })
    .await;
    let thread = s.thread("Idle, its sandbox gone");
    let (mut conn, seq) = s.turn_open(&thread, "Start").await;
    let last = conn.finish(&thread, seq).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let sandbox = conn.sandbox.clone();
    std::fs::remove_dir_all(s.here.join("boxes").join(&sandbox)).unwrap();
    drop(conn);
    let links = s.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    let creates = |here: &Path| lines(&here.join("calls")).iter().filter(|call| call.starts_with("create ")).count();
    assert_eq!(creates(&s.here), 1);
    assert_ne!(s.state(&thread), "running", "idle");
    assert_eq!(links.binding(&thread).map(|b| b.state), Some(BindingState::Running));

    let redialled = links.redial_for_tests(&thread, &s.provider, EnsureOpts::default()).await;
    assert!(redialled.is_err(), "made one for an idle thread: {redialled:?}");
    assert!(links.binding(&thread).is_none(), "its sandbox let go");
    assert_eq!(creates(&s.here), 1, "no fresh sandbox for an idle thread");
    assert!(s.conns.try_recv().is_err(), "no sandbox dialled");

    // Its own next turn makes it one.
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.dialled().await;
    assert_ne!(conn.sandbox, sandbox, "a fresh sandbox");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Again");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(creates(&s.here), 2, "made again for its own turn, once");
}

// ------------------------------------------- stuck-queued: a fresh message
// whose sandbox could not be made (itm_01MA6ZX512G687509TRC4M9AV2, P1)

/// What a provider says when its endpoint is not reached in time (the live
/// report's own words): for now.
const UNREACHED: &str = r#"{"error":{"code":"network","message":"endpoint: boat.dev could not be reached: no answer within 25 s"}}"#;
/// What a provider says when a sleeping sandbox's resume is not answered in
/// time (a scheduled wake's live report): for now.
const RESUME_UNREACHED: &str = r#"{"error":{"code":"network","message":"boat.dev could not be reached: no answer within 25 s"}}"#;
/// What E2B's plugin says when a sandbox's pause outlasts its resume: for
/// now by its code alone, which its words lack.
const RESUME_STOPPING: &str = r#"{"error":{"code":"sandbox_stopping","message":"E2B was still pausing sbx_1 when the call's time was up"}}"#;
/// What a provider says of a key it refuses: for good.
const KEY_REFUSED: &str = r#"{"error":{"code":"auth","message":"401 unauthorized: the key was refused"}}"#;

/// What a provider paused by its operator says (Home Sandbox's, #48008):
/// for now, never for good.
const PROVIDER_PAUSED: &str = r#"{"error":{"code":"provider_paused","message":"home-sandboxd is paused by operator"}}"#;

/// Whether `thread`'s head message waits parked for its sandbox (F3).
fn parked_unstarted(s: &Setup, thread: &ThreadId) -> bool {
    s.hub.transcripts.view(thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted)
}

/// A member's first message to a thread whose sandbox cannot be made for
/// now (its provider not reached) is never left queued for good: it waits
/// parked for its sandbox, unsaid, made again and again less often, and
/// runs once the provider is back, with nothing kept after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_message_whose_sandbox_could_not_be_made_for_now_waits_and_runs_once_it_can() {
    let mut s = setup("sbx-fresh-transient", quick).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Never made");
    s.refuse(UNREACHED);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    let first = s.creates();
    wait_for("its sandbox made again", || s.creates() > first).await;
    assert!(parked_unstarted(&s, &thread), "parked still");
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("stayed away"), "{notices}");
    assert!(s.queued(&thread).contains("Go"), "{}", s.queued(&thread));

    s.down(false);
    let mut conn = s.dialled().await;
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Go", "its own message, run");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    conn.hands_no_turn_of(&thread, Duration::from_millis(1_500)).await;
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("stayed away"), "{notices}");
}

/// itm_01MAHXZ2PBMKSDHB9H6BACFCNP: a message to a thread whose sandbox
/// sleeps, its resume not answered in time, waits parked and is tried again
/// by itself after `sandbox_wake_retry_ms`, however long a turn waits for a
/// node (`no_node_ms`): it runs in the same sandbox soon after its provider
/// answers, with nothing sent to it meanwhile and nothing left queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sleeping_sandbox_whose_resume_timed_out_is_woken_again_soon_whatever_a_nodes_wait() {
    a_refused_resume_is_tried_again_by_itself("sbx-asleep-resume-timeout", RESUME_UNREACHED, "could not be reached: no answer within 25 s").await;
}

/// The same of a sandbox still stopping as its resume's time ran out, said
/// by the plugin's code alone: its turn is interrupted, never failed, and
/// its message is never stranded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_still_stopping_as_it_is_resumed_is_woken_again_by_itself() {
    a_refused_resume_is_tried_again_by_itself("sbx-asleep-resume-stopping", RESUME_STOPPING, "sandbox_stopping: resume: E2B was still pausing").await;
}

/// A message to a thread whose sandbox sleeps, its resume refused for now
/// with `refusal` (its turn's end saying `said`), runs by itself once the
/// provider answers.
async fn a_refused_resume_is_tried_again_by_itself(name: &str, refusal: &str, said: &str) {
    let mut s = setup(name, |config| {
        quick(config);
        // Were the tries spaced by a node's wait, or capped low enough to
        // hide it, none would come within this test's waits.
        config.no_node_ms = 60_000;
        config.retry_most_ms = 60_000;
        config.sandbox_wake_retry_ms = 400;
        config.crash_resume_ms = 200;
        // The resume's failure, not the wait running out, ends each start.
        config.sandbox_wake_ms = 10_000;
    })
    .await;
    let thread = s.thread("Woken on a schedule");
    let mut conn = s.linked(&thread).await;
    let sandbox = conn.sandbox.clone();
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1, "idle: put to sleep");
    conn.closed().await;
    assert_eq!(s.hub.sandbox_links.binding(&thread).map(|b| b.state), Some(BindingState::Sleeping));

    let _tick = ticking(&s.clock);
    let resumes = |s: &Setup| lines(&s.here.join("calls")).iter().filter(|call| call.starts_with("resume ")).count();
    let before = resumes(&s);
    s.refuse(refusal);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Check the run" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    let until = tokio::time::Instant::now() + WITHIN;
    while s.how_ended(&thread) != "interrupted" {
        assert!(tokio::time::Instant::now() < until, "its turn ended as {:?}, not interrupted", s.how_ended(&thread));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let row = s.member.thread(thread.as_str()).0;
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains(said)), "{row}");
    assert!(row["queued"].to_string().contains("Check the run"), "{row}");
    let first = resumes(&s);
    assert!(first > before, "its resume was asked for");
    wait_for("its sandbox resumed again by itself", || resumes(&s) > first).await;

    s.down(false);
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox, woken");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Check the run", "its own message, run");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    assert_eq!(s.how_ended(&thread), "completed");
    let row = s.member.thread(thread.as_str()).0;
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing left queued: {row}");
    assert_eq!(s.creates(), 1, "never made again");
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("stayed away"), "{notices}");
}

/// #48008: a member's first message to a thread whose provider is paused
/// by its operator is never said failed nor let go: it waits parked for
/// its sandbox, made again less often, and runs once the provider is
/// unpaused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_message_whose_provider_is_paused_by_its_operator_waits_and_runs_once_unpaused() {
    let mut s = setup("sbx-fresh-provider-paused", quick).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Paused provider");
    s.refuse(PROVIDER_PAUSED);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    let first = s.creates();
    wait_for("its sandbox made again", || s.creates() > first).await;
    assert!(parked_unstarted(&s, &thread), "parked still");
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("stayed away"), "never said failed: {notices}");
    assert!(s.queued(&thread).contains("Go"), "{}", s.queued(&thread));

    s.down(false);
    let mut conn = s.dialled().await;
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Go", "its own message, run");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
}

/// #48008 (Review 1 P2-2): a message parked for its sandbox whose wake is
/// then refused for another reason (here its provider's key, said once) is
/// no longer held as parked for its sandbox: the routing changing lets it
/// out again, and it runs once its provider takes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_head_refused_since_for_another_reason_is_let_out_by_the_routing() {
    let mut s = setup("sbx-parked-then-refused-then-repaired", quick).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Paused, then refused");
    s.refuse(PROVIDER_PAUSED);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    s.refuse(KEY_REFUSED);
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("could not start") {
        assert!(tokio::time::Instant::now() < until, "never said: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    wait_for("the park let go", || !parked_unstarted(&s, &thread)).await;
    let creates = s.creates();
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    assert_eq!(s.creates(), creates, "refused, never tried again by itself");

    // The provider takes it again, and the routing changes: let out.
    s.down(false);
    s.member.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    let mut conn = s.dialled().await;
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Go", "its own message, run");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
}

/// #48008 (Review 2 P2-1): a message parked for its sandbox at a paused
/// provider that waited past its time to live is no longer held as parked
/// for its sandbox: refused as any other, the routing changing lets it out
/// again, and it runs once its provider is unpaused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_message_expired_past_its_time_is_let_out_by_the_routing() {
    let mut s = setup("sbx-paused-expired-then-repaired", quick).await;
    let thread = s.thread("Paused too long");
    s.refuse(PROVIDER_PAUSED);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("stayed away too long") {
        assert!(tokio::time::Instant::now() < until, "never let go: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    assert!(s.queued(&thread).contains("Go"), "still queued: {}", s.queued(&thread));

    // Unpaused, and the routing changes: let out, and it runs.
    let _tick = ticking(&s.clock);
    s.down(false);
    s.member.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    let mut conn = s.dialled().await;
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Go", "its own message, run");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
}

/// A first message whose sandbox its provider refuses for good (its key)
/// is never parked: its start's failure is said at once, once, and nothing
/// is tried again by itself; it stays queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_message_whose_sandbox_is_refused_for_good_is_said_at_once_and_never_tried_again() {
    let mut s = setup("sbx-fresh-permanent", |config| {
        quick(config);
        // Its wait for the sandbox outlasts a slow start: the refusal
        // itself, not the wait running out, ends the start.
        config.sandbox_wake_ms = 10_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Refused");
    s.refuse(KEY_REFUSED);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("could not start") {
        assert!(tokio::time::Instant::now() < until, "never said: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!parked_unstarted(&s, &thread), "parked for a refusal for good");
    let creates = s.creates();
    // Past several of a park's wakes.
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    assert_eq!(s.creates(), creates, "tried again by itself");
    assert!(!parked_unstarted(&s, &thread));
    let notices = s.notices();
    assert_eq!(notices.matches("could not start").count(), 1, "one note: {notices}");
    assert!(notices.contains("401 unauthorized"), "{notices}");
    assert_ne!(s.state(&thread), "running");
    assert!(s.queued(&thread).contains("Go"), "still queued: {}", s.queued(&thread));
}

/// What a provider says of a sandbox whose server could not start, in words
/// that say neither that it passes nor that it is for good (a live thread's
/// own, `itm_01MAGHJ7JYP96ZYXDQJJF0Q0XT`).
const UNSTARTABLE: &str = r#"{"error":{"code":"failed","message":"the sandbox server stopped as it started (exit 1): unable to open database file"}}"#;

/// `thread`'s last turn, once one after `before` ended failed.
async fn failed_after(s: &mut Setup, thread: &ThreadId, before: &serde_json::Value) -> serde_json::Value {
    let until = tokio::time::Instant::now() + WITHIN;
    loop {
        let row = s.member.thread(thread.as_str()).0;
        let last = &row["last_turn"];
        if last["how"] == "failed" && last["turn"] != *before && row["state"] != "running" {
            return last["turn"].clone();
        }
        assert!(tokio::time::Instant::now() < until, "no turn failed since: {row}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// `thread`'s sandbox is not made again by itself: none asked for in a
/// while, its message still queued and no turn of its running.
async fn left_alone(s: &mut Setup, thread: &ThreadId, what: &str) {
    let creates = s.creates();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(s.creates(), creates, "tried again: {what}");
    assert_ne!(s.state(thread), "running", "{what}");
    assert!(s.queued(thread).contains("Go"), "still queued: {}", s.queued(thread));
}

/// A setup whose thread's first message (`Go`) failed as its sandbox could
/// not be started, its provider answering `refusal`, not known to pass (or
/// let go after a few tries) and told as `said`. The thread and that turn.
/// A start has longer than the provider takes to say so, so the failure
/// itself ends the turn.
async fn unstartable(name: &str, refusal: &str, said: &str) -> (Setup, tokio::task::JoinHandle<()>, ThreadId, serde_json::Value) {
    let mut s = setup(name, |config| {
        quick(config);
        config.sandbox_wake_ms = 10_000;
    })
    .await;
    let tick = ticking(&s.clock);
    let thread = s.thread("Unstartable");
    s.refuse(refusal);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let failed = failed_after(&mut s, &thread, &serde_json::Value::Null).await;
    assert!(!parked_unstarted(&s, &thread), "not known to pass: not parked");
    left_alone(&mut s, &thread, "as it failed").await;
    let notices = s.notices();
    assert_eq!(notices.matches("could not start:").count(), 1, "one note: {notices}");
    assert!(notices.contains(said), "{notices}");
    (s, tick, thread, failed)
}

/// itm_01MAGHJ7JYP96ZYXDQJJF0Q0XT: a message whose sandbox could not be
/// started, for a reason known neither to pass nor to be for good, is not
/// tried again as another thread's sandbox connects, nor for a line of the
/// hub's own queued behind it: each would only start it to fail again. A
/// member's message runs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_whose_sandbox_could_not_be_started_is_left_by_another_link_and_a_hub_line() {
    left_by_another_link_and_a_hub_line("sbx-unstartable-held", UNSTARTABLE, "unable to open database file").await;
}

/// The same for a start its provider refused for good (its key): another
/// link coming up mends no key (`waves/active` #65014 P2-1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_whose_sandbox_was_refused_for_good_is_left_by_another_link_and_a_hub_line() {
    left_by_another_link_and_a_hub_line("sbx-refused-held", KEY_REFUSED, "401 unauthorized").await;
}

/// What the hub says of a repository whose clone is past its own time, the
/// repository named for a word of a refusal.
const SLOW_CLONE: &str = r#"{"error":{"code":"failed","message":"https://github.com/acme/billing.git could not be seeded: its clone took longer than 180 s (timed out)"}}"#;

/// A message whose repository's clone is too slow for its sandbox waits
/// parked and is tried again, a slow forge passing, but only a few times: a
/// repository that never clones in time is then said once, with why, never
/// a fresh sandbox made for it again and again until its time to live.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_whose_repository_clones_too_slowly_is_tried_a_few_times_then_said() {
    let (mut s, _tick, _, _) = unstartable("sbx-slow-clone", SLOW_CLONE, "its clone took longer than 180 s").await;
    assert_eq!(s.creates(), 4, "its first try and three more");
    assert!(!s.notices().contains("stayed away"), "{}", s.notices());
}

/// Only slow clones count towards those few tries: a provider not reached
/// for as many tries first leaves a slow clone all of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_clone_after_other_passing_failures_still_has_all_its_own_tries() {
    let mut s = setup("sbx-slow-clone-after", |config| {
        quick(config);
        config.sandbox_wake_ms = 10_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Slow after");
    let pending = |s: &Setup| s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).filter(|p| p.parked && p.unstarted);
    s.refuse(UNREACHED);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("three wakes spent on a provider not reached", || pending(&s).is_some_and(|p| p.wakes >= 3)).await;
    assert_eq!(pending(&s).map(|p| p.slow_clones), Some(0), "no clone was slow yet");

    s.refuse(SLOW_CLONE);
    wait_for("the first slow clone parked again", || pending(&s).is_some_and(|p| p.slow_clones == 1)).await;
    let first = s.creates();
    assert!(!s.notices().contains("could not start"), "nothing said yet: {}", s.notices());

    failed_after(&mut s, &thread, &serde_json::Value::Null).await;
    assert_eq!(s.creates(), first + 3, "three more tries after its first slow clone");
    assert!(!parked_unstarted(&s, &thread), "let go");
    left_alone(&mut s, &thread, "its slow clones spent").await;
    let notices = s.notices();
    assert_eq!(notices.matches("could not start:").count(), 1, "one note: {notices}");
    assert!(notices.contains("its clone took longer than 180 s"), "{notices}");
}

/// Let go so, it is left as one refused for good is: another link coming up
/// makes no clone faster, and would have it tried a few times over again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_whose_repository_cloned_too_slowly_is_left_by_another_link_and_a_hub_line() {
    left_by_another_link_and_a_hub_line("sbx-slow-clone-held", SLOW_CLONE, "its clone took longer than 180 s").await;
}

async fn left_by_another_link_and_a_hub_line(name: &str, refusal: &str, said: &str) {
    let (mut s, _tick, thread, _) = unstartable(name, refusal, said).await;

    // The provider makes sandboxes again: another thread's link comes up,
    // and nothing is made for this one, which would start now.
    s.down(false);
    let other = s.thread("Another");
    s.member.done("thread.send", json!({ "thread": other, "text": "Hello" }));
    let mut first = s.dialled().await;
    let (turn, last) = first.run(&other).await;
    assert_eq!(turn.message.text, "Hello");
    s.member.at_rest(other.as_str(), last - 1, WITHIN);
    left_alone(&mut s, &thread, "as another thread's sandbox connected").await;

    // Nor for a wake of its own.
    s.member.done("wake.set", json!({ "target": { "kind": "thread", "thread": thread }, "due_at": s.clock.now() + 300 }));
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.queued(&thread).contains("wake:") {
        assert!(tokio::time::Instant::now() < until, "the wake never came: {}", s.queued(&thread));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    left_alone(&mut s, &thread, "as a line of the hub's own was queued").await;

    // Someone's message does.
    s.member.done("thread.send", json!({ "thread": thread, "text": "And now?" }));
    let mut conn = s.dialled().await;
    assert_ne!(conn.sandbox, first.sandbox, "in a sandbox of its own");
    let (turn, _) = conn.run(&thread).await;
    assert!(turn.message.text.contains("Go"), "its first message, run: {}", turn.message.text);
    assert_eq!(s.notices().matches("could not start:").count(), 1, "{}", s.notices());
}

/// The same message is tried again once, and told of no second time, for
/// each thing that may repair it: a member's message, the routing changing,
/// and its provider changing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_whose_sandbox_could_not_be_started_is_tried_once_for_each_change_that_may_repair_it() {
    let (mut s, _tick, thread, mut failed) = unstartable("sbx-unstartable-let-go", UNSTARTABLE, "unable to open database file").await;
    let provider = s.provider.id.clone();
    let changes = [
        ("a member's message", "thread.send", json!({ "thread": thread, "text": "Try again" })),
        ("the routing", "harness.set_auth", json!({ "harness": "codex", "mode": "account" })),
        ("its provider", "sandbox_provider.update", json!({ "provider": provider, "name": "Mock Cloud Two" })),
    ];
    for (what, name, args) in changes {
        let creates = s.creates();
        s.member.done(name, args);
        failed = failed_after(&mut s, &thread, &failed).await;
        assert!(s.creates() > creates, "its sandbox asked for again after {what}");
        left_alone(&mut s, &thread, what).await;
        let notices = s.notices();
        assert_eq!(notices.matches("could not start:").count(), 1, "one note still, after {what}: {notices}");
    }

    // The provider mended, and changed: it runs.
    s.down(false);
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "name": "Mock Cloud Three" }));
    let mut conn = s.dialled().await;
    let (turn, _) = conn.run(&thread).await;
    assert!(turn.message.text.contains("Go"), "its first message, run: {}", turn.message.text);
}

/// A turn of a thread cut under it once it wrote, its carry-on handed to its
/// sandbox, which went before it took it, its provider down too. The away
/// wait never comes within the test. The thread and the sandbox. Another
/// thread's message is refused, its machine never there: with one refused,
/// the routing changing has the hub look at every thread again
/// ([`looked_at_again`]).
async fn carry_on_handed_then_gone(name: &str) -> (Setup, tokio::task::JoinHandle<()>, ThreadId, String) {
    let mut s = setup(name, |config| {
        quick(config);
        config.node_away_ms = 600_000;
    })
    .await;
    let tick = ticking(&s.clock);
    let thread = s.thread("Cut, then gone");
    let (mut conn, seq) = s.turn_open(&thread, "Start").await;
    conn.send(&NodeFrame::Entry(text_piece(&thread, seq + 1, 1, false, "Working on it."))).await;
    let cut = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("Run interrupted by engine restart".into()), how: Some(TurnEnd::Cut), grant: None, prompt_persisted: false, turn_id: None };
    conn.send(&NodeFrame::Entry(mark_piece(&thread, seq + 2, cut))).await;
    let carry = conn.handed(&thread).await;
    assert_eq!(carry.message.text, s.config.carry_on, "told to carry on");
    let sandbox = conn.sandbox.clone();
    s.down(true);
    drop(conn);
    let links = s.hub.sandbox_links.clone();
    wait_for("the link seen gone", || links.live(&thread).is_none()).await;
    let desk: NodeId = IdGen::new().id(1);
    s.member.done("node.pair", json!({ "id": desk, "name": "Desk", "public_key": pill_hub::keys::digest("the-desk's-key") }));
    let other = s.thread("On the desk");
    s.member.done("thread.set_target", json!({ "thread": other, "target": format!("node:{desk}") }));
    s.member.done("thread.send", json!({ "thread": other, "text": "Hello" }));
    failed_after(&mut s, &other, &serde_json::Value::Null).await;
    (s, tick, thread, sandbox)
}

/// The routing changes, so the hub looks at every thread again and finds no
/// sandbox to hand the running turn to.
fn looked_at_again(s: &mut Setup) {
    s.member.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
}

/// Nobody was told of `thread` that a turn could not start or was cut.
fn untold(s: &mut Setup, thread: &ThreadId) {
    let notices = s.member.get("rows", json!({ "kind": "notice" }));
    let of: Vec<_> = notices.as_array().into_iter().flatten().filter(|n| n["row"]["thread"] == thread.as_str()).collect();
    assert!(of.is_empty(), "{of:?}");
}

/// The carry-on itself waits parked for its sandbox at the head of
/// `thread`'s queue.
fn carry_on_parked(s: &Setup, thread: &ThreadId) -> bool {
    s.hub.transcripts.view(thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && !p.unstarted && p.queued.is_some())
}

/// `waves/active` #65017 P2-1: a carry-on handed to a sandbox that went
/// before it took it, its next start finding no sandbox for now, waits
/// parked at the head of its queue, woken for on its backoff as one never
/// handed is: nobody is told it failed, and it runs, once, in the same
/// sandbox once that is back, with nothing queued and nobody acting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_handed_to_a_sandbox_that_went_parks_and_runs_once_it_is_back() {
    let (mut s, _tick, thread, sandbox) = carry_on_handed_then_gone("sbx-handed-carry-on").await;
    looked_at_again(&mut s);
    wait_for("the carry-on parked for its sandbox", || carry_on_parked(&s, &thread)).await;
    wait_for("its sandbox woken for again", || s.hub.transcripts.view(&thread).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.wakes > 0)).await;
    untold(&mut s, &thread);

    s.down(false);
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, s.config.carry_on, "its carry-on, run");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    conn.hands_no_turn_of(&thread, Duration::from_millis(1_500)).await;
    untold(&mut s, &thread);
}

/// `waves/active` #65014 P2-2: the same with a message queued behind the
/// carry-on: the carry-on is what parks, never that message in its place,
/// and goes first once the sandbox is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_handed_to_a_sandbox_that_went_parks_ahead_of_what_is_queued() {
    let (mut s, _tick, thread, sandbox) = carry_on_handed_then_gone("sbx-handed-carry-on-queued").await;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Then this" }));
    looked_at_again(&mut s);
    wait_for("the carry-on parked for its sandbox", || carry_on_parked(&s, &thread)).await;
    let row = s.member.thread(thread.as_str()).0;
    let queued: Vec<&str> = row["queued"].as_array().into_iter().flatten().filter_map(|m| m["text"].as_str()).collect();
    assert_eq!(queued, [s.config.carry_on.as_str(), "Then this"], "the carry-on heads the queue: {row}");

    s.down(false);
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox");
    let (turn, _) = conn.run(&thread).await;
    assert_eq!(turn.message.text, s.config.carry_on, "its carry-on first");
}

/// The same, stopped by a member while the sandbox is away: the carry-on
/// goes with the stop, never asked for again, and the member's next message
/// runs as their own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_handed_to_a_sandbox_that_went_goes_with_a_stop() {
    let (mut s, _tick, thread, _) = carry_on_handed_then_gone("sbx-handed-carry-on-stopped").await;
    s.member.done("thread.interrupt", json!({ "thread": thread }));
    looked_at_again(&mut s);
    let until = tokio::time::Instant::now() + WITHIN;
    while s.state(&thread) == "running" {
        assert!(tokio::time::Instant::now() < until, "the stopped turn never ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let row = s.member.thread(thread.as_str()).0;
    assert_eq!(row["last_turn"]["how"], "interrupted", "stopped, never failed: {row}");
    untold(&mut s, &thread);
    // Past a redial of the dropped link under way as it ended.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let reached = s.reaches();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(s.reaches(), reached, "its sandbox is asked for by nothing");
    assert_ne!(s.state(&thread), "running", "nothing runs after the stop");
    assert_eq!(s.queued(&thread), "[]", "nothing of the hub's is left queued");

    s.down(false);
    s.member.done("thread.send", json!({ "thread": thread, "text": "New" }));
    let mut conn = s.dialled().await;
    let (turn, _) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "New", "their own message, no carry-on ahead of it");
}

/// A first message whose sandbox stays unmade for now past its time to
/// live is let go with one note, and stays queued: never tried again by
/// itself after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_message_whose_sandbox_stays_unmade_is_refused_with_one_note_past_its_time() {
    let mut s = setup("sbx-fresh-transient-ttl", quick).await;
    let thread = s.thread("Never made");
    s.refuse(UNREACHED);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("stayed away too long") {
        assert!(tokio::time::Instant::now() < until, "never let go: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let creates = s.creates();
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(s.creates(), creates, "tried again by itself past its time");
    let notices = s.notices();
    assert_eq!(notices.matches("stayed away too long").count(), 1, "one note: {notices}");
    assert_eq!(notices.matches("could not start").count(), 1, "that note alone, no failed start said before it: {notices}");
    assert_ne!(s.state(&thread), "running");
    assert!(s.queued(&thread).contains("Go"), "still queued: {}", s.queued(&thread));
    // Let go at rest, at a wake past its time: the turn it ended for now
    // is given up for good (#44807 P1-1).
    let row = s.member.thread(thread.as_str()).0;
    assert_eq!(row["last_turn"]["how"], "failed", "given up: {row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("stayed away too long")), "{row}");
}

/// Lets `stranded`'s queued head, parked for a sandbox its provider cannot
/// make for now, go past its time to live: let go with one note, nothing
/// kept for it, and still queued (stranded, refused).
async fn strand_past_its_time(s: &mut Setup, stranded: &ThreadId) {
    wait_for("the head parked for its sandbox", || parked_unstarted(s, stranded)).await;
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("stayed away too long") {
        assert!(tokio::time::Instant::now() < until, "never let go: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    wait_for("nothing kept for it", || s.hub.transcripts.view(stranded).is_some_and(|v| v.pending_recovery.is_none())).await;
}

/// The provider back: on its own that tries nothing for `stranded` (no
/// sandbox made, its head still queued). Then another thread's sandbox is
/// made there, and that link connecting lets the stranded head's refusal
/// go: it is tried again at once, in a sandbox of its own, and runs with
/// one note said in all. The turn it ran.
async fn rescued_by_another_sandbox(s: &mut Setup, stranded: &ThreadId, head: &str) -> StartTurn {
    s.down(false);
    let creates = s.creates();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(s.creates(), creates, "the provider back alone tried it again");
    assert!(s.queued(stranded).contains(head), "still queued: {}", s.queued(stranded));

    let other = s.thread("Another");
    s.member.done("thread.send", json!({ "thread": other, "text": "Hello" }));
    let mut first = s.dialled().await;
    let (turn, last) = first.run(&other).await;
    assert_eq!(turn.message.text, "Hello");
    s.member.at_rest(other.as_str(), last - 1, WITHIN);
    let mut conn = tokio::time::timeout(Duration::from_secs(10), s.conns.recv()).await.expect("the stranded thread's sandbox made again at once").expect("the server runs");
    assert_ne!(conn.sandbox, first.sandbox, "in a sandbox of its own");
    let (turn, last) = conn.run(stranded).await;
    s.member.at_rest(stranded.as_str(), last - 1, WITHIN);
    assert_eq!(s.notices().matches("stayed away too long").count(), 1, "one note: {}", s.notices());
    turn
}

/// A message let go past its time to live for a sandbox that stayed away
/// (stranded, still queued, refused) is tried again as soon as another
/// thread's sandbox is made and its link connects, and runs: never left to
/// wait until someone acts on its thread, nor (with no runner of its own,
/// its sandbox never made) for the stale sweep to come round. Cloud
/// providers coming back send no `NodeUp` of their own; any node's link
/// connecting lets its refusal go (it is no lasting one once let go past
/// its time) and asks for its turn again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stranded_message_runs_as_soon_as_its_provider_makes_another_sandbox_ready() {
    let mut s = setup("sbx-stranded-rescued", quick).await;
    let stranded = s.thread("Stranded");
    s.refuse(UNREACHED);
    s.member.done("thread.send", json!({ "thread": stranded, "text": "Go" }));
    strand_past_its_time(&mut s, &stranded).await;
    let turn = rescued_by_another_sandbox(&mut s, &stranded, "Go").await;
    assert_eq!(turn.message.text, "Go", "its own message, run");
}

/// The same for a hub's notice stranded at the head (here a wake set on
/// the thread; a board watch's match or a job's end queue as the hub's
/// too, and a watch's later matches merge into it without lifting its
/// refusal): another sandbox's link connecting is what runs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stranded_hub_wake_runs_as_soon_as_its_provider_makes_another_sandbox_ready() {
    let mut s = setup("sbx-stranded-wake-rescued", quick).await;
    let stranded = s.thread("Stranded wake");
    s.refuse(UNREACHED);
    s.member.done("wake.set", json!({ "target": { "kind": "thread", "thread": stranded }, "due_at": s.clock.now() + 300 }));
    s.clock.advance(1_000);
    strand_past_its_time(&mut s, &stranded).await;
    let row = s.member.thread(stranded.as_str()).0;
    let head = &row["queued"][0];
    assert_eq!(head["by"]["kind"], "hub", "the hub's own: {row}");
    let id = head["id"].as_str().unwrap_or_default().to_owned();
    assert!(id.starts_with("wake:"), "the wake's notice at the head: {row}");
    let turn = rescued_by_another_sandbox(&mut s, &stranded, &id).await;
    assert!(turn.message.text.contains("Your wake"), "its wake, run: {}", turn.message.text);
}

/// A message parked for its sandbox whose next try is refused for good
/// (the provider's key revoked meanwhile) is let go at once, said once,
/// never tried again until its time to live.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_message_whose_sandbox_is_then_refused_for_good_is_let_go_and_said() {
    let mut s = setup("sbx-fresh-transient-then-permanent", quick).await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Then refused");
    s.refuse(UNREACHED);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    assert!(!s.notices().contains("could not start"), "{}", s.notices());
    s.refuse(KEY_REFUSED);
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("could not start") {
        assert!(tokio::time::Instant::now() < until, "never said: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    wait_for("the park let go", || !parked_unstarted(&s, &thread)).await;
    let creates = s.creates();
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    assert_eq!(s.creates(), creates, "tried again by itself");
    assert!(s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none()), "nothing kept for it");
    let notices = s.notices();
    assert_eq!(notices.matches("could not start").count(), 1, "one note: {notices}");
    assert!(notices.contains("401 unauthorized") && !notices.contains("stayed away"), "{notices}");
    assert!(s.queued(&thread).contains("Go"), "still queued: {}", s.queued(&thread));
}

/// A thread moved onto a machine while its sandbox was being made is no
/// cloud sandbox's to wait for, however passing the sandbox's failure: its
/// start's failure is said as any machine's, and no sandbox is made again
/// for it by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_moved_onto_a_machine_is_never_parked_for_a_sandbox() {
    let mut s = setup("sbx-fresh-moved-to-machine", |config| {
        quick(config);
        // Its wait for the sandbox outlasts the slow failure: the failure
        // itself, not the wait running out, ends the start.
        config.sandbox_wake_ms = 10_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let node: NodeId = IdGen::new().id(now_ms());
    s.member.done("node.pair", json!({ "id": node, "name": "a machine", "public_key": pill_hub::keys::digest("a-machines-key") }));
    let thread = s.thread("Moved");
    s.refuse(UNREACHED);
    std::fs::write(s.here.join("slow"), "2").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("its sandbox being made", || s.creates() >= 1).await;
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{node}") }));
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("could not start") {
        assert!(tokio::time::Instant::now() < until, "never said: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let creates = s.creates();
    tokio::time::sleep(Duration::from_millis(4_000)).await;
    assert!(!parked_unstarted(&s, &thread), "parked for a sandbox it no longer runs in");
    assert_eq!(s.creates(), creates, "a sandbox made again for a machine's thread");
    assert!(s.queued(&thread).contains("Go"), "still queued: {}", s.queued(&thread));
}

// ------------------------------------------- #44807: a sandbox's handshake
// that stalled, and a parked message's turn ended for now

/// A first message whose sandbox's server takes the link and never says
/// hello (a handshake that stalled) failed only for now: it waits parked
/// for its sandbox, its turn ended interrupted (never failed: a parent
/// waiting on it as its helper still waits), unsaid, and runs once the
/// server answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_message_whose_sandbox_said_no_hello_waits_interrupted_and_runs_once_it_can() {
    let mut s = setup("sbx-fresh-no-hello", |config| {
        quick(config);
        config.hello_ms = 500;
        // Its wait for the sandbox outlasts a stalled handshake: the
        // handshake's failure, not the wait running out, ends the start.
        config.sandbox_wake_ms = 10_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("No hello");
    s.mute(false);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    let until = tokio::time::Instant::now() + WITHIN;
    while s.how_ended(&thread) != "interrupted" {
        assert!(tokio::time::Instant::now() < until, "its turn ended as {:?}, not interrupted", s.how_ended(&thread));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(lines(&s.here.join("calls")).iter().any(|call| call.starts_with("exec ")), "its server was reached");
    let first = s.creates();
    wait_for("its sandbox made again", || s.creates() > first).await;
    assert!(parked_unstarted(&s, &thread), "parked still");
    assert_ne!(s.how_ended(&thread), "failed", "a turn parked to be tried again never fails");
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("stayed away"), "{notices}");
    assert!(s.queued(&thread).contains("Go"), "{}", s.queued(&thread));

    s.unmute();
    let mut conn = s.dialled().await;
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Go", "its own message, run");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    assert_eq!(s.how_ended(&thread), "completed");
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("stayed away"), "{notices}");
}

/// An idle thread's sandbox whose server takes its next link and stalls
/// its handshake (wedged as it woke) is started anew, once, and reached
/// again at once: its next message runs there, in the same sandbox,
/// never parked nor said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_server_that_stalls_its_handshake_is_started_anew_once() {
    let mut s = setup("sbx-handshake-rebootstrap", |config| {
        quick(config);
        config.node_away_ms = 600_000;
        config.hello_ms = 1_000;
        config.sandbox_wake_ms = 15_000;
    })
    .await;
    let thread = s.thread("Wedged as it woke");
    let (mut conn, seq) = s.turn_open(&thread, "Start").await;
    let last = conn.finish(&thread, seq).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let sandbox = conn.sandbox.clone();
    drop(conn);
    let links = s.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    assert_eq!(links.binding(&thread).map(|b| b.state), Some(BindingState::Running));
    let bootstraps = s.bootstraps();
    assert!(bootstraps >= 1, "started as it was made");

    s.mute(true);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.dialled().await;
    assert!(!s.here.join("mute").exists(), "the stalled link was the one dialled first");
    assert_eq!(conn.sandbox, sandbox, "the same sandbox");
    assert_eq!(s.bootstraps(), bootstraps + 1, "its server started anew, once");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Again");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.how_ended(&thread), "completed");
    assert!(!parked_unstarted(&s, &thread));
    assert_eq!(s.creates(), 1, "never made again");
    let notices = s.notices();
    assert!(!notices.contains("could not start") && !notices.contains("interrupted"), "{notices}");
}

/// A link dropped after its turn was handed, before the sandbox began it,
/// whose server then stalls the handshake of the link dialled again, is
/// never started anew for it (a bootstrap restarts the server, cutting
/// the turn handed there): it is dialled again until it answers, and the
/// same frame is handed again and run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stalled_handshake_under_a_handed_turn_never_starts_its_server_anew() {
    // Longer than a loaded machine takes to say hello: the stalled link
    // alone runs out of it.
    let mut s = setup("sbx-handshake-handed", |config| config.hello_ms = 3_000).await;
    let thread = s.thread("Handed, then wedged");
    let mut conn = s.linked(&thread).await;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let first = conn.handed(&thread).await;
    let sandbox = conn.sandbox.clone();
    assert!(!s.hub.transcripts.view(&thread).unwrap().turn_open);
    let bootstraps = s.bootstraps();
    s.mute(true);
    drop(conn);
    wait_for("the stalled link dialled", || !s.here.join("mute").exists()).await;
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox");
    assert_eq!(s.bootstraps(), bootstraps, "never started anew under a handed turn");
    let (again, last) = conn.run(&thread).await;
    assert_eq!((again.id.as_str(), again.message.id.as_str()), (first.id.as_str(), first.message.id.as_str()), "the same frame handed again");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.bootstraps(), bootstraps);
    assert_eq!(s.creates(), 1);
    assert!(!s.notices().contains("interrupted"), "{}", s.notices());
}

/// A message parked for its sandbox whose next try fails once it waited
/// past its time to live is let go with one note, its turn ended failed
/// (for good, not parked), and nothing more said of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_message_whose_try_fails_past_its_time_ends_failed_with_one_note() {
    let mut s = setup("sbx-unstarted-expired-on-try", |config| {
        quick(config);
        config.sandbox_wake_ms = 10_000;
    })
    .await;
    // The clock moving as time passes: each try's start, and so its end's
    // key, is its own.
    let _tick = ticking(&s.clock);
    let thread = s.thread("Never made");
    s.refuse(UNREACHED);
    // Each try slow: one seen under way is still under way as its time to
    // live runs out.
    std::fs::write(s.here.join("slow"), "2").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("the message parked for its sandbox", || parked_unstarted(&s, &thread)).await;
    let until = tokio::time::Instant::now() + WITHIN;
    while s.how_ended(&thread) != "interrupted" {
        assert!(tokio::time::Instant::now() < until, "its turn ended as {:?}, not interrupted", s.how_ended(&thread));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!s.notices().contains("could not start"), "{}", s.notices());
    // Its next try under way as its time to live runs out.
    let creates = s.creates();
    wait_for("its next try under way", || s.creates() > creates).await;
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    let until = tokio::time::Instant::now() + WITHIN;
    while !s.notices().contains("stayed away too long") {
        assert!(tokio::time::Instant::now() < until, "never let go: {}", s.notices());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    wait_for("nothing kept for it", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
    let until = tokio::time::Instant::now() + WITHIN;
    while s.how_ended(&thread) != "failed" {
        assert!(tokio::time::Instant::now() < until, "its turn ended as {:?}, not failed", s.how_ended(&thread));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = std::fs::remove_file(s.here.join("slow"));
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    let notices = s.notices();
    assert_eq!(notices.matches("stayed away too long").count(), 1, "one note: {notices}");
    assert_eq!(notices.matches("could not start").count(), 1, "that note alone: {notices}");
    assert!(!parked_unstarted(&s, &thread));
    assert_ne!(s.state(&thread), "running");
    assert!(s.queued(&thread).contains("Go"), "still queued: {}", s.queued(&thread));
}

/// A helper in a cloud sandbox whose server never says hello parks, its
/// turn ended for now: its parent still waits on it, told nothing. Let go
/// past its time to live at a wake, its turn is given up as failed, and its
/// parent is let go of it and told it failed (#44807 P1-1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_helper_keeps_its_parent_waiting_and_fails_to_it_past_its_time() {
    let mut s = setup("sbx-helper-parked-then-expired", |config| {
        quick(config);
        config.hello_ms = 500;
        config.sandbox_wake_ms = 10_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let parent = s.member.created("thread.create", json!({ "title": "The coordinator", "harness": "a-harness" }));
    let helper = s.member.created("thread.create", json!({ "title": "The lookup", "harness": "a-harness", "parent": { "thread": parent, "as": "helper" } }));
    s.member.done("thread.set_target", json!({ "thread": helper, "target": format!("sandbox:{}", s.provider.id) }));
    let hid = ThreadId::parse(&helper).unwrap();
    s.mute(false);
    s.member.done("thread.send", json!({ "thread": helper, "text": "Look it up" }));
    // Waited on once it runs (a helper that never ran is no one to wait on).
    s.member.done("thread.wait_helpers", json!({ "thread": parent, "mode": "each", "helpers": [helper] }));
    wait_for("the helper parked for its sandbox", || parked_unstarted(&s, &hid)).await;
    let until = tokio::time::Instant::now() + WITHIN;
    while s.how_ended(&hid) != "interrupted" {
        assert!(tokio::time::Instant::now() < until, "its turn ended as {:?}, not interrupted", s.how_ended(&hid));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Parked: its parent still waits on it, told nothing.
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let row = s.member.thread(&parent).0;
    assert_eq!(row["waits_on_helpers"], json!([helper.as_str()]), "still joined: {row}");
    assert!(!row["queued"].to_string().contains(&helper), "told nothing yet: {row}");

    // Past its time: given up at a wake, failed, and its parent told so.
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    let until = tokio::time::Instant::now() + WITHIN;
    while s.how_ended(&hid) != "failed" {
        assert!(tokio::time::Instant::now() < until, "its turn ended as {:?}, not failed", s.how_ended(&hid));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let row = loop {
        let row = s.member.thread(&parent).0;
        let told = row["queued"].as_array().cloned().unwrap_or_default().into_iter().any(|m| m["text"].as_str().is_some_and(|text| text.contains(helper.as_str()) && text.contains("failed")));
        if told {
            break row;
        }
        assert!(tokio::time::Instant::now() < until, "its parent was never told it failed: {row}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "let go of it: {row}");
    assert_eq!(s.notices().matches("stayed away too long").count(), 1, "{}", s.notices());
}

/// An idle thread whose harness holds work between turns (a command left
/// running), its sandbox's server stalled before its hello at its next
/// link: never started anew under that work. Its message parks and runs
/// once the server answers, its server never restarted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stalled_handshake_never_starts_a_server_anew_under_held_work() {
    let mut s = setup("sbx-handshake-held-work", |config| {
        quick(config);
        config.node_away_ms = 600_000;
        config.hello_ms = 1_000;
        config.sandbox_wake_ms = 15_000;
    })
    .await;
    let _tick = ticking(&s.clock);
    let thread = s.thread("Holds a dev server");
    let (mut conn, seq) = s.turn_open(&thread, "Start").await;
    let last = conn.finish(&thread, seq).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let sandbox = conn.sandbox.clone();
    drop(conn);
    let links = s.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    let holds = pill_proto::command::Command::HubThreadHoldsWork(pill_proto::command::ThreadHoldsWork { thread: thread.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None });
    s.hub.record.hub(format!("test-holds:{thread}"), holds).await.expect("held work told");
    assert_eq!(s.member.thread(thread.as_str()).0["holds_work"], true);
    let bootstraps = s.bootstraps();

    s.mute(true);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.dialled().await;
    assert!(!s.here.join("mute").exists(), "the stalled link was dialled first");
    assert_eq!(conn.sandbox, sandbox, "the same sandbox");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Again");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.bootstraps(), bootstraps, "its server never started anew under held work");
    assert_eq!(s.creates(), 1, "never made again");
}

/// What waits in a thread's queue as its turn is cut: a peer's words, sent
/// into the running turn's queue.
const UPDATE: &str = "The schema changed: use v2";

/// A turn cut in its sandbox is woken for only once the test says so
/// ([`Hub::wake_parked_now`]), never by a timer what happens meanwhile races
/// on a slow machine; the stale sweep looks every second.
fn cut_never_woken(config: &mut Config) {
    quick(config);
    config.crash_resume_ms = 600_000;
    config.retry_most_ms = 600_000;
    config.ghost_turn_ms = 4_000;
    // That one wake has the time a slow machine takes: no other follows.
    config.sandbox_wake_ms = 30_000;
}

impl Setup {
    /// `thread`'s turn open in its sandbox (`conn`) cut as the link goes, a
    /// peer's [`UPDATE`] queued while it ran; its provider reachable again
    /// once the turn is kept to take up.
    async fn cut_with_an_update_waiting(&mut self, thread: &ThreadId, conn: Conn, seat: &mut Client) {
        seat.done("thread.send", json!({ "thread": thread, "text": UPDATE }));
        assert!(self.queued(thread).contains(UPDATE), "queued behind the turn: {}", self.queued(thread));
        self.cut(thread, conn).await;
    }

    /// `thread`'s turn open in its sandbox (`conn`) cut as the link goes, its
    /// provider reachable again once the turn is kept to take up.
    async fn cut(&mut self, thread: &ThreadId, conn: Conn) {
        self.down(true);
        drop(conn);
        self.waits_for_pickup(thread).await;
        self.down(false);
    }

    /// `thread`'s cut turn is still to be taken up: no turn ran or runs since
    /// it, and `first` heads its queue still, no carry-on ahead of it.
    fn still_waits_behind_its_cut(&mut self, thread: &ThreadId, first: &str) {
        let pending = self.hub.transcripts.view(thread).and_then(|v| v.pending_recovery).expect("the cut turn, kept to take up");
        assert!(!pending.parked && !pending.held, "not taken up yet: {pending:?}");
        let (row, _) = self.member.thread(thread.as_str());
        assert!(row["state"] != "running" && row["state"] != "queued", "a turn ran ahead of the carry-on: {row}");
        assert_eq!(row["last_turn"]["turn"], json!(pending.turn), "no turn since the cut one: {row}");
        assert!(row["queued"][0]["text"].as_str().is_some_and(|text| text.contains(first)), "still first in its queue: {row}");
    }

    /// A line of the hub's own (a wake) queued in `thread`.
    async fn hub_line(&mut self, thread: &ThreadId) {
        self.member.done("wake.set", json!({ "target": { "kind": "thread", "thread": thread }, "due_at": self.clock.now() + 100 }));
        self.clock.advance(1_000);
        let until = tokio::time::Instant::now() + WITHIN;
        while !self.queued(thread).contains("wake:") {
            assert!(tokio::time::Instant::now() < until, "the hub's line was never queued: {}", self.queued(thread));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Everything that lets an ordinary refusal go, none of it `thread`'s
    /// own: another thread's sandbox connects and runs a turn, the routing
    /// changes, a line of the hub's own is queued behind, and the stale sweep
    /// looks a few times.
    async fn unrelated_changes(&mut self, thread: &ThreadId) {
        let mine = self.hub.sandbox_links.binding(thread).map(|b| b.sandbox_id);
        let other = self.thread("Another's");
        self.member.done("thread.send", json!({ "thread": other, "text": "Build it" }));
        let mut conn = self.dialled().await;
        assert_ne!(Some(conn.sandbox.clone()), mine, "the cut thread's sandbox was reached ahead of its wake");
        let (_, last) = conn.run(&other).await;
        self.member.at_rest(other.as_str(), last - 1, WITHIN);
        self.still_waits_behind_its_cut(thread, UPDATE);
        self.member.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
        self.hub_line(thread).await;
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        self.still_waits_behind_its_cut(thread, UPDATE);
    }

    /// The next link dialled is `thread`'s: its carry-on is handed first and
    /// runs, and only then what waited in its queue (`waited` at its head).
    async fn carry_on_then(&mut self, thread: &ThreadId, waited: &str) {
        let mut conn = self.dialled().await;
        let (turn, last) = conn.run(thread).await;
        assert_eq!(turn.message.text, self.config.carry_on, "its carry-on goes first");
        let next = conn.handed(thread).await;
        assert!(next.message.text.contains(waited), "then what waited: {}", next.message.text);
        conn.send(&NodeFrame::Applied(Applied { id: next.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
        conn.send(&NodeFrame::Entry(mark_piece(thread, last + 1, started()))).await;
        let last = conn.finish(thread, last + 1).await;
        wait_for("its turn to end", || self.hub.transcripts.view(thread).is_some_and(|v| !v.turn_open && v.last_seq >= last)).await;
        assert!(self.hub.transcripts.view(thread).is_some_and(|v| v.pending_recovery.is_none()), "nothing kept to take up");
        assert!(!self.notices().contains("interrupted"), "{}", self.notices());
    }

    /// Nothing is kept of `thread`'s cut turn, and what waited in its queue
    /// is refused as any message is: the routing changing lets it run. A mark
    /// left saying it is parked for its sandbox would hold it for good.
    async fn the_update_is_let_out_by_the_routing(&mut self, thread: &ThreadId) {
        wait_for("the cut turn let go", || self.hub.transcripts.view(thread).is_some_and(|v| v.pending_recovery.is_none())).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(self.queued(thread).contains(UPDATE), "still queued: {}", self.queued(thread));
        self.member.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
        let mut conn = self.dialled().await;
        let turn = conn.handed(thread).await;
        assert_eq!(turn.message.text, UPDATE, "never the carry-on let go");
    }
}

/// itm_01MAGYV6SD4JS6JMZHR72BA256: a message queued while a turn runs in a
/// cloud sandbox never runs ahead of that turn's carry-on once its link goes
/// for good: not as another sandbox connects, the routing changes, a line of
/// the hub's is queued behind it, nor as the stale sweep looks. Its wake
/// takes the cut turn up first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_queued_mid_turn_never_runs_ahead_of_the_turn_its_sandbox_cut() {
    let mut s = setup("sbx-cut-queued-wake", cut_never_woken).await;
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
    s.unrelated_changes(&thread).await;
    s.hub.wake_parked_now(&thread);
    s.carry_on_then(&thread, UPDATE).await;
}

/// The same by the wake's own timer, armed as the turn is cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_wake_armed_for_a_cut_turn_takes_it_up_ahead_of_what_waits() {
    let mut s = setup("sbx-cut-queued-armed", quick).await;
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
    s.carry_on_then(&thread, UPDATE).await;
}

/// The same by the one armed as the hub starts again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_wake_armed_at_a_hub_restart_takes_a_cut_turn_up_ahead_of_what_waits() {
    let mut s = setup("sbx-cut-queued-armed-restart", cut_never_woken).await;
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
    drop(seat);
    quick(&mut s.config);
    let mut s = s.restart().await;
    s.carry_on_then(&thread, UPDATE).await;
}

/// The same, its own sandbox's link back before any wake: the cut turn is
/// taken up as the link connects, ahead of what waited.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turn_is_taken_up_first_as_its_own_sandbox_reconnects() {
    let mut s = setup("sbx-cut-queued-reconnects", cut_never_woken).await;
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
    s.unrelated_changes(&thread).await;
    let (links, id, provider) = (s.hub.sandbox_links.clone(), thread.clone(), s.provider.clone());
    let reached = tokio::spawn(async move { links.ensure_ready(&id, std::slice::from_ref(&provider), EnsureOpts::default()).await });
    s.carry_on_then(&thread, UPDATE).await;
    reached.await.unwrap().expect("its sandbox linked again");
}

/// The same across a hub restart: what waited is refused again before the
/// hub looks at every thread, and held for the cut turn's wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_restart_never_runs_what_waits_ahead_of_a_turn_cut_in_a_sandbox() {
    let mut s = setup("sbx-cut-queued-restart", cut_never_woken).await;
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
    drop(seat);
    let mut s = s.restart().await;
    s.unrelated_changes(&thread).await;
    s.hub.wake_parked_now(&thread);
    s.carry_on_then(&thread, UPDATE).await;
}

/// The same with nothing queued as its turn was cut: a line of the hub's
/// that comes while it waits (a job's end, a wake) waits for the carry-on
/// too, whatever changes meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_line_queued_after_the_cut_never_runs_ahead_of_the_turn_its_sandbox_cut() {
    let mut s = setup("sbx-cut-empty-hub-line", cut_never_woken).await;
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.cut(&thread, conn).await;
    assert_eq!(s.queued(&thread), "[]", "nothing waited as it was cut");
    s.hub_line(&thread).await;
    s.member.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    s.still_waits_behind_its_cut(&thread, "Your wake");
    s.hub.wake_parked_now(&thread);
    s.carry_on_then(&thread, "Your wake").await;
}

/// The message refused behind the cut turn cancelled: what waited behind it
/// is held in its place, and still never runs ahead of the carry-on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_message_never_runs_ahead_of_a_cut_turn_as_the_head_is_cancelled() {
    let mut s = setup("sbx-cut-head-cancelled", cut_never_woken).await;
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Tidy up after" }));
    s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
    // The end of the cut turn dealt with: only the cancel asks for the next.
    s.hub.settle().await;
    s.still_waits_behind_its_cut(&thread, "Tidy up after");
    let head = s.member.thread(thread.as_str()).0["queued"][0]["id"].clone();
    s.member.done("thread.queued_cancel", json!({ "thread": thread, "message": head }));
    s.unrelated_changes(&thread).await;
    s.hub.wake_parked_now(&thread);
    s.carry_on_then(&thread, UPDATE).await;
}

/// A member's stop the runner hears of only after it cut the turn: the cut
/// turn is let go, and nothing is left saying its queue waits for a wake of
/// the sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turn_stopped_leaves_its_queue_to_be_let_out_as_any() {
    let mut s = setup("sbx-cut-queued-stopped", |config| {
        cut_never_woken(config);
        config.node_away_ms = 3_000;
    })
    .await;
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    seat.done("thread.send", json!({ "thread": thread, "text": UPDATE }));
    s.down(true);
    drop(conn);
    // The runner knows its link is gone; held then, its look at the turn
    // left away waits ahead of the stop.
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let release = s.hub.pause_runner().await;
    assert!(s.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.pending_recovery.is_none()), "not cut yet");
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    s.member.done("thread.interrupt", json!({ "thread": thread }));
    s.down(false);
    let _ = release.send(());
    s.hub.settle().await;
    assert_eq!(s.how_ended(&thread), "interrupted");
    s.the_update_is_let_out_by_the_routing(&thread).await;
}

/// Someone's new message while the cut turn waits is a reason to run, as
/// ever: the thread's queue runs at once, and the cut turn is let go as
/// moved on from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn someones_new_message_still_runs_the_queue_of_a_cut_thread() {
    let mut s = setup("sbx-cut-queued-member", cut_never_woken).await;
    let (_peer, mut seat) = s.peer();
    // Each link kept up: one dropped, its turn open, is dialled again, and
    // would be taken for the next thread's.
    let mut kept = Vec::new();
    for by_member in [true, false] {
        let thread = s.thread("Long work");
        let (conn, _) = s.turn_open(&thread, "Start").await;
        s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
        s.still_waits_behind_its_cut(&thread, UPDATE);
        let new = json!({ "thread": thread, "text": "Go on now" });
        if by_member {
            s.member.done("thread.send", new);
        } else {
            seat.done("thread.send", new);
        }
        let mut conn = s.dialled().await;
        let turn = conn.handed(&thread).await;
        assert!(turn.message.text.contains(UPDATE), "the queue runs (by a member: {by_member}): {}", turn.message.text);
        conn.begin(&thread, &turn).await;
        wait_for("the cut turn let go", || s.hub.transcripts.view(&thread).is_some_and(|v| v.pending_recovery.is_none())).await;
        kept.push(conn);
    }
}

/// A cut turn fenced at its wake (its worker's item closed) leaves nothing
/// that says its queue waits for a wake of the sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fenced_cut_turn_leaves_its_queue_to_be_let_out_as_any() {
    let mut s = setup("sbx-cut-queued-fenced", cut_never_woken).await;
    let (_peer, mut seat) = s.peer();
    let (worker, item, _lock, conn) = s.claimed_worker_holding_a_lock(&mut seat).await;
    s.cut_with_an_update_waiting(&worker, conn, &mut seat).await;
    s.close_item(&item);
    s.hub.wake_parked_now(&worker);
    s.the_update_is_let_out_by_the_routing(&worker).await;
}

/// The same for one that waited past its time to live.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_cut_turn_leaves_its_queue_to_be_let_out_as_any() {
    let mut s = setup("sbx-cut-queued-expired", cut_never_woken).await;
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
    s.clock.advance(s.config.pending_recovery_ttl_ms as i64 + 60_000);
    s.the_update_is_let_out_by_the_routing(&thread).await;
    assert_eq!(s.notices().matches("not picked up again").count(), 1, "one note: {}", s.notices());
}

/// The same for one whose crashes in a row are spent at its wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turn_whose_crashes_are_spent_leaves_its_queue_to_be_let_out_as_any() {
    let mut s = setup("sbx-cut-queued-spent", |config| {
        cut_never_woken(config);
        config.crash_resume_ms = 1_500;
        config.retry_most_ms = 20_000;
        config.max_crash_resumes = 1;
    })
    .await;
    // Each cut told apart, by when its link went.
    let _tick = ticking(&s.clock);
    let (_peer, mut seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    s.down(true);
    drop(conn);
    s.waits_for_pickup(&thread).await;
    s.down(false);
    // Picked up once, and cut again having got nowhere.
    let mut conn = s.dialled().await;
    let turn = conn.handed(&thread).await;
    assert_eq!(turn.message.text, s.config.carry_on);
    let seq = conn.begin(&thread, &turn).await;
    wait_for("the pickup to be open", || s.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq && v.pending_recovery.is_none())).await;
    s.cut_with_an_update_waiting(&thread, conn, &mut seat).await;
    s.the_update_is_let_out_by_the_routing(&thread).await;
}

// ------------------------------------------- #57861: a thread moved off what
// cut its turn

impl Setup {
    /// A machine called `name`, paired and connected.
    async fn machine(&mut self, name: &str) -> (NodeId, StandIn) {
        let node: NodeId = IdGen::new().id(now_ms());
        let key = format!("{name}'s key");
        self.member.done("node.pair", json!({ "id": node, "name": name, "public_key": pill_hub::keys::digest(&key) }));
        match StandIn::hello_full(&format!("ws://{}", self.hub.node_address()), node.as_str(), &key, Some(&[]), false, &["durable_steer", "system_message"]).await {
            Greeted::Welcomed(machine, _) => (node, machine),
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    /// A thread's turn cut as the laptop it runs on goes away for good, kept
    /// to take up.
    async fn cut_on_a_laptop(&mut self) -> ThreadId {
        let (id, mut laptop) = self.machine("the laptop").await;
        let thread = self.thread("Long work");
        self.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{id}") }));
        self.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
        let turn = handed_on(&mut laptop, &thread).await;
        laptop.applied(&turn.id).await;
        laptop.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;
        wait_for("the turn to be open", || self.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open)).await;
        laptop.close().await;
        self.waits_for_pickup(&thread).await;
        thread
    }

    /// `thread` moved to the cloud provider: its carry-on is the first turn
    /// its sandbox is handed, begun and ended there. The link.
    async fn carries_on_in_a_sandbox(&mut self, thread: &ThreadId) -> Conn {
        self.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", self.provider.id) }));
        let mut conn = self.dialled().await;
        let turn = conn.handed(thread).await;
        assert!(turn.message.text.contains(&self.config.carry_on), "its carry-on goes first: {}", turn.message.text);
        conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
        // Numbered on from what the laptop wrote.
        let seq = self.hub.transcripts.view(thread).unwrap().last_seq + 1;
        conn.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        let last = conn.finish(thread, seq).await;
        // Let go of as the runner reads that it began, a moment after.
        wait_for("the carry-on to end, nothing kept to take up", || self.hub.transcripts.view(thread).is_some_and(|v| !v.turn_open && v.last_seq >= last && v.pending_recovery.is_none())).await;
        conn
    }
}

/// The next turn `machine` is handed for `thread`.
async fn handed_on(machine: &mut StandIn, thread: &ThreadId) -> StartTurn {
    machine
        .until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        })
        .await
}

/// A thread cut on a laptop, a line of the hub's held behind it, moved to a
/// cloud sandbox: its sandbox is woken for at once, never after a backoff
/// (none is due within this test), and takes the cut turn up ahead of the
/// line.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_cut_on_a_machine_carries_on_first_in_the_sandbox_its_thread_moves_to() {
    let mut s = setup("sbx-cut-laptop-moved-in", cut_never_woken).await;
    let thread = s.cut_on_a_laptop().await;
    s.hub_line(&thread).await;
    s.hub.settle().await;
    s.still_waits_behind_its_cut(&thread, "Your wake");
    let mut conn = s.carries_on_in_a_sandbox(&thread).await;
    let next = conn.handed(&thread).await;
    assert!(next.message.text.contains("Your wake"), "then the line: {}", next.message.text);
}

/// The same with nothing queued as it moves: its sandbox is woken for all
/// the same, so nothing that comes later waits for a wake never armed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_cut_on_a_machine_carries_on_in_a_sandbox_with_nothing_queued() {
    let mut s = setup("sbx-cut-laptop-moved-in-empty", cut_never_woken).await;
    let thread = s.cut_on_a_laptop().await;
    s.carries_on_in_a_sandbox(&thread).await;
}

/// A thread in a sandbox that moves itself to a machine, saying what it goes
/// on with there, its link gone before its turn ended: what it goes on with
/// runs on that machine, never held for the sandbox it left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_moved_itself_to_a_machine_goes_on_there_as_its_sandbox_goes() {
    let mut s = setup("sbx-moved-then-cut", cut_never_woken).await;
    let (mac, mut machine) = s.machine("the Mac").await;
    let (_peer, _seat) = s.peer();
    let thread = s.thread("Long work");
    let (conn, _) = s.turn_open(&thread, "Start").await;
    let mut itself = Client::connect(&s.hub.config.socket, json!({ "kind": "seat", "thread": thread, "key": s.hub.keys.local_key() }));
    itself.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{mac}"), "continue_with": "Now finish it on the Mac." }));
    s.down(true);
    drop(conn);
    let turn = handed_on(&mut machine, &thread).await;
    assert!(turn.message.text.contains("Now finish it on the Mac."), "it goes on there: {}", turn.message.text);
}

/// A sandbox with no turn that a terminal is open in is reached again after
/// the hub was down, however long, on the server it has though that is now
/// of an older release: neither restarted nor put to sleep, its shell runs
/// on. The next turn runs there as it is. A sandbox with no terminal open is
/// not reached.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_terminals_sandbox_is_reached_again_as_it_is_after_a_hub_restart() {
    let mut s = setup("links-terminal-restart", |_| {}).await;
    let (open, idle) = (s.thread("With a terminal"), s.thread("Idle"));
    let idle_conn = s.linked(&idle).await;
    std::fs::write(s.here.join("shells"), "").unwrap();
    let mut conn = s.linked(&open).await;
    let (sandbox, link) = (conn.sandbox.clone(), s.link(&open));
    let links = s.hub.sandbox_links.clone();
    drop(idle_conn);
    wait_for("the idle one's link gone", || links.live(&idle).is_none()).await;
    assert_eq!(conn.answering(links.reap_now()).await, 0, "neither is idle for long enough");
    drop(links);
    let bootstraps = s.bootstraps();

    std::fs::write(s.here.join("version"), "0.0.1").unwrap();
    s.clock.advance(20 * 60_000);
    let mut s = s.restart_keeping(conn).await;
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "the one a terminal is open in");
    let links = s.hub.sandbox_links.clone();
    wait_for("the link back", || links.live(&open).is_some() && !links.is_recovering(&open)).await;
    s.clock.advance(120_000);
    conn.answering(links.reap_now()).await;
    let state = |thread: &ThreadId| links.binding(thread).unwrap().state;
    assert_eq!((state(&open), state(&idle)), (BindingState::Running, BindingState::Sleeping));

    s.member.done("thread.send", json!({ "thread": open, "text": "Next" }));
    let (_, last) = conn.run(&open).await;
    s.member.at_rest(open.as_str(), last - 1, WITHIN);
    assert_eq!((s.link(&open), s.bootstraps()), (link, bootstraps), "the same server, never restarted");
    assert!(s.conns.try_recv().is_err(), "nothing else dialled");
}

/// A stopped hub whose link drops never dials it again, a turn open over it
/// or a terminal in its sandbox: the sandbox's server would let that link
/// replace the one of the hub started since. Dropped only once the new hub's
/// link is up, so whichever hub is slower, a link more is the stopped one's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_hub_never_dials_its_dropped_links_again() {
    for turn in [true, false] {
        let mut s = setup(if turn { "links-stopped-turn" } else { "links-stopped-terminal" }, |_| {}).await;
        let old = if turn {
            let thread = s.thread("At work");
            s.turn_open(&thread, "Start").await.0
        } else {
            linked_with_a_terminal(&mut s, "With a terminal").await.1
        };
        let mut s = s.restart().await;
        let conn = s.dialled().await;
        assert_eq!(conn.sandbox, old.sandbox, "the new hub's");
        drop(old);
        let more = tokio::time::timeout(Duration::from_secs(4), s.conns.recv()).await;
        assert!(more.is_err(), "dialled again by the hub that stopped (a turn open: {turn})");
    }
}

/// A thread's sandbox linked, no turn open, a terminal's shell seen open in
/// it.
async fn linked_with_a_terminal(s: &mut Setup, title: &str) -> (ThreadId, Conn) {
    std::fs::write(s.here.join("shells"), "").unwrap();
    let thread = s.thread(title);
    let mut conn = s.linked(&thread).await;
    assert_eq!(conn.answering(s.hub.sandbox_links.reap_now()).await, 0);
    (thread, conn)
}

/// Drops `conn`'s link `times` times: each is dialled again.
async fn dropped_and_dialled(s: &mut Setup, thread: &ThreadId, mut conn: Conn, times: usize) -> Conn {
    let links = s.hub.sandbox_links.clone();
    for _ in 0..times {
        wait_for("the link up", || links.live(thread).is_some()).await;
        drop(conn);
        conn = s.dialled().await;
    }
    conn
}

/// A server that stalls its handshake is started anew for a turn, though a
/// terminal was open in it lately: the turn never waits for that shell.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_starts_a_stalled_server_anew_though_a_terminal_was_open_in_it() {
    let mut s = setup("links-terminal-stalled-turn", |config| {
        quick(config);
        config.node_away_ms = 600_000;
        config.hello_ms = 1_000;
        config.sandbox_wake_ms = 15_000;
    })
    .await;
    let (thread, conn) = linked_with_a_terminal(&mut s, "Wedged under a terminal").await;
    let (sandbox, bootstraps) = (conn.sandbox.clone(), s.bootstraps());
    s.wedge();
    drop(conn);
    let links = s.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;

    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.dialled().await;
    assert_eq!((conn.sandbox.as_str(), s.bootstraps()), (sandbox.as_str(), bootstraps + 1), "its server started anew, once");
    let (turn, last) = conn.run(&thread).await;
    assert_eq!(turn.message.text, "Again");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.creates(), 1, "never made again");
}

/// A server that stalls its handshake is never started anew for a
/// terminal's shell alone. It is tried by one run of tries, further apart
/// each time, which counts as the one drop it is: once it answers, each
/// later drop is dialled again too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stalled_server_is_only_tried_again_for_a_terminal_alone() {
    let mut s = setup("links-terminal-stalled", |config| config.hello_ms = 300).await;
    let (thread, conn) = linked_with_a_terminal(&mut s, "A terminal alone").await;
    let (bootstraps, reaches) = (s.bootstraps(), s.reaches());
    s.wedge();
    drop(conn);
    // After 1, 2 and 4 seconds; the next comes 8 after.
    wait_for("three tries", || s.reaches() >= reaches + 3).await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(s.reaches(), reaches + 3, "no other tries beside them");
    s.unmute();
    let conn = s.dialled().await;
    let _conn = dropped_and_dialled(&mut s, &thread, conn, DROP_REDIALS - 1).await;
    assert_eq!((s.bootstraps(), s.creates()), (bootstraps, 1), "never started anew");
}

/// After a hub restart, a sandbox with a terminal open and work held in the
/// background, whose server does not answer at first, is tried again and
/// never started anew: that would end both. None of those tries counts as a
/// drop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_never_starts_a_slow_server_anew_under_a_terminal_and_held_work() {
    let mut s = setup("links-terminal-held-work", |config| config.sandbox_wake_ms = 4_000).await;
    let (thread, conn) = linked_with_a_terminal(&mut s, "A terminal and a dev server").await;
    let holds = pill_proto::command::Command::HubThreadHoldsWork(pill_proto::command::ThreadHoldsWork { thread: thread.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None });
    s.hub.record.hub(format!("test-holds:{thread}"), holds).await.expect("held work told");
    let (sandbox, bootstraps, reaches) = (conn.sandbox.clone(), s.bootstraps(), s.reaches());

    // Its server refuses every link for now.
    let at = s.here.join("boxes").join(&sandbox);
    std::fs::rename(at.join("secret"), at.join("kept")).unwrap();
    let mut s = s.restart_keeping(conn).await;
    assert_eq!(s.member.thread(thread.as_str()).0["holds_work"], true);
    wait_for("the first reach and two tries more", || s.reaches() >= reaches + 3).await;
    assert_eq!(s.bootstraps(), bootstraps, "never started anew");
    std::fs::rename(at.join("kept"), at.join("secret")).unwrap();
    let conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox);
    let _conn = dropped_and_dialled(&mut s, &thread, conn, DROP_REDIALS).await;
    assert_eq!((s.bootstraps(), s.creates()), (bootstraps, 1), "the same server all along");
}

/// The databases in the hub's folder `data`, their logs with them.
fn databases(data: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(data).unwrap().map(|file| file.unwrap().path());
    files.filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.ends_with(".db") || name.ends_with(".db-wal") || name.ends_with(".db-shm"))).collect()
}

/// Copies the databases of the folder `from` into `to`, in place of its own.
fn put_databases(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for old in databases(to) {
        std::fs::remove_file(old).unwrap();
    }
    for file in databases(from) {
        std::fs::copy(&file, to.join(file.file_name().unwrap())).unwrap();
    }
}

impl Setup {
    /// Where the copy a watchdog makes before an update is kept.
    fn copy_dir(&self) -> PathBuf {
        self._scratch.dir.join("copy")
    }

    /// The hub updated: its databases copied while it is stopped.
    ///
    /// `conn` is kept open, as [`Setup::restart_keeping`] keeps it.
    async fn updated(mut self, conn: Conn) -> Setup {
        self.kept.push(conn);
        let copy = self.copy_dir();
        self.restart_over(|data| put_databases(data, &copy)).await
    }

    /// The update failed: the databases put back to that copy, and said so
    /// beside them, as `pill-watchdog` does. `conn` is kept open, as
    /// [`Setup::restart_keeping`] keeps it.
    async fn rolled_back(self, conn: Conn) -> Setup {
        self.rolled_back_ago(conn, 0).await
    }

    /// [`Setup::rolled_back`], said to be `ago` ms back.
    async fn rolled_back_ago(mut self, conn: Conn, ago: i64) -> Setup {
        self.kept.push(conn);
        let copy = self.copy_dir();
        let at = now_ms() - ago;
        self.restart_over(|data| {
            put_databases(&copy, data);
            let said = pill_watchdog::restored_path(data);
            std::fs::create_dir_all(said.parent().unwrap()).unwrap();
            std::fs::write(said, json!({ "rollback_id": "r1", "from": "0.1.0", "to": "0.2.0", "at": at, "copy_at": at - 60_000 }).to_string()).unwrap();
        })
        .await
    }

    /// The hub holds `thread` up to piece `last`, with no gap.
    async fn holds(&self, thread: &ThreadId, last: u64) {
        wait_for("the hub to hold every piece", || self.hub.transcripts.view(thread).is_some_and(|v| v.last_seq == last)).await;
        assert_eq!(self.hub.transcripts.view(thread).unwrap().gap_at, 0, "no gap");
    }
}

/// What a sandbox's `pill-node` keeps of a thread: every piece it wrote,
/// and how far the hub acknowledged them. It goes by a welcome as the
/// node's `Store::welcome` does: only a thread the welcome names is put
/// back, and it numbers on from its own last piece whatever the hub holds.
struct Spool {
    thread: ThreadId,
    pieces: Vec<EntryFrame>,
    acked: u64,
}

impl Spool {
    fn of(thread: &ThreadId) -> Spool {
        Spool { thread: thread.clone(), pieces: Vec::new(), acked: 0 }
    }

    /// Welcomed on `conn`: sends what waits, how many pieces.
    async fn welcomed(&mut self, conn: &mut Conn) -> usize {
        if let Some(have) = conn.have.iter().find(|have| have.thread == self.thread) {
            self.acked = self.acked.min(have.seq);
        }
        let waits: Vec<EntryFrame> = self.pieces.iter().filter(|piece| piece.seq > self.acked).cloned().collect();
        for piece in &waits {
            conn.send(&NodeFrame::Entry(piece.clone())).await;
        }
        waits.len()
    }

    /// A whole turn written and sent, and held by the hub, its marks naming
    /// none of the record's, as an older node's. Its last piece.
    async fn turn(&mut self, s: &Setup, conn: &mut Conn) -> u64 {
        self.turn_of(s, conn, None, None).await
    }

    /// [`Spool::turn`], its marks naming `turn_id`, failed as `failed` says.
    async fn turn_of(&mut self, s: &Setup, conn: &mut Conn, turn_id: Option<TurnId>, failed: Option<&str>) -> u64 {
        let seq = self.pieces.len() as u64 + 1;
        let begun = TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: turn_id.clone() };
        let outcome = if failed.is_some() { TurnOutcome::Failed } else { TurnOutcome::Completed };
        let over = TurnMark::Ended { outcome, error: failed.map(str::to_owned), how: None, grant: None, prompt_persisted: false, turn_id };
        let turn = [mark_piece(&self.thread, seq, begun), text_piece(&self.thread, seq + 1, seq, false, "Done."), mark_piece(&self.thread, seq + 2, over)];
        for piece in turn {
            conn.send(&NodeFrame::Entry(piece.clone())).await;
            self.pieces.push(piece);
        }
        s.holds(&self.thread, seq + 2).await;
        self.acked = seq + 2;
        seq + 2
    }
}

async fn applied(conn: &mut Conn, turn: &StartTurn) {
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
}

/// The next turn handed but `done`, which the sandbox ran before: handed
/// again, it is answered as done and not run.
async fn handed_but(conn: &mut Conn, thread: &ThreadId, done: &StartTurn) -> StartTurn {
    loop {
        let turn = conn.handed(thread).await;
        if turn.id != done.id {
            return turn;
        }
        applied(conn, &turn).await;
    }
}

/// A sandbox ran a turn the hub then lost: its watchdog put the databases
/// back to a copy made as that turn was handed and not begun. Its link's
/// welcome names the thread at 0, so it sends the turn again from the
/// first piece: the turn, handed again and answered as done, ends as it
/// did, never as one that never started, and the next one is numbered on
/// from it with no gap. `answers_first`: the turn handed again is answered
/// before what it wrote is sent, or after. `ago`: how long before the hub's
/// start the rollback was, in ms.
async fn a_turn_lost_to_a_rollback_comes_back(name: &str, answers_first: bool, ago: i64) {
    let mut s = setup(name, |_| {}).await;
    let thread = s.thread("Rolled back");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.dialled().await;
    let first = conn.handed(&thread).await;
    let (sandbox, link) = (conn.sandbox.clone(), s.link(&thread));
    let mut s = s.updated(conn).await;

    // On the update: the turn runs, and all of it is acknowledged.
    let mut conn = s.dialled().await;
    let mut spool = Spool::of(&thread);
    assert_eq!(spool.welcomed(&mut conn).await, 0);
    let turn = conn.handed(&thread).await;
    assert_eq!(turn.id, first.id, "the same turn handed again");
    applied(&mut conn, &turn).await;
    let last = spool.turn(&s, &mut conn).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);

    let mut s = s.rolled_back_ago(conn, ago).await;
    assert!(s.hub.transcripts.last_restore().is_some(), "the rollback read");
    assert_eq!(s.hub.transcripts.recent_restore().is_some(), ago < HUB_RESTORE_RECENT_MS, "recent only within its window");
    assert_eq!(s.hub.transcripts.view(&thread).map(|v| v.last_seq), Some(0), "lost with the rollback");
    let mut conn = s.dialled().await;
    assert_eq!((conn.sandbox.clone(), s.link(&thread)), (sandbox, link), "the same sandbox, over the same link");
    assert_eq!(conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq), Some(0), "named at 0: {:?}", conn.have);
    if answers_first {
        let again = conn.handed(&thread).await;
        assert_eq!(again.id, first.id, "the same frame, which the sandbox has done");
        applied(&mut conn, &again).await;
    }
    assert_eq!(spool.welcomed(&mut conn).await, 3, "sent again from the first piece");
    s.holds(&thread, last).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.how_ended(&thread), "completed");

    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let next = handed_but(&mut conn, &thread, &first).await;
    assert_eq!(next.message.text, "Again");
    applied(&mut conn, &next).await;
    let last = spool.turn(&s, &mut conn).await;
    assert_eq!(last, 6, "numbered on from what it had written");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.how_ended(&thread), "completed");
    assert!(!s.notices().contains("never ran"), "{}", s.notices());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_lost_to_a_rollback_comes_back_once_answered_as_done() {
    a_turn_lost_to_a_rollback_comes_back("sbx-rollback-answered", true, 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_lost_to_a_rollback_comes_back_before_it_is_answered() {
    a_turn_lost_to_a_rollback_comes_back("sbx-rollback-replayed", false, 0).await;
}

/// The sandbox is reached again only once the rollback is no longer recent
/// (it slept through it): its own thread is still named at 0, as its
/// sandbox was not made fresh for one that had said something.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_lost_to_a_rollback_no_longer_recent_comes_back() {
    a_turn_lost_to_a_rollback_comes_back("sbx-rollback-old", true, HUB_RESTORE_RECENT_MS + 60 * 60 * 1_000).await;
}

/// The copy put back is from before the lost turn's message: the record
/// knows nothing of it. The next message is handed as the sandbox is
/// reached for it, ahead of what it sends again: every piece is taken in
/// order all the same, the message is handed once, and the thread rests.
async fn a_message_handed_ahead_of_a_turn_the_rollback_lost_whole(name: &str, names: bool, failed: Option<&str>) {
    let mut s = setup(name, |_| {}).await;
    let thread = s.thread("Rolled back whole");
    let (links, id, provider) = (s.hub.sandbox_links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { links.ensure_ready(&id, std::slice::from_ref(&provider), EnsureOpts::default()).await });
    let conn = s.dialled().await;
    made.await.unwrap().expect("its sandbox linked");
    let mut s = s.updated(conn).await;

    s.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = s.dialled().await;
    let mut spool = Spool::of(&thread);
    spool.welcomed(&mut conn).await;
    let lost = conn.handed(&thread).await;
    applied(&mut conn, &lost).await;
    let of = |turn: &StartTurn| turn.turn_id().filter(|_| names);
    let last = spool.turn_of(&s, &mut conn, of(&lost), None).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    // Ended otherwise, as the sandbox tells it again: failed at a limit, it
    // would have been held there and run again.
    if let (Some(why), Some(TurnMark::Ended { outcome, error, .. })) = (failed, &mut spool.pieces[2].turn) {
        (*outcome, *error) = (TurnOutcome::Failed, Some(why.to_owned()));
    }

    let mut s = s.rolled_back(conn).await;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let mut conn = s.dialled().await;
    let second = conn.handed(&thread).await;
    assert_eq!(second.message.text, "Second");
    applied(&mut conn, &second).await;
    assert_eq!(spool.welcomed(&mut conn).await, 3, "sent again from the first piece: {:?}", conn.have);
    s.holds(&thread, last).await;
    if names {
        // Told apart by the turn its marks name, it ends nothing: the turn
        // handed is the one that runs until its own end, never at rest
        // between.
        s.hub.settle().await;
        let row = s.member.thread(thread.as_str()).0;
        assert_eq!((row["state"].as_str(), row["turn"].as_str(), row.get("last_turn").is_none_or(|last| last.is_null())), (Some("running"), second.turn_id().as_ref().map(TurnId::as_str), true), "{row}");
    }
    let last = spool.turn_of(&s, &mut conn, of(&second), None).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.how_ended(&thread), "completed");
    if names {
        assert_eq!(s.member.thread(thread.as_str()).0["last_turn"]["turn"].as_str(), second.turn_id().as_ref().map(TurnId::as_str));
    }
    conn.hands_no_turn_of(&thread, Duration::from_millis(1_500)).await;
    assert!(!s.notices().contains("never ran"), "{}", s.notices());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_handed_ahead_of_a_turn_the_rollback_lost_whole_runs_once() {
    a_message_handed_ahead_of_a_turn_the_rollback_lost_whole("sbx-rollback-unknown", true, None).await;
}

/// The lost turn had failed at a limit: the one that runs is not held for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_handed_ahead_of_a_limited_turn_the_rollback_lost_whole_runs_once() {
    a_message_handed_ahead_of_a_turn_the_rollback_lost_whole("sbx-rollback-limited", true, Some("429 rate limit")).await;
}

/// An older node's marks name no turn: the thread rests all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_handed_ahead_of_an_older_nodes_lost_turn_runs_once() {
    a_message_handed_ahead_of_a_turn_the_rollback_lost_whole("sbx-rollback-older-node", false, None).await;
}

/// A helper over the link the copy knows, whose every piece came after it,
/// is named at 0 beside its parent, and what it sends again is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_helpers_pieces_lost_to_a_rollback_are_sent_again() {
    let mut s = setup("sbx-rollback-helper", |_| {}).await;
    let thread = s.thread("With a helper");
    let (mut conn, seq) = s.turn_open(&thread, "Start").await;
    let helper = grant_helper(&mut conn, &thread).await;
    let mut s = s.updated(conn).await;

    let mut conn = s.dialled().await;
    let mut spool = Spool::of(&helper);
    spool.welcomed(&mut conn).await;
    let last = spool.turn(&s, &mut conn).await;

    let mut s = s.rolled_back(conn).await;
    let mut conn = s.dialled().await;
    let named = |thread: &ThreadId| conn.have.iter().find(|a| &a.thread == thread).map(|a| a.seq);
    assert_eq!((named(&thread), named(&helper)), (Some(seq), Some(0)), "{:?}", conn.have);
    assert_eq!(spool.welcomed(&mut conn).await, 3);
    s.holds(&helper, last).await;
}

/// Leave for a helper of `thread`'s, asked for over `conn`, and its turn begun
/// there.
async fn helper_over(s: &Setup, conn: &mut Conn, thread: &ThreadId) -> ThreadId {
    let helper: ThreadId = IdGen::new().id(now_ms());
    run_over(s, conn, thread, &helper, 1).await;
    helper
}

/// Leave for a run of `helper`, `thread`'s helper, asked for over `conn`, and
/// its turn begun there at piece `seq`.
async fn run_over(s: &Setup, conn: &mut Conn, thread: &ThreadId, helper: &ThreadId, seq: u64) {
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: thread.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(asked)).await;
    let granted = conn
        .until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if &g.helper == helper || &g.thread == helper => Some(Ok(())),
            HubFrame::HelperRefused(r) if &r.helper == helper => Some(Err(r.reason.clone())),
            _ => None,
        })
        .await;
    assert_eq!(granted, Ok(()));
    conn.send(&NodeFrame::Entry(mark_piece(helper, seq, started()))).await;
    wait_for("the helper's turn to be open", || s.hub.transcripts.view(helper).is_some_and(|v| v.turn_open && v.started_seq == seq)).await;
}

/// `thread`, at rest, sent on to the machine `id`, its turn begun there. Its
/// first piece's number.
async fn begun_on(s: &mut Setup, machine: &mut StandIn, id: &NodeId, thread: &ThreadId) -> u64 {
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{id}") }));
    s.member.done("thread.send", json!({ "thread": thread, "text": "On the machine" }));
    let turn = handed_on(machine, thread).await;
    machine.applied(&turn.id).await;
    let seq = s.hub.transcripts.view(thread).unwrap().last_seq + 1;
    machine.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    wait_for("the turn to be open there", || s.hub.transcripts.view(thread).is_some_and(|v| v.turn_open && v.started_seq == seq)).await;
    seq
}

/// [`begun_on`], and ended there.
async fn ran_on(s: &mut Setup, machine: &mut StandIn, id: &NodeId, thread: &ThreadId) {
    let seq = begun_on(s, machine, id, thread).await;
    machine.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, ended(TurnOutcome::Completed)))).await;
    s.member.at_rest(thread.as_str(), seq, WITHIN);
}

/// What `conn`, `thread`'s sandbox reached again, says of `thread` is not
/// taken, and `thread` stays the machine `id`'s alone, its turn begun there at
/// piece `seq` open and never cut.
async fn stays_the_machines(s: &Setup, conn: &mut Conn, thread: &ThreadId, id: &NodeId, seq: u64) {
    let foreign = s.hub.nodes.foreign_link_frames();
    conn.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, "From its old sandbox."))).await;
    wait_for("its old sandbox's word turned away", || s.hub.nodes.foreign_link_frames() > foreign).await;
    s.hub.settle().await;
    let view = s.hub.transcripts.view(thread).unwrap();
    assert_eq!((view.node, view.link), (Some(id.clone()), None), "the machine's alone");
    assert_eq!((view.turn_open, view.started_seq, view.last_seq, view.cut_seq), (true, seq, seq, 0), "its turn goes on there");
}

/// `thread`, at rest in its sandbox, moves to a machine and has a turn open
/// there. Its sandbox, reached again for something else as its link drops,
/// then as the hub restarts, never takes it back.
async fn moves_off_for_good(mut s: Setup, conn: Conn, thread: &ThreadId) -> (Setup, Conn) {
    let (mac, mut machine) = s.machine("the Mac").await;
    let seq = begun_on(&mut s, &mut machine, &mac, thread).await;
    drop(conn);
    let mut conn = s.dialled().await;
    stays_the_machines(&s, &mut conn, thread, &mac, seq).await;

    drop(machine);
    let mut s = s.restart_keeping(conn).await;
    let _machine = StandIn::welcomed_live(&format!("ws://{}", s.hub.node_address()), mac.as_str(), "the Mac's key", std::slice::from_ref(thread)).await;
    let mut conn = s.dialled().await;
    stays_the_machines(&s, &mut conn, thread, &mac, seq).await;
    (s, conn)
}

/// A sandbox reached again for a helper's turn never takes back the helper's
/// parent, moved to a machine since: that turn there is not cut, and nothing
/// the sandbox says of it is taken. The helper's turn goes on in it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_reached_for_a_helper_never_takes_its_parent_back_from_a_machine() {
    let mut s = setup("sbx-moved-helper", |_| {}).await;
    let thread = s.thread("With a helper");
    let (mut conn, seq) = s.turn_open(&thread, "Start").await;
    let link = s.link(&thread);
    let helper = helper_over(&s, &mut conn, &thread).await;
    let last = conn.finish(&thread, seq).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    std::fs::write(s.here.join("live"), helper.as_str()).unwrap();

    let (s, mut conn) = moves_off_for_good(s, conn, &thread).await;
    conn.send(&NodeFrame::Entry(text_piece(&helper, 2, 1, false, "Found it."))).await;
    wait_for("the helper's piece", || s.hub.transcripts.view(&helper).is_some_and(|v| v.last_seq == 2)).await;
    let view = s.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.link, view.turn_open, view.cut_seq), (Some(link), true, 0));
}

/// Nor does one reached again for a terminal's shell alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_reached_for_a_terminal_never_takes_its_thread_back_from_a_machine() {
    let mut s = setup("sbx-moved-terminal", |_| {}).await;
    let (thread, conn) = linked_with_a_terminal(&mut s, "With a terminal").await;
    std::fs::write(s.here.join("live"), "").unwrap();
    moves_off_for_good(s, conn, &thread).await;
}

/// A thread that moved to a machine and left it since, as one its server let
/// go of, its next turn waiting for another machine: its old sandbox is not
/// reached for that turn, neither as its link drops nor as the hub restarts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_is_never_reached_for_a_thread_that_moved_on_and_left_its_machine() {
    let mut s = setup("sbx-moved-and-left", |_| {}).await;
    let (mac, mut machine) = s.machine("the Mac").await;
    let thread = s.thread("Moves on");
    let conn = s.linked(&thread).await;
    ran_on(&mut s, &mut machine, &mac, &thread).await;
    s.hub.transcripts.set_durable(&thread, pill_hub::transcripts::Meta::NoNode).await;
    let attic: NodeId = IdGen::new().id(now_ms());
    s.member.done("node.pair", json!({ "id": attic, "name": "the attic", "public_key": pill_hub::keys::digest("the attic's key") }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{attic}") }));
    s.member.done("thread.send", json!({ "thread": thread, "text": "Later" }));
    s.hub.settle().await;

    let nobodys = |s: &mut Setup| {
        assert_eq!(s.member.thread(thread.as_str()).0["state"], "running", "the premise: its turn waits");
        assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Running, "the premise: its sandbox is up");
        assert_eq!(s.hub.transcripts.view(&thread).unwrap().runner(), None);
    };
    nobodys(&mut s);
    assert!(s.hub.sandbox_links.live(&thread).is_some(), "the premise: its link is up");
    drop(conn);
    assert!(tokio::time::timeout(Duration::from_secs(3), s.conns.recv()).await.is_err(), "its dropped link is not dialled again");
    nobodys(&mut s);
    let mut s = s.restart().await;
    assert!(tokio::time::timeout(Duration::from_secs(3), s.conns.recv()).await.is_err(), "nor is its sandbox reached as the hub starts");
    nobodys(&mut s);
}

/// A thread that ran in its sandbox, then on a machine, handed its first turn
/// back in the sandbox: its link there, the turn, not taken yet, so the thread
/// last ran on the machine still, as far as the hub knows.
async fn handed_back(name: &str) -> (Setup, Conn, ThreadId, StartTurn) {
    let mut s = setup(name, |_| {}).await;
    let (conn, thread, turn) = handed_back_in(&mut s).await;
    (s, conn, thread, turn)
}

/// [`handed_back`], beside what `s` runs already.
async fn handed_back_in(s: &mut Setup) -> (Conn, ThreadId, StartTurn) {
    let (mac, mut machine) = s.machine("the Mac").await;
    let thread = s.thread("There and back");
    let conn = s.linked(&thread).await;
    let link = s.link(&thread);
    ran_on(s, &mut machine, &mac, &thread).await;
    drop(conn);
    wait_for("the link gone", || s.hub.sandbox_links.live(&thread).is_none()).await;

    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    s.member.done("thread.send", json!({ "thread": thread, "text": "Back" }));
    let mut conn = s.dialled().await;
    let turn = conn.handed(&thread).await;
    let view = s.hub.transcripts.view(&thread).unwrap();
    assert_eq!((view.node, view.link), (None, Some(link)), "its sandbox's alone");
    assert_eq!(view.last_host, Some(pill_hub::transcripts::Host::Node(mac)), "the premise: not taken there yet");
    (conn, thread, turn)
}

/// `thread`'s turn "Back" ended completed in its sandbox, the last of it piece
/// `last`, and nothing its sandbox said was turned away.
async fn ended_back(s: &mut Setup, thread: &ThreadId, last: u64) {
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.how_ended(thread), "completed");
    let (link, view) = (s.link(thread), s.hub.transcripts.view(thread).unwrap());
    assert_eq!((view.node, view.link, view.last_seq, view.cut_seq), (None, Some(link), last, 0));
    assert_eq!(s.hub.nodes.foreign_link_frames(), 0, "all it said was taken");
}

/// A thread moved to a machine and back to its sandbox runs there again: the
/// sandbox is reached for its turn, which is handed there, and handed again
/// after a hub restart that finds it not begun.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_back_in_its_sandbox_runs_there_even_across_a_restart() {
    let (s, conn, thread, first) = handed_back("sbx-moved-back").await;
    let mut s = s.restart_keeping(conn).await;
    let mut conn = s.dialled().await;
    let (again, last) = conn.run(&thread).await;
    assert_eq!((again.id, again.message.text), (first.id, "Back".to_owned()), "the same turn");
    ended_back(&mut s, &thread, last).await;
}

/// So does one whose turn began there, its start taken and the answer that it
/// took the turn not yet, as the hub restarts: the sandbox is reached for it,
/// and what the turn says next is taken, to its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_begun_back_in_its_sandbox_goes_on_after_a_restart_though_never_answered_as_taken() {
    let (s, mut conn, thread, _) = handed_back("sbx-back-begun").await;
    let seq = s.hub.transcripts.view(&thread).unwrap().last_seq + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, seq, started()))).await;
    wait_for("the turn to be open", || s.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.started_seq == seq)).await;
    assert!(matches!(s.hub.transcripts.view(&thread).unwrap().last_host, Some(pill_hub::transcripts::Host::Node(_))), "the premise: not answered as taken");

    let mut s = s.restart_keeping(conn).await;
    let mut conn = s.dialled().await;
    assert!(s.hub.transcripts.view(&thread).unwrap().turn_open, "open still");
    let last = conn.finish(&thread, seq).await;
    ended_back(&mut s, &thread, last).await;
}

/// Its server older than the hub's by then is welcomed as it is, and kept so
/// for that turn: never restarted under it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_handed_back_in_its_sandbox_keeps_its_older_server_after_a_restart() {
    let (s, conn, thread, first) = handed_back("sbx-back-older").await;
    let bootstraps = s.bootstraps();
    std::fs::write(s.here.join("version"), "0.0.1").unwrap();
    let mut s = s.restart_keeping(conn).await;
    let mut conn = s.dialled().await;
    let links = s.hub.sandbox_links.clone();
    let link = s.link(&thread);
    wait_for("the recovering mark to be let go", || links.live(&thread).is_some() && !links.is_recovering(&thread)).await;
    let reached = conn.answering(links.ensure_ready(&thread, std::slice::from_ref(&s.provider), EnsureOpts::default())).await;
    assert_eq!(reached, Ok(link), "kept as it is for the turn handed on it");
    drop(links);
    assert_eq!(s.bootstraps(), bootstraps, "its server never started anew");

    let seq = s.hub.transcripts.view(&thread).unwrap().last_seq + 1;
    conn.send(&NodeFrame::Applied(Applied { id: first.id, ok: true, error: None, stopped: false, rotated: false })).await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, seq, started()))).await;
    let last = conn.finish(&thread, seq).await;
    ended_back(&mut s, &thread, last).await;
    assert_eq!(s.bootstraps(), bootstraps, "nor under the turn");
    assert!(s.conns.try_recv().is_err(), "nothing else dialled");
}

/// One begun and ended there while the hub was down ends as it did: all of it,
/// sent as the link is welcomed, is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_run_back_in_its_sandbox_while_the_hub_was_down_ends_as_it_did() {
    let (s, conn, thread, _) = handed_back("sbx-back-ended").await;
    let seq = s.hub.transcripts.view(&thread).unwrap().last_seq + 1;
    let mut s = s.restart_keeping(conn).await;
    let mut conn = s.dialled().await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, seq, started()))).await;
    let last = conn.finish(&thread, seq).await;
    ended_back(&mut s, &thread, last).await;
}

/// A helper with a sandbox of its own that it left for a machine, run since
/// over its parent's link, is that link's still after a restart: its own
/// sandbox is not reached for that turn, nor takes it. Noted as last run on
/// that machine, as by a hub from before a helper's leave was noted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_that_left_its_own_sandbox_stays_on_its_parents_link_after_a_restart() {
    let mut s = setup("sbx-helper-left-own", |_| {}).await;
    let (mac, _machine) = s.machine("the Mac").await;
    let thread = s.thread("With a helper");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let link = s.link(&thread);
    let helper = helper_over(&s, &mut conn, &thread).await;
    let links = s.hub.sandbox_links.clone();
    let own: NodeId = IdGen::new().id(1);
    links.put_binding_for_tests(&pill_hub::sandbox_links::Binding { thread: helper.clone(), link: own, sandbox_id: "sb-own".into(), ..links.binding(&thread).unwrap() }).unwrap();
    drop(links);
    s.hub.transcripts.set_durable(&helper, pill_hub::transcripts::Meta::LastHost(pill_hub::transcripts::Host::Node(mac))).await;
    std::fs::write(s.here.join("live"), format!("{thread}\n{helper}")).unwrap();

    let mut s = s.restart_keeping(conn).await;
    assert_eq!(s.hub.sandbox_links.helper_link(&helper), Some(link.clone()), "kept on its parent's");
    let mut conn = s.dialled().await;
    conn.send(&NodeFrame::Entry(text_piece(&helper, 2, 1, false, "Found it."))).await;
    wait_for("the helper's piece", || s.hub.transcripts.view(&helper).is_some_and(|v| v.last_seq == 2)).await;
    assert!(tokio::time::timeout(Duration::from_secs(2), s.conns.recv()).await.is_err(), "nothing else dialled");
    let view = s.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.link, view.turn_open, view.cut_seq), (Some(link), true, 0));
    let asked = lines(&s.here.join("calls")).into_iter().filter(|call| call.contains("sb-own")).collect::<Vec<_>>();
    assert_eq!(asked, Vec::<String>::new(), "its own sandbox is left alone");
}

/// Its own sandbox, reached over `own_conn` for something else, does not take
/// `helper` off its parent's `link`: its piece `seq` is taken from `conn`, that
/// link's, never from its own sandbox, and its turn goes on.
async fn stays_its_parents(s: &Setup, conn: &mut Conn, own_conn: &mut Conn, helper: &ThreadId, link: &NodeId, seq: u64) {
    let foreign = s.hub.nodes.foreign_link_frames();
    own_conn.send(&NodeFrame::Entry(text_piece(helper, seq, 1, false, "From its own sandbox."))).await;
    wait_for("its own sandbox's word turned away", || s.hub.nodes.foreign_link_frames() > foreign).await;
    conn.send(&NodeFrame::Entry(text_piece(helper, seq, 1, false, "Found it."))).await;
    wait_for("the helper's piece", || s.hub.transcripts.view(helper).is_some_and(|v| v.last_seq == seq)).await;
    assert_eq!(s.hub.nodes.foreign_link_frames(), foreign + 1, "its parent's link is heard");
    let view = s.hub.transcripts.view(helper).unwrap();
    assert_eq!((view.link.as_ref(), view.turn_open, view.cut_seq), (Some(link), true, 0));
    assert_eq!(s.hub.sandbox_links.running_link(helper).as_ref(), Some(link), "what runs it, though it has its own");
}

/// A helper's own sandbox, reached while the helper runs over its parent's
/// link (made or woken for a transfer, dialled again for a terminal as its
/// link drops, then as the hub restarts), never takes it from that link. A
/// turn of the helper's own, sent to its sandbox once that run is over, runs
/// there. The helper last ran on a machine as the hub restarts, as a hub from
/// before its leave was noted has it; for one that never did, see [`a_helper_run_again_while_its_own_sandbox_is_made`].
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_own_sandbox_reached_again_never_takes_it_off_its_parents_link() {
    let mut s = setup("sbx-helper-own-terminal", |_| {}).await;
    std::fs::write(s.here.join("shells"), "").unwrap();
    let (mac, _machine) = s.machine("the Mac").await;
    let thread = s.thread("With a helper");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let link = s.link(&thread);
    let helper = helper_over(&s, &mut conn, &thread).await;
    let (links, id, provider) = (s.hub.sandbox_links.clone(), helper.clone(), s.provider.clone());
    let made = tokio::spawn(async move { links.ensure_ready(&id, std::slice::from_ref(&provider), EnsureOpts::default()).await });
    let mut own_conn = s.dialled().await;
    let own = made.await.unwrap().expect("its own sandbox linked");
    assert_ne!(own, link);
    stays_its_parents(&s, &mut conn, &mut own_conn, &helper, &link, 2).await;

    // A terminal open there: dialled again as its link drops.
    let links = s.hub.sandbox_links.clone();
    assert_eq!(own_conn.answering(conn.answering(links.reap_now())).await, 0);
    let sandbox = own_conn.sandbox.clone();
    drop(own_conn);
    let mut own_conn = s.dialled().await;
    assert_eq!(own_conn.sandbox, sandbox, "the premise: its own sandbox, for its terminal");
    stays_its_parents(&s, &mut conn, &mut own_conn, &helper, &link, 3).await;

    // And reached again as the hub starts, the helper having last run a turn
    // the hub sent on a machine.
    wait_for("the link up", || links.live(&helper).is_some()).await;
    assert_eq!(own_conn.answering(conn.answering(links.reap_now())).await, 0);
    drop(links);
    s.hub.transcripts.set_durable(&helper, pill_hub::transcripts::Meta::LastHost(pill_hub::transcripts::Host::Node(mac))).await;
    std::fs::write(s.here.join("live"), format!("{thread}\n{helper}")).unwrap();
    s.kept.push(own_conn);
    let mut s = s.restart_keeping(conn).await;
    let (one, other) = (s.dialled().await, s.dialled().await);
    let (mut own_conn, mut conn) = if one.sandbox == sandbox { (one, other) } else { (other, one) };
    assert_eq!(own_conn.sandbox, sandbox, "the premise: reached for its terminal");
    stays_its_parents(&s, &mut conn, &mut own_conn, &helper, &link, 4).await;
    assert_eq!(s.hub.sandbox_links.helper_link(&helper), Some(link));

    conn.send(&NodeFrame::Entry(mark_piece(&helper, 5, ended(TurnOutcome::Completed)))).await;
    s.member.at_rest(helper.as_str(), 4, WITHIN);
    s.member.done("thread.set_target", json!({ "thread": helper, "target": format!("sandbox:{}", s.provider.id) }));
    s.member.done("thread.send", json!({ "thread": helper, "text": "On your own" }));
    let turn = own_conn.handed(&helper).await;
    own_conn.send(&NodeFrame::Applied(Applied { id: turn.id, ok: true, error: None, stopped: false, rotated: false })).await;
    own_conn.send(&NodeFrame::Entry(mark_piece(&helper, 6, started()))).await;
    let last = own_conn.finish(&helper, 6).await;
    s.member.at_rest(helper.as_str(), last - 1, WITHIN);
    let view = s.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.link, view.last_seq), (Some(own), last), "its own sandbox's now");
}

/// A helper that never ran but over its parent's link is sent a message in a
/// sandbox of its own, and run again over that link by its parent's agent
/// while the sandbox is made: the message waits, or was `cancelled` first. It
/// is its parent's link's still as the hub restarts, known so by the leave it
/// was given alone, and its own sandbox neither is reached for that run nor
/// takes it. A turn of its own then runs in its own sandbox. `older`: the hub
/// stopped was from before that leave was noted as where it last ran.
async fn a_helper_run_again_while_its_own_sandbox_is_made(name: &str, cancelled: bool, older: bool) {
    let RunAgain { mut s, conn, own_conn, thread, helper } = run_again_while_its_own_is_made(name, cancelled).await;
    let (link, sandbox) = (s.link(&thread), conn.sandbox.clone());
    let (own, own_sandbox) = (s.link(&helper), own_conn.sandbox.clone());

    s.kept.extend([own_conn, conn]);
    let mut s = s
        .restart_over(|data| {
            if older {
                never_ran(data, &helper);
            }
        })
        .await;
    assert_eq!(s.hub.transcripts.view(&helper).unwrap().last_host.is_none(), older, "the premise: what the hub stopped had noted");
    assert_eq!(s.hub.sandbox_links.helper_link(&helper), Some(link.clone()), "its parent's helper still");
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "its parent's");
    assert!(tokio::time::timeout(Duration::from_secs(2), s.conns.recv()).await.is_err(), "its own sandbox is not reached");

    let (links, id, provider) = (s.hub.sandbox_links.clone(), helper.clone(), s.provider.clone());
    let reached = tokio::spawn(async move { links.ensure_ready(&id, std::slice::from_ref(&provider), EnsureOpts::default()).await });
    let mut own_conn = s.dialled().await;
    assert_eq!((reached.await.unwrap(), &own_conn.sandbox), (Ok(own.clone()), &own_sandbox), "its own, reached for something else");
    stays_its_parents(&s, &mut conn, &mut own_conn, &helper, &link, 4).await;

    conn.send(&NodeFrame::Entry(mark_piece(&helper, 5, ended(TurnOutcome::Completed)))).await;
    if cancelled {
        s.member.at_rest(helper.as_str(), 4, WITHIN);
        s.member.done("thread.send", json!({ "thread": helper, "text": "On your own" }));
    }
    let turn = own_conn.handed(&helper).await;
    assert_eq!(turn.message.text, "On your own");
    ran_in_own(&mut s, &mut own_conn, &helper, &turn).await;
}

/// The store at `data` as a hub from before a helper's leave was noted as where
/// it last ran left it, `helper` having taken no turn of its own.
fn never_ran(data: &Path, helper: &ThreadId) {
    let db = rusqlite::Connection::open(data.join("transcripts.db")).unwrap();
    assert_eq!(db.execute("UPDATE thread SET last_host = '' WHERE thread = ?1", [helper.as_str()]).unwrap(), 1);
}

/// `helper` still noted at `data` as run over `link`, as a hub that let go of
/// none as it placed one in its own sandbox left it.
fn still_noted_on(data: &Path, helper: &ThreadId, link: &NodeId) {
    let db = rusqlite::Connection::open(data.join("sandbox_threads.db")).unwrap();
    db.execute("INSERT OR REPLACE INTO link_helpers (thread_id, link_id) VALUES (?1, ?2)", [helper.as_str(), link.as_str()]).unwrap();
}

/// `helper` takes `turn`, handed over `own_conn`, in its own sandbox, to its
/// end: it is that sandbox's, and no other link's helper.
async fn ran_in_own(s: &mut Setup, own_conn: &mut Conn, helper: &ThreadId, turn: &StartTurn) {
    let own = s.link(helper);
    assert_eq!(s.hub.sandbox_links.helper_link(helper), None, "its parent's helper no more, once placed in its own");
    applied(own_conn, turn).await;
    let seq = s.hub.transcripts.view(helper).unwrap().last_seq + 1;
    own_conn.send(&NodeFrame::Entry(mark_piece(helper, seq, started()))).await;
    let last = own_conn.finish(helper, seq).await;
    s.member.at_rest(helper.as_str(), last - 1, WITHIN);
    let view = s.hub.transcripts.view(helper).unwrap();
    assert_eq!((view.link, view.last_seq), (Some(own.clone()), last), "its own sandbox's now");
    assert_eq!(view.last_host, Some(pill_hub::transcripts::Host::Sandbox(own)));
}

/// `helper`, run over `thread`'s link by its agent while its own sandbox,
/// linked over `own_conn`, was made.
struct RunAgain {
    s: Setup,
    conn: Conn,
    own_conn: Conn,
    thread: ThreadId,
    helper: ThreadId,
}

/// [`a_helper_run_again_while_its_own_sandbox_is_made`], up to the restart.
async fn run_again_while_its_own_is_made(name: &str, cancelled: bool) -> RunAgain {
    let mut s = setup(name, |_| {}).await;
    let thread = s.thread("With a helper");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let link = s.link(&thread);
    let helper = helper_over(&s, &mut conn, &thread).await;
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
    s.member.at_rest(helper.as_str(), 1, WITHIN);

    let creates = s.creates();
    std::fs::write(s.here.join("hold"), "").unwrap();
    s.member.done("thread.set_target", json!({ "thread": helper, "target": format!("sandbox:{}", s.provider.id) }));
    s.member.done("thread.send", json!({ "thread": helper, "text": "On your own" }));
    wait_for("its own sandbox being made", || s.creates() > creates).await;
    if cancelled {
        let queued = s.member.thread(helper.as_str()).0["queued"][0]["id"].clone();
        s.member.done("thread.queued_cancel", json!({ "thread": helper, "message": queued }));
    }
    run_over(&s, &mut conn, &thread, &helper, 3).await;
    std::fs::remove_file(s.here.join("hold")).unwrap();
    let own_conn = s.dialled().await;
    let links = s.hub.sandbox_links.clone();
    wait_for("its own sandbox linked", || links.live(&helper).is_some()).await;
    drop(links);
    let view = s.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.link.as_ref(), view.turn_open), (Some(&link), true), "the premise: run over its parent's link alone");
    assert_eq!(view.last_host, Some(pill_hub::transcripts::Host::Sandbox(link)), "where it last ran");
    std::fs::write(s.here.join("live"), format!("{thread}\n{helper}")).unwrap();
    RunAgain { s, conn, own_conn, thread, helper }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_run_again_before_its_queued_message_stays_on_its_parents_link_after_a_restart() {
    a_helper_run_again_while_its_own_sandbox_is_made("sbx-helper-again-queued", false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_run_again_after_its_message_was_cancelled_stays_on_its_parents_link_after_a_restart() {
    a_helper_run_again_while_its_own_sandbox_is_made("sbx-helper-again-cancelled", true, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_an_older_hub_ran_again_stays_on_its_parents_link_after_a_restart() {
    a_helper_run_again_while_its_own_sandbox_is_made("sbx-helper-again-older", true, true).await;
}

/// Its parent's sandbox being destroyed as the hub stopped, the turn it runs
/// there ends with it as the hub starts again: its own sandbox is not reached
/// for that turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_turn_ends_with_its_parents_sandbox_after_a_restart_though_it_has_its_own() {
    let RunAgain { mut s, conn, own_conn, thread, helper } = run_again_while_its_own_is_made("sbx-helper-again-doomed", true).await;
    let own_sandbox = own_conn.sandbox.clone();
    s.kept.extend([own_conn, conn]);
    let mut s = s
        .restart_over(|data| {
            let db = rusqlite::Connection::open(data.join("sandbox_threads.db")).unwrap();
            assert_eq!(db.execute("UPDATE thread_sandboxes SET state = 'destroying' WHERE thread_id = ?1", [thread.as_str()]).unwrap(), 1);
        })
        .await;
    if let Ok(Some(conn)) = tokio::time::timeout(Duration::from_secs(2), s.conns.recv()).await {
        assert_ne!(conn.sandbox, own_sandbox, "its own sandbox is not reached");
    }
    assert_eq!(s.hub.transcripts.view(&helper).unwrap().link, None, "on no link that comes back");
    let links = s.hub.sandbox_links.clone();
    tokio::time::timeout(WITHIN, links.reap_now()).await.expect("what was being destroyed is looked at");
    let until = tokio::time::Instant::now() + WITHIN;
    while s.state(&helper) == "running" || s.hub.transcripts.view(&helper).is_some_and(|v| v.turn_open) {
        assert!(tokio::time::Instant::now() < until, "the helper's turn was left running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(links.helper_link(&helper), None, "no helper of a link that is gone");
}

/// How a helper's own sandbox, which it took a turn in, is no more.
#[derive(Clone, Copy, PartialEq, Debug)]
enum OwnGone {
    /// Another is made in its place, no turn of the helper's run there yet.
    Replaced,
    /// Destroyed, and none made since.
    Destroyed,
}

/// A helper run in a sandbox of its own is its parent's link's no more, from
/// the moment it is placed there: not as that sandbox is replaced or destroyed,
/// nor as the hub restarts then, though an `older` hub had left it noted on
/// that link. Its next turn runs in its own sandbox.
async fn a_helper_that_ran_in_its_own_sandbox_is_never_its_parents_links_again(name: &str, gone: OwnGone, older: bool) {
    let mut s = setup(name, |_| {}).await;
    let thread = s.thread("With a helper");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let (link, sandbox) = (s.link(&thread), conn.sandbox.clone());
    let helper = helper_over(&s, &mut conn, &thread).await;
    assert_eq!(s.hub.sandbox_links.helper_link(&helper), Some(link.clone()), "the premise: its parent's helper");
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
    s.member.at_rest(helper.as_str(), 1, WITHIN);
    s.member.done("thread.set_target", json!({ "thread": helper, "target": format!("sandbox:{}", s.provider.id) }));
    s.member.done("thread.send", json!({ "thread": helper, "text": "On your own" }));
    let mut own_conn = s.dialled().await;
    let turn = own_conn.handed(&helper).await;
    ran_in_own(&mut s, &mut own_conn, &helper, &turn).await;

    let (links, first, own_sandbox) = (s.hub.sandbox_links.clone(), s.link(&helper), own_conn.sandbox.clone());
    let own = match gone {
        OwnGone::Replaced => {
            std::fs::remove_dir_all(s.here.join("boxes").join(&own_sandbox)).unwrap();
            drop(own_conn);
            wait_for("the dropped link to be seen", || links.live(&helper).is_none()).await;
            let (of, id, provider) = (links.clone(), helper.clone(), s.provider.clone());
            let made = tokio::spawn(async move { of.ensure_ready(&id, std::slice::from_ref(&provider), EnsureOpts::default()).await });
            let fresh = s.dialled().await;
            let own = made.await.unwrap().expect("a fresh one linked");
            assert_ne!((&own, &fresh.sandbox), (&first, &own_sandbox));
            s.kept.push(fresh);
            Some(own)
        }
        OwnGone::Destroyed => {
            s.member.done("sandbox.stop", json!({ "provider": s.provider.id, "sandbox": own_sandbox, "kill": true }));
            wait_for("its own sandbox gone", || links.binding(&helper).is_none()).await;
            s.kept.push(own_conn);
            None
        }
    };
    let whose = |s: &Setup| {
        let links = &s.hub.sandbox_links;
        assert_eq!((links.helper_link(&helper), links.thread_link(&helper).map(|on| on.link)), (None, own.clone()), "{gone:?}: never its parent's");
        assert_eq!(s.hub.transcripts.view(&helper).unwrap().link, own, "{gone:?}: nor run by it");
    };
    whose(&s);
    drop(links);

    std::fs::write(s.here.join("live"), thread.as_str()).unwrap();
    s.kept.push(conn);
    let mut s = s
        .restart_over(|data| {
            if older {
                still_noted_on(data, &helper, &link);
            }
        })
        .await;
    whose(&s);
    let conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "its parent's, for its parent's turn");
    s.member.done("thread.send", json!({ "thread": helper, "text": "Again" }));
    let mut own_conn = s.dialled().await;
    let turn = own_conn.handed(&helper).await;
    ran_in_own(&mut s, &mut own_conn, &helper, &turn).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_is_never_its_parents_links_again_once_its_own_sandbox_is_replaced() {
    a_helper_that_ran_in_its_own_sandbox_is_never_its_parents_links_again("sbx-own-replaced", OwnGone::Replaced, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_an_older_hub_left_noted_is_its_own_replaced_sandboxs() {
    a_helper_that_ran_in_its_own_sandbox_is_never_its_parents_links_again("sbx-own-replaced-older", OwnGone::Replaced, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_is_never_its_parents_links_again_once_its_own_sandbox_is_destroyed() {
    a_helper_that_ran_in_its_own_sandbox_is_never_its_parents_links_again("sbx-own-destroyed", OwnGone::Destroyed, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_an_older_hub_left_noted_is_nobodys_once_its_own_sandbox_is_destroyed() {
    a_helper_that_ran_in_its_own_sandbox_is_never_its_parents_links_again("sbx-own-destroyed-older", OwnGone::Destroyed, true).await;
}

/// Nor is one whose first turn in its own sandbox was refused there, so that it
/// never took one: it is its own sandbox's as the hub restarts, though an
/// `older` hub had left it noted on its parent's link.
async fn a_helper_whose_first_turn_of_its_own_was_refused(name: &str, older: bool) {
    let mut s = setup(name, |_| {}).await;
    let thread = s.thread("With a helper");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let link = s.link(&thread);
    let helper = helper_over(&s, &mut conn, &thread).await;
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
    s.member.at_rest(helper.as_str(), 1, WITHIN);
    s.member.done("thread.set_target", json!({ "thread": helper, "target": format!("sandbox:{}", s.provider.id) }));
    s.member.done("thread.send", json!({ "thread": helper, "text": "On your own" }));
    let mut own_conn = s.dialled().await;
    let turn = own_conn.handed(&helper).await;
    let own = s.link(&helper);
    assert_eq!(s.hub.sandbox_links.helper_link(&helper), None, "its parent's helper no more, once placed in its own");
    refuses(&mut s, &mut own_conn, &helper, &turn).await;
    let view = s.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.link, view.last_host), (Some(own.clone()), Some(pill_hub::transcripts::Host::Sandbox(link.clone()))), "the premise: placed there, no turn taken there");

    std::fs::write(s.here.join("live"), thread.as_str()).unwrap();
    s.kept.extend([own_conn, conn]);
    let s = s
        .restart_over(|data| {
            if older {
                never_ran(data, &helper);
                still_noted_on(data, &helper, &link);
            }
        })
        .await;
    assert_eq!(s.hub.sandbox_links.helper_link(&helper), None, "no helper of its parent's link");
    assert_eq!(s.hub.transcripts.view(&helper).unwrap().link, Some(own), "its own sandbox's");
}

/// The turn handed is refused over `conn`, and is over.
async fn refuses(s: &mut Setup, conn: &mut Conn, thread: &ThreadId, turn: &StartTurn) {
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some("the harness would not start".into()), stopped: false, rotated: false })).await;
    is_over(s, thread).await;
}

/// `thread` runs no turn.
async fn is_over(s: &mut Setup, thread: &ThreadId) {
    let until = tokio::time::Instant::now() + WITHIN;
    while s.state(thread) == "running" {
        assert!(tokio::time::Instant::now() < until, "the refused turn is over");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.hub.settle().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_refused_its_first_turn_of_its_own_is_its_own_sandboxs_after_a_restart() {
    a_helper_whose_first_turn_of_its_own_was_refused("sbx-own-refused", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_an_older_hub_left_noted_refused_its_first_turn_is_its_own_sandboxs_after_a_restart() {
    a_helper_whose_first_turn_of_its_own_was_refused("sbx-own-refused-older", true).await;
}

/// A helper that took a turn in its own sandbox, then was placed on a machine
/// that let go of it before it took one there, and is run since over its
/// parent's link: it is that link's still after a restart, though its own
/// sandbox is there and took the last turn the hub sent it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_run_over_its_parents_link_after_a_machine_took_no_turn_stays_there_after_a_restart() {
    use pill_hub::transcripts::{Host, Meta};
    let mut s = setup("sbx-own-then-server", |_| {}).await;
    let (server, mut machine) = s.machine("the server").await;
    let thread = s.thread("With a helper");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let (link, sandbox) = (s.link(&thread), conn.sandbox.clone());
    let helper = helper_over(&s, &mut conn, &thread).await;
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
    s.member.at_rest(helper.as_str(), 1, WITHIN);
    s.member.done("thread.set_target", json!({ "thread": helper, "target": format!("sandbox:{}", s.provider.id) }));
    s.member.done("thread.send", json!({ "thread": helper, "text": "On your own" }));
    let mut own_conn = s.dialled().await;
    let turn = own_conn.handed(&helper).await;
    ran_in_own(&mut s, &mut own_conn, &helper, &turn).await;
    let own = s.link(&helper);

    s.member.done("thread.set_target", json!({ "thread": helper, "target": format!("node:{server}") }));
    s.member.done("thread.send", json!({ "thread": helper, "text": "On the server" }));
    let turn = handed_on(&mut machine, &helper).await;
    machine.send(&NodeFrame::Applied(Applied { id: turn.id, ok: false, error: Some("the harness would not start".into()), stopped: false, rotated: false })).await;
    is_over(&mut s, &helper).await;
    // Still queued, it would run in its own sandbox as its target changes.
    let queued = s.member.thread(helper.as_str()).0["queued"][0]["id"].clone();
    s.member.done("thread.queued_cancel", json!({ "thread": helper, "message": queued }));
    s.member.done("thread.set_target", json!({ "thread": helper, "target": format!("sandbox:{}", s.provider.id) }));
    // As one its server let go of is left (`Runner::lives_on_no_machine`).
    s.hub.transcripts.set_durable(&helper, Meta::NoNode).await;
    let view = s.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.runner(), view.last_host), (None, Some(Host::Sandbox(own))), "the premise: its own sandbox took its last turn, and nothing runs it");

    let seq = view.last_seq + 1;
    run_over(&s, &mut conn, &thread, &helper, seq).await;
    std::fs::write(s.here.join("live"), format!("{thread}\n{helper}")).unwrap();
    s.kept.push(own_conn);
    let mut s = s.restart_keeping(conn).await;
    assert_eq!(s.hub.sandbox_links.helper_link(&helper), Some(link.clone()), "its parent's helper still");
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "its parent's");
    assert!(tokio::time::timeout(Duration::from_secs(2), s.conns.recv()).await.is_err(), "its own sandbox is not reached");
    conn.send(&NodeFrame::Entry(text_piece(&helper, seq + 1, 1, false, "Found it."))).await;
    wait_for("the helper's piece", || s.hub.transcripts.view(&helper).is_some_and(|v| v.last_seq == seq + 1)).await;
    let view = s.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.link, view.turn_open, view.cut_seq), (Some(link), true, 0));
}

/// A sandbox made in place of one found gone takes over the thread left on
/// that one's link, before any turn is placed there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_made_in_place_of_one_gone_takes_its_thread_over() {
    let mut s = setup("sbx-in-place", |_| {}).await;
    let thread = s.thread("At rest");
    let conn = s.linked(&thread).await;
    let (sandbox, old) = (conn.sandbox.clone(), s.link(&thread));
    std::fs::remove_dir_all(s.here.join("boxes").join(&sandbox)).unwrap();
    drop(conn);
    let links = s.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    assert_eq!(s.hub.transcripts.view(&thread).unwrap().link, Some(old.clone()), "the premise: left on it");

    let (id, provider) = (thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { links.ensure_ready(&id, std::slice::from_ref(&provider), EnsureOpts::default()).await });
    let conn = s.dialled().await;
    let new = made.await.unwrap().expect("a fresh one linked");
    assert_ne!((&conn.sandbox, &new), (&sandbox, &old));
    assert_eq!(s.hub.transcripts.view(&thread).unwrap().link, Some(new));
}

/// A thread that was a helper over another's link once, noted there still, and
/// runs a turn in its own sandbox since: that link is not dialled again for it
/// as it drops.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_is_not_dialled_again_for_a_helper_that_runs_in_its_own_sandbox_since() {
    let mut s = setup("sbx-former-helper-drop", |_| {}).await;
    let (parent, thread) = (s.thread("At rest"), s.thread("Once its helper"));
    let parent_conn = s.linked(&parent).await;
    let (mut conn, seq) = s.turn_open(&thread, "Start").await;
    s.hub.sandbox_links.bind_helper(&thread, &s.link(&parent));
    drop(parent_conn);
    assert!(tokio::time::timeout(Duration::from_secs(3), s.conns.recv()).await.is_err(), "nothing runs over it");
    assert!(s.hub.sandbox_links.live(&parent).is_none());
    let last = conn.finish(&thread, seq).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.hub.transcripts.view(&thread).unwrap().link, Some(s.link(&thread)));
}

/// Nor is it reached as the hub starts for one whose first turn back in its own
/// sandbox was handed there, not answered as taken yet: whichever of the two
/// sandboxes was made first, the thread is its own sandbox's, and what noted it
/// as a helper goes.
async fn a_former_helper_handed_back(name: &str, parent_first: bool) {
    let mut s = setup(name, |_| {}).await;
    let parent = s.thread("Its parent once");
    let mut parent_conn = None;
    if parent_first {
        parent_conn = Some(s.linked(&parent).await);
        s.clock.advance(1_000);
    }
    let (conn, thread, first) = handed_back_in(&mut s).await;
    if !parent_first {
        s.clock.advance(1_000);
        parent_conn = Some(s.linked(&parent).await);
    }
    let made = |thread: &ThreadId| s.hub.sandbox_links.binding(thread).unwrap().created_at;
    assert_eq!(made(&parent) < made(&thread), parent_first, "the premise: which is looked at first");
    let sandbox = conn.sandbox.clone();
    s.hub.sandbox_links.bind_helper(&thread, &s.link(&parent));
    s.kept.extend(parent_conn);

    let mut s = s.restart_keeping(conn).await;
    assert_eq!(s.hub.sandbox_links.helper_link(&thread), None, "no helper any more");
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "its own");
    let (again, last) = conn.run(&thread).await;
    assert_eq!(again.id, first.id, "the same turn");
    ended_back(&mut s, &thread, last).await;
    assert!(tokio::time::timeout(Duration::from_secs(2), s.conns.recv()).await.is_err(), "its parent's is not reached");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_former_helper_handed_back_in_its_own_sandbox_is_its_own_after_a_restart() {
    a_former_helper_handed_back("sbx-former-helper-first", true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_former_helper_handed_back_in_a_sandbox_made_first_is_its_own_after_a_restart() {
    a_former_helper_handed_back("sbx-former-helper-last", false).await;
}

/// So is one whose very first turn of its own was handed in its sandbox, where
/// it ran nowhere else since it was a helper: nothing says it took a turn
/// anywhere, and still it is its own sandbox's before any is reached.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_former_helper_handed_its_first_turn_is_its_own_sandboxs_after_a_restart() {
    let mut s = setup("sbx-former-helper-new", |_| {}).await;
    let (parent, thread) = (s.thread("Its parent once"), s.thread("Once its helper"));
    let parent_conn = s.linked(&parent).await;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Back" }));
    let mut conn = s.dialled().await;
    let first = conn.handed(&thread).await;
    let (sandbox, own) = (conn.sandbox.clone(), s.link(&thread));
    s.hub.sandbox_links.bind_helper(&thread, &s.link(&parent));
    let view = s.hub.transcripts.view(&thread).unwrap();
    assert_eq!((view.last_host, view.link), (None, Some(own.clone())), "the premise: handed there, not taken yet");

    s.kept.push(parent_conn);
    let mut s = s.restart_keeping(conn).await;
    assert_eq!(s.hub.sandbox_links.helper_link(&thread), None, "no helper any more");
    assert_eq!(s.hub.transcripts.view(&thread).unwrap().link, Some(own));
    let mut conn = s.dialled().await;
    assert_eq!(conn.sandbox, sandbox, "its own");
    let (again, last) = conn.run(&thread).await;
    assert_eq!(again.id, first.id, "the same turn");
    ended_back(&mut s, &thread, last).await;
    assert!(tokio::time::timeout(Duration::from_secs(2), s.conns.recv()).await.is_err(), "its parent's is not reached");
}

/// What is left of a helper noted on a sandbox's link that no longer runs it
/// goes: as a machine takes a turn of it, though it lived there already, and
/// as the hub starts. One with a sandbox of its own is its own link's then,
/// never the other's. One the link runs still is kept. One of a sandbox being
/// destroyed is put on no link, and is let go of with that sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_stale_link_is_let_go_of_and_never_takes_it_from_its_own_sandbox() {
    let mut s = setup("sbx-stale-helpers", |_| {}).await;
    let (mac, mut machine) = s.machine("the Mac").await;
    let thread = s.thread("With helpers");
    let (mut conn, _) = s.turn_open(&thread, "Start").await;
    let link = s.link(&thread);
    let kept = helper_over(&s, &mut conn, &thread).await;
    let own = s.thread("In its own sandbox");
    let own_conn = s.linked(&own).await;
    let own_link = s.link(&own);
    let on_mac = s.thread("On the Mac");
    ran_on(&mut s, &mut machine, &mac, &on_mac).await;
    let left = s.thread("Of a link that is gone");
    let ending = s.thread("Of a sandbox being destroyed");

    let links = s.hub.sandbox_links.clone();
    links.bind_helper(&on_mac, &link);
    ran_on(&mut s, &mut machine, &mac, &on_mac).await;
    assert_eq!(links.helper_link(&on_mac), None, "a turn of it was sent where it lived already");

    let (gone, going): (NodeId, NodeId) = (IdGen::new().id(1), IdGen::new().id(2));
    let going_of = s.thread("Its sandbox is being destroyed");
    links.put_binding_for_tests(&pill_hub::sandbox_links::Binding { thread: going_of, link: going.clone(), sandbox_id: "sb-going".into(), secret_key: "none".into(), state: BindingState::Destroying, ..links.binding(&thread).unwrap() }).unwrap();
    for (helper, link) in [(&on_mac, &link), (&own, &link), (&left, &gone), (&ending, &going)] {
        links.bind_helper(helper, link);
    }
    drop(links);
    s.hub.transcripts.flush().await;
    s.kept.push(own_conn);
    let s = s.restart_keeping(conn).await;
    let noted = |thread: &ThreadId| s.hub.sandbox_links.helper_link(thread);
    let runs_on = |thread: &ThreadId| s.hub.transcripts.view(thread).and_then(|view| view.link);
    assert_eq!((noted(&own), runs_on(&own)), (None, Some(own_link)), "its own sandbox's");
    assert_eq!((noted(&on_mac), runs_on(&on_mac)), (None, None), "the machine's");
    assert_eq!((noted(&left), runs_on(&left)), (None, None), "nobody's");
    assert_eq!((noted(&kept), runs_on(&kept)), (Some(link.clone()), Some(link)), "the link's still");
    assert_eq!(runs_on(&ending), None, "nobody's");
    wait_for("the helper of the sandbox being destroyed let go of", || noted(&ending).is_none()).await;
    assert_eq!(runs_on(&ending), None, "nobody's still");
}
