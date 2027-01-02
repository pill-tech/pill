//! Threads in cloud sandboxes of their own (Wave S2): a thread whose target
//! is a provider that runs threads gets a sandbox made on demand, reached by
//! the hub at the sandbox's private endpoint, and never becomes a node.
//!
//! The provider is a stand-in plugin (a shell script on the Pill Sandbox
//! Plugin API v1.1) that keeps each sandbox as a folder; its `endpoint`
//! points at a stand-in sandbox server in this process, which takes the
//! hub's WebSocket only with the secret the hub put in that sandbox, and
//! speaks the node's frames. Model requests go through the gateway tunnel
//! to a stand-in gateway.
//!
//! Run with `cargo test -p pill-hub --test sandboxes sandbox_threads::`.
//!
//! Unix only: its stand-in programs are `/bin/sh` scripts.
#![cfg(unix)]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::sandbox_links::{BindingState, EnsureOpts};
use pill_hub::transcripts::Meta;
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_proto::sandbox_tunnel::{b64_decode, b64_encode, GatewayHttpReq};
use pill_proto::terminal::{HubTerminalFrame, NodeTerminalFrame, TerminalReply, TerminalSessionInfo, TERMINAL_PTY_FEATURE};
use pill_proto::wire::{Ack, Applied, Carries, Hello, HubFrame, NodeFrame, StartTurn, TurnOutcome, THREAD_BASES_FEATURE, WIRE_VERSION};
use pill_proto::command::{Command, TurnWanted};
use pill_proto::{IdGen, NodeId, SandboxProvider, ThreadId, Workspace, WORKSPACE_KEY};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const WITHIN: Duration = Duration::from_secs(30);

/// What a stand-in sandbox server with `steer-again` beside the plugin says
/// it speaks, as a real `pill-node` does: it keeps a durable steer whose
/// turn ended (`durable_steer`) and takes one sent again only for a turn
/// running on it now (`steer_only_running`), handing back one that missed.
const STEER_AGAIN: &[&str] = &["durable_steer", pill_proto::wire::STEER_ONLY_RUNNING_FEATURE];

/// What a stand-in sandbox server with `consult` beside the plugin says it
/// speaks, as a real `pill-node` does: it runs system jobs, takes the hub's
/// own entries, reads its thread's folder for a consult, and keeps a
/// consult's session warm.
const CONSULTS: &[&str] = &[
    "harness_ask_bare",
    pill_proto::wire::THREAD_ENTRY_FEATURE,
    pill_proto::wire::READ_ONLY_CONSULT_FEATURE,
    pill_proto::wire::CONSULT_WARM_SESSION_FEATURE,
];

/// The stand-in provider. Each sandbox is a folder under `boxes/`, its
/// state in `state` and the secret its `exec` was given in `secret`. It
/// notes every call beside itself (`created-args`, `resumes`, `stops`,
/// `destroyed`, `endpoints`, `execs`). `no-isolated` beside it: its
/// `create` takes no `--isolated`; `expire`: its snapshots are gone;
/// `closed-inbound`: the most closed inbound mode `describe` names;
/// `inbound-modes`: the only `--inbound` modes `create` takes (one a line,
/// any other refused with `invalid_input`, as `pill-sandbox-lab` does);
/// `refuse`: `create` fails with the code it holds; `create-wait`: the
/// seconds `create` takes; every `create` asked is noted in `create-calls`
/// and, while `create-gate` is there, waits for it to go; `never-runs`:
/// its sandboxes never get past `starting`, or are in the state it holds
/// from the first; `resume-fail`: `resume` fails with `unavailable`;
/// `resume-paused`: `resume` fails with `provider_paused`, as Home
/// Sandbox paused by its operator says;
/// `resume-wait`: the seconds `resume` takes (every `resume` that has read
/// it is noted in `resume-calls`); `resume-gate`: each `resume` waits while
/// it is there; `max-running`: `resume`
/// fails while that many of its sandboxes run, with `capacity_exhausted`
/// (or the code `full-code` holds), or with `full-untyped` beside it as an
/// HTTP 503 with no code (as `offbox-server` says `max concurrent VMs`);
/// every `stop` tried is noted in `stop-tries` (and every `stop` asked,
/// of a sandbox it has or not, in `stop-calls`); `stop-gate`: each `stop`
/// waits while it is there; `destroy-strict`: `destroy` of a sandbox it
/// does not have says `not_found`; `resume-forgets`: a woken
/// sandbox's server did not come back (its secret is gone, so it is
/// refused until a bootstrap); `no-endpoint`: `endpoint`
/// fails with `unavailable` (beside the plugin: for every sandbox; in a
/// sandbox's own folder: for that one alone); `destroy-fails`: `destroy` fails with
/// `unavailable`; `destroy-gate`: each `destroy` (noted in `destroy-calls`)
/// waits while it is there; `stop-fails`: `stop` fails with `unavailable` (its
/// words what it holds, else `cannot stop now`);
/// `workspace-at`: the workspace a sandbox's `PREPARE` says it made;
/// `file-write`: its server's hello says it saves files;
/// `hub-compact`: it says it runs the hub's own compactions;
/// `list-fails`: `list` fails with `unavailable`; `lists-boxes`: `list`
/// names each sandbox not stopped (else it names none); every `status`
/// asked is noted in `statuses`;
/// `real-exec`: `exec` runs what it is asked for
/// real, in the sandbox's folder, with `pill` there its `PILL_SANDBOX_HOME`
/// and only `old` (the image's own programs) and `tools` on its `PATH`,
/// each run's kind and exit code noted in `real-execs` ([`real_exec`]);
/// with `stage-fails`, every part sent fails on the way as a plugin says
/// so (its JSON error on stdout, `network`), noted `stage-failed 1`;
/// with `bootstrap-fails`, every bootstrap fails so (`sandbox_stopping`,
/// its stderr empty), noted `bootstrap-failed 1`; each
/// step of a push (`probe`, `stage`, `finish`) notes how many sandboxes
/// are in one at once in `pushes-at-once`, a part held `push-wait`
/// seconds where that is set; a
/// bootstrap that ran notes the release of the `pill-node` it started (the
/// one the hub put in, else the image's) in the sandbox's `serving`.
const PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
gone() { echo "{\"error\":{\"code\":\"not_found\",\"message\":\"no such sandbox\"}}"; exit 1; }
case "$c" in
describe)
  if [ -f "$here/no-isolated" ]; then create='["project","ttl","inbound"]'; else create='["project","ttl","from","inbound","isolated"]'; fi
  closed=""; [ -f "$here/closed-inbound" ] && closed=",\"closed_inbound\":\"$(cat "$here/closed-inbound")\""
  echo "{\"api\":1,\"name\":\"Mock Cloud\",\"create\":$create,\"fields\":{\"live_sandboxes\":true,\"stop_action\":true},\"capabilities\":{\"endpoint\":true,\"resume\":true$closed}}" ;;
create)
  echo "$*" >> "$here/create-calls"; while [ -f "$here/create-gate" ]; do sleep 0.05; done
  sleep "$(cat "$here/create-wait" 2>/dev/null || echo 0.3)"
  echo "$*" >> "$here/created-args"
  if [ -f "$here/refuse" ]; then echo "{\"error\":{\"code\":\"$(cat "$here/refuse")\",\"message\":\"cannot make one now\"}}"; exit 1; fi
  if [ -f "$here/inbound-modes" ]; then
    mode=""; prev=""; for a in "$@"; do [ "$prev" = "--inbound" ] && mode="$a"; prev="$a"; done
    if [ -n "$mode" ] && ! grep -qx -- "$mode" "$here/inbound-modes"; then echo "{\"error\":{\"code\":\"invalid_input\",\"message\":\"unknown inbound mode $mode\"}}"; exit 2; fi
  fi
  n="sb-$$"; mkdir "$root/$n"
  if [ -f "$here/never-runs" ]; then s="$(cat "$here/never-runs")"; echo "${s:-starting}" > "$root/$n/state"; else echo running > "$root/$n/state"; fi
  echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; echo "$1" >> "$here/statuses"; [ -d "$root/$1" ] || gone; echo "{\"id\":\"$1\",\"state\":\"$(cat "$root/$1/state")\"}" ;;
endpoint) shift; id="$1"; [ -d "$root/$id" ] || gone
  if [ -f "$here/no-endpoint" ] || [ -f "$root/$id/no-endpoint" ]; then echo '{"error":{"code":"unavailable","message":"no endpoint now"}}'; exit 1; fi
  echo "$id" >> "$here/endpoints"
  echo "{\"url\":\"http://127.0.0.1:$(cat "$here/port")/?_token=tok-$id\",\"port\":41932,\"public\":false}" ;;
exec) shift; id="$1"; [ -d "$root/$id" ] || exit 1
  if [ -f "$here/real-exec" ]; then shift
    case "$*" in *sandbox-secret*) kind=bootstrap ;; *"uname -s"*) kind=probe ;; *sha256sum*) kind=finish ;; *"base64 -d"*) kind=stage ;; *) kind=other ;; esac
    if [ "$kind" = stage ] && [ -f "$here/stage-fails" ]; then cat > /dev/null; echo "stage-failed 1" >> "$here/real-execs"
      echo '{"error":{"code":"network","message":"connect timeout 350ms"}}'; exit 1; fi
    if [ "$kind" = bootstrap ] && [ -f "$here/bootstrap-fails" ]; then cat > /dev/null; echo "bootstrap-failed 1" >> "$here/real-execs"
      echo '{"error":{"code":"sandbox_stopping","message":"the sandbox is stopping"}}'; exit 1; fi
    case "$kind" in probe|stage|finish) mkdir -p "$here/pushing"; : > "$here/pushing/$id"; ls "$here/pushing" | wc -l >> "$here/pushes-at-once"
      [ "$kind" = stage ] && [ -f "$here/push-wait" ] && sleep "$(cat "$here/push-wait")" ;; esac
    ( cd "$root/$id" && HOME="$root/$id" PILL_SANDBOX_HOME="$root/$id/pill" PILL_SANDBOX_NO_LINK=1 PILL_SANDBOX_RESERVED_PORTS="$root/$id/reserved-ports" PATH="$here/old:$here/tools" "$@" ); rc=$?
    rm -f "$here/pushing/$id"
    echo "$kind $rc" >> "$here/real-execs"
    if [ "$kind" = bootstrap ] && [ $rc -eq 0 ]; then cp "$root/$id/pill/sandbox-secret" "$root/$id/secret"; echo "$id" >> "$here/execs"
      n="$root/$id/pill/bin/pill-node"; [ -x "$n" ] || n="$here/old/pill-node"
      if [ -x "$n" ]; then "$n" --version | { read -r _ v _; echo "$v"; } > "$root/$id/serving"; fi
    fi
    exit $rc
  fi
  case "$*" in *sandbox-secret*) cat > "$root/$id/secret"; echo "$id" >> "$here/execs" ;; *"pwd -P"*) cat > /dev/null; [ -f "$here/workspace-at" ] && cat "$here/workspace-at" ;; *) cat > /dev/null ;; esac ;;
resume) shift; id="$1"; secs=$(cat "$here/resume-wait" 2>/dev/null || echo 0.3); echo "$id" >> "$here/resume-calls"; sleep "$secs"; while [ -f "$here/resume-gate" ]; do sleep 0.05; done; echo "$id" >> "$here/resumes"
  if [ -f "$here/resume-paused" ]; then echo '{"error":{"code":"provider_paused","message":"home-sandboxd is paused by operator"}}'; exit 1; fi
  if [ -f "$here/resume-fail" ]; then echo '{"error":{"code":"unavailable","message":"cannot wake it now"}}'; exit 1; fi
  if [ -f "$here/max-running" ]; then most=$(cat "$here/max-running"); up=$(cat "$root"/*/state 2>/dev/null | grep -cx running)
    if [ "$up" -ge "$most" ]; then
      if [ -f "$here/full-untyped" ]; then echo "{\"error\":{\"message\":\"HTTP 503 Service Unavailable: max concurrent VMs reached ($up/$most)\"}}"; else echo "{\"error\":{\"code\":\"$(cat "$here/full-code" 2>/dev/null || echo capacity_exhausted)\",\"message\":\"no room to wake it now\"}}"; fi
      exit 1
    fi
  fi
  if [ -f "$here/expire" ]; then echo '{"error":{"code":"snapshot_expired","message":"the snapshot is gone"}}'; exit 1; fi
  [ -d "$root/$id" ] || gone; [ -f "$here/resume-forgets" ] && rm -f "$root/$id/secret"
  echo running > "$root/$id/state"; echo "{\"id\":\"$id\",\"state\":\"running\"}" ;;
stop) shift; id="$1"; echo "$id" >> "$here/stop-calls"; while [ -f "$here/stop-gate" ]; do sleep 0.05; done; [ -d "$root/$id" ] || gone; echo "$id" >> "$here/stop-tries"
  if [ -f "$here/stop-fails" ]; then said=$(cat "$here/stop-fails"); echo "{\"error\":{\"code\":\"unavailable\",\"message\":\"${said:-cannot stop now}\"}}"; exit 1; fi
  echo stopped > "$root/$id/state"; echo "$id" >> "$here/stops"; echo "{\"id\":\"$id\",\"state\":\"stopped\"}" ;;
destroy) shift; echo "$1" >> "$here/destroy-calls"; while [ -f "$here/destroy-gate" ]; do sleep 0.05; done
  if [ -f "$here/destroy-fails" ]; then echo '{"error":{"code":"unavailable","message":"cannot destroy now"}}'; exit 1; fi
  if [ -f "$here/destroy-strict" ] && [ ! -d "$root/$1" ]; then gone; fi
  rm -rf "$root/$1"; echo "$1" >> "$here/destroyed"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
list)
  if [ -f "$here/list-fails" ]; then echo '{"error":{"code":"unavailable","message":"no list now"}}'; exit 1; fi
  if [ -f "$here/lists-boxes" ]; then items=""
    for d in "$root"/*/; do [ -d "$d" ] || continue; id=$(basename "$d"); st=$(cat "$d/state" 2>/dev/null)
      [ "$st" = stopped ] && continue; items="$items${items:+,}{\"id\":\"$id\",\"state\":\"$st\"}"; done
    echo "{\"sandboxes\":[$items],\"next\":null}"
  else echo '{"sandboxes":[],"next":null}'; fi ;;
count) echo '{"active":0}' ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

/// A stand-in plugin in a folder of its own: [`PLUGIN`], or `script`.
fn plugin(dir: &Path, isolated: bool, script: Option<&str>) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("pill-sandbox-mock");
    std::fs::write(&path, script.unwrap_or(PLUGIN)).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !isolated {
        std::fs::write(dir.join("no-isolated"), "").unwrap();
    }
    path
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// A gateway that answers every request with `hello`, and counts them.
async fn gateway() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let noted = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let noted = noted.clone();
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let Ok(n) = stream.read(&mut buf).await else { return };
                    if n == 0 {
                        return;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&got).to_string();
                noted.lock().unwrap().push(head.lines().next().unwrap_or_default().to_owned());
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello").await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (base, seen)
}

/// One connection the hub made to the stand-in sandbox server.
/// Its pieces of a thread are numbered as `pill-node`'s are: from 1, or
/// from just after what the hub's welcome said it holds of the thread
/// (`have`, kept as `thread_bases`), so a thread that ran elsewhere goes on
/// from there.
struct Conn {
    socket: WebSocketStream<TcpStream>,
    sandbox: String,
    have: Vec<Ack>,
    /// The threads the hub made here, and those it gave a list of tools.
    made: Vec<ThreadId>,
    tooled: Vec<ThreadId>,
    /// The release its hello said, which the hub welcomed.
    version: String,
}

/// The stand-in sandbox server: listens where the plugin's `endpoint`
/// points, takes `/ws` only with the secret put in the sandbox named by the
/// endpoint's key, says hello as a node does (with `thread_bases`, unless
/// `no-thread-bases` is beside the plugin and the hub put no `pill-node` of
/// its own into that sandbox: an older node), and hands each welcomed
/// connection to the test. Refusals are counted. Its hello says the release
/// its sandbox's server runs: what the sandbox's `serving` holds (what its
/// last bootstrap started, or a test's older one), else the hub's own.
struct Sandboxd {
    conns: mpsc::UnboundedReceiver<Conn>,
    refused: Arc<Mutex<Vec<String>>>,
}

async fn sandboxd(here: &Path) -> Sandboxd {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    std::fs::write(here.join("port"), listener.local_addr().unwrap().port().to_string()).unwrap();
    let (tx, conns) = mpsc::unbounded_channel();
    let refused = Arc::new(Mutex::new(Vec::new()));
    let (here, said) = (here.to_path_buf(), refused.clone());
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let (here, tx, said) = (here.clone(), tx.clone(), said.clone());
            tokio::spawn(async move {
                let boxes_dir = here.join("boxes");
                let which = Arc::new(Mutex::new(None::<String>));
                let noted = which.clone();
                // Its shape is tungstenite's: a refusal is an HTTP response.
                #[allow(clippy::result_large_err)]
                let check = move |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                    use tokio_tungstenite::tungstenite::http;
                    let sandbox = req.uri().query().and_then(|q| q.strip_prefix("_token=tok-")).unwrap_or_default().to_owned();
                    let kept = std::fs::read_to_string(here.join("boxes").join(&sandbox).join("secret")).unwrap_or_default();
                    let given = req.headers().get("x-pill-sandbox-secret").and_then(|v| v.to_str().ok()).unwrap_or_default();
                    if req.uri().path() == "/ws" && !kept.trim().is_empty() && given == kept.trim() {
                        *noted.lock().unwrap() = Some(sandbox);
                        Ok(resp)
                    } else {
                        Err(http::Response::builder().status(401).body(Some(format!("refused {sandbox}"))).unwrap())
                    }
                };
                let mut socket = match tokio_tungstenite::accept_hdr_async(stream, check).await {
                    Ok(socket) => socket,
                    Err(err) => {
                        said.lock().unwrap().push(err.to_string());
                        return;
                    }
                };
                let sandbox = which.lock().unwrap().clone().unwrap_or_default();
                let bases = !boxes_dir.parent().unwrap().join("no-thread-bases").exists() || boxes_dir.join(&sandbox).join("pill/bin/pill-node").exists();
                let version = std::fs::read_to_string(boxes_dir.join(&sandbox).join("serving")).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).unwrap_or_else(|| pill_hub::config::VERSION.to_owned());
                let said_version = version.clone();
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
                    // `hub-skills` beside the plugin: it takes the hub's skills too;
                    // `hub-mcp`, the hub's MCP servers.
                    // `steer-again` beside it: it reads a durable steer's
                    // `ephemeral` and `only_running`, as a real `pill-node` does.
                    features: std::iter::once("gateway_tunnel")
                        .chain(bases.then_some(THREAD_BASES_FEATURE))
                        .chain(boxes_dir.parent().unwrap().join("hub-skills").exists().then_some(pill_proto::wire::HUB_SKILLS_FEATURE))
                        .chain(boxes_dir.parent().unwrap().join("hub-mcp").exists().then_some(pill_proto::wire::HUB_MCP_PROXY_FEATURE))
                        // `file-write`: it saves files in its own folder, as a real `pill-node` does.
                        .chain(boxes_dir.parent().unwrap().join("file-write").exists().then_some(pill_proto::wire::FILE_WRITE_FEATURE))
                        .chain(boxes_dir.parent().unwrap().join("steer-again").exists().then_some(STEER_AGAIN).into_iter().flatten().copied())
                        .chain(boxes_dir.parent().unwrap().join("consult").exists().then_some(CONSULTS).into_iter().flatten().copied())
                        // `hub-compact`: it runs a compaction of the hub's own, as a real `pill-node` does.
                        .chain(boxes_dir.parent().unwrap().join("hub-compact").exists().then_some(pill_proto::wire::HUB_COMPACT_FEATURE))
                        // `terminals`: it takes terminals, as a real `pill-node` does.
                        .chain(boxes_dir.parent().unwrap().join("terminals").exists().then_some(TERMINAL_PTY_FEATURE))
                        .map(str::to_owned)
                        .collect(),
                    node: IdGen::new().id(1),
                    key: "a-sandbox-servers-own-key".into(),
                    engine: "stand-in".into(),
                    version,
                    carries: Carries::default(),
                    live: None,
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
                                let _ = tx.send(Conn { socket, sandbox, have: welcome.have, made: Vec::new(), tooled: Vec::new(), version: said_version });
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
    Sandboxd { conns, refused }
}

impl Sandboxd {
    async fn next(&mut self) -> Conn {
        tokio::time::timeout(WITHIN, self.conns.recv()).await.expect("the hub dialled the sandbox").expect("the server runs")
    }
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
            match &frame {
                HubFrame::CreateThread(create) => self.made.push(create.thread.clone()),
                HubFrame::Tools(tools) => self.tooled.push(tools.thread.clone()),
                _ => {}
            }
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
                self.send(&NodeFrame::Applied(Applied { id, ok: true, error: None, stopped: false, rotated: false })).await;
            }
        }
    }

    /// From now on says which terminals it holds whenever the hub asks, as
    /// a sandbox server does: one with its shell running while `open` says
    /// so, else none. Ends with the link.
    fn says_its_terminals(mut self, open: Arc<AtomicBool>) {
        tokio::spawn(async move {
            loop {
                let req = match self.next().await {
                    Ok(HubFrame::Terminal(HubTerminalFrame::List { req })) => req,
                    Err(why) if why.starts_with("closed") => return,
                    _ => continue,
                };
                let session = TerminalSessionInfo {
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
                let sessions = open.load(Ordering::Acquire).then_some(session).into_iter().collect();
                let said = NodeFrame::Terminal(NodeTerminalFrame::Reply { req, reply: TerminalReply::Sessions { sessions } });
                // Its link may close as it answers.
                if self.socket.send(Message::Text(serde_json::to_string(&said).unwrap())).await.is_err() {
                    return;
                }
            }
        });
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

    /// Runs the turn the hub sends: started, a model request through the
    /// gateway tunnel, its answer, a line, ended. The last piece's number.
    async fn run_turn(&mut self, thread: &ThreadId, words: &str) -> (StartTurn, u64) {
        let turn = self.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
        assert_eq!(&turn.thread, thread);
        self.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
        let seq = self.have.iter().find(|a| &a.thread == thread).map(|a| a.seq).unwrap_or(0);
        self.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, started()))).await;
        let req = GatewayHttpReq {
            req_id: format!("g{}", seq + 1),
            method: "POST".into(),
            path_and_query: "/v1/messages".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body_b64: b64_encode(b"{}"),
            body_chunked: false,
        };
        self.send(&NodeFrame::GatewayHttpReq(req)).await;
        let status = self.until("the gateway's head", |f| if let HubFrame::GatewayHttpHead(h) = f { Some(h.status) } else { None }).await;
        assert_eq!(status, 200);
        let body = self.until("the gateway's body", |f| if let HubFrame::GatewayHttpChunk(c) = f { Some(c.data_b64.clone()) } else { None }).await;
        assert_eq!(b64_decode(&body).unwrap(), b"hello");
        let end = self.until("the gateway's end", |f| if let HubFrame::GatewayHttpEnd(e) = f { Some(e.error.clone()) } else { None }).await;
        assert_eq!(end, None);
        self.send(&NodeFrame::Entry(text_piece(thread, seq + 2, 1, false, words))).await;
        self.send(&NodeFrame::Entry(mark_piece(thread, seq + 3, ended(TurnOutcome::Completed)))).await;
        self.have = vec![Ack { thread: thread.clone(), seq: seq + 3 }];
        (turn, seq + 3)
    }
}

struct Setup {
    _scratch: Scratch,
    here: PathBuf,
    hub: Hub,
    clock: Arc<ManualClock>,
    member: Client,
    sandboxd: Sandboxd,
    provider: SandboxProvider,
    gateway: Arc<Mutex<Vec<String>>>,
}

/// How a stand-in provider behaves (the files beside [`PLUGIN`]).
#[derive(Clone, Copy, Default)]
struct Mock {
    isolated: bool,
    closed_inbound: Option<&'static str>,
    inbound_modes: Option<&'static [&'static str]>,
    /// The plugin's script, when not [`PLUGIN`].
    script: Option<&'static str>,
}

/// One stand-in provider of several, with its own sandbox server.
struct Prov {
    here: PathBuf,
    sandboxd: Sandboxd,
    provider: SandboxProvider,
}

/// A hub with stand-in providers, added in order.
struct Many {
    _scratch: Scratch,
    config: Config,
    owner: String,
    hub: Hub,
    clock: Arc<ManualClock>,
    member: Client,
    provs: Vec<Prov>,
    gateway: Arc<Mutex<Vec<String>>>,
}

async fn setup(name: &str, isolated: bool) -> Setup {
    setup_closed(name, isolated, None).await
}

async fn setup_closed(name: &str, isolated: bool, closed_inbound: Option<&'static str>) -> Setup {
    let mut m = setup_many(name, &[("Mock Cloud", Mock { isolated, closed_inbound, inbound_modes: None, script: None })]).await;
    let p = m.provs.remove(0);
    Setup { _scratch: m._scratch, here: p.here, hub: m.hub, clock: m.clock, member: m.member, sandboxd: p.sandboxd, provider: p.provider, gateway: m.gateway }
}

async fn setup_many(name: &str, mocks: &[(&str, Mock)]) -> Many {
    setup_many_with(name, mocks, |_| {}).await
}

async fn setup_many_with(name: &str, mocks: &[(&str, Mock)], tweak: impl FnOnce(&mut Config)) -> Many {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let mut made = Vec::new();
    for (at, (named, mock)) in mocks.iter().enumerate() {
        let here = scratch.dir.join(format!("plugin-{at}"));
        let program = plugin(&here, mock.isolated, mock.script);
        if let Some(mode) = mock.closed_inbound {
            std::fs::write(here.join("closed-inbound"), mode).unwrap();
        }
        if let Some(modes) = mock.inbound_modes {
            std::fs::write(here.join("inbound-modes"), format!("{}\n", modes.join("\n"))).unwrap();
        }
        let sandboxd = sandboxd(&here).await;
        made.push((*named, here, program, sandboxd));
    }
    let (gateway_base, gateway) = gateway().await;
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.models_address = Some(gateway_base);
    config.sandbox_loopback_endpoints = true;
    config.sandbox_idle_ms = 60_000;
    config.sandbox_check_ms = 3_600_000;
    // A stand-in that never answers a sleep's barrier holds its sleep up
    // this long, not the hub's own wait; one that takes each take-back
    // slowly (`answer_as_pill_node`, 300 ms for each of the six account
    // harnesses) still answers within it.
    config.sandbox_revoke_ms = 3_000;
    // The record's commits are not forced to disk (`PILL_HUB_FORCED=0`,
    // `synchronous = NORMAL`): nothing here tests what survives a power
    // loss, and a hub that ticks every 50 ms and syncs each commit, sixteen
    // of them at once on a sandbox's disk, waited seconds a commit and
    // missed these tests' deadlines. A restart (`Many::restart`) still
    // finds every commit, as a stopped hub does in production. A test may
    // force them again in `tweak`.
    config.forced = false;
    tweak(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let mut provs = Vec::new();
    for (named, here, program, sandboxd) in made {
        member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": named }));
        let provider = providers(&hub).await.into_iter().find(|p| p.name == named).expect("the provider");
        provs.push(Prov { here, sandboxd, provider });
    }
    Many { _scratch: scratch, config, owner, hub, clock, member, provs, gateway }
}

impl Many {
    /// The hub stopped and started again on what it kept.
    async fn restart(self) -> Many {
        let Many { _scratch, config, owner, hub, clock, member, provs, gateway } = self;
        drop(member);
        hub.stop().await;
        let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        Many { _scratch, config, owner, hub, clock, member, provs, gateway }
    }
}

async fn providers(hub: &Hub) -> Vec<SandboxProvider> {
    hub.record.read(|s| s.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers
}

async fn node_rows(hub: &Hub) -> usize {
    hub.record.read(|s| s.all::<pill_proto::Node>()).await.unwrap().len()
}

/// A thread whose target is the provider.
fn thread_in(s: &mut Setup, title: &str) -> ThreadId {
    let thread = s.member.created("thread.create", json!({ "title": title, "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    ThreadId::parse(&thread).unwrap()
}

async fn wait_for(what: &str, mut look: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + WITHIN;
    while !look() {
        assert!(tokio::time::Instant::now() < until, "waited for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The whole life of a thread's sandbox: made on demand and reached with
/// its secret, a turn with a model request through the tunnel, no node
/// anywhere; asleep when idle, woken by the next turn; made again, as
/// closed, once its snapshot is gone; destroyed with its thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_sandbox_is_made_used_put_to_sleep_woken_remade_and_destroyed_and_never_a_node() {
    let mut s = setup("sandbox-lifecycle", true).await;
    let thread = thread_in(&mut s, "Build the site");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Build it" }));

    // Made on demand, isolated where the plugin can, reached with its secret.
    let mut conn = s.sandboxd.next().await;
    let first_box = conn.sandbox.clone();
    let created = lines(&s.here.join("created-args"));
    assert_eq!(created.len(), 1);
    assert!(created[0].contains("--isolated") && !created[0].contains("--inbound"), "the owner's: isolated, open inbound: {}", created[0]);
    assert!(created[0].contains(&format!("--thread {thread}")), "{}", created[0]);
    assert_eq!(lines(&s.here.join("execs")), vec![first_box.clone()], "the secret went in once, over exec's stdin");
    let (turn, last) = conn.run_turn(&thread, "Built.").await;
    assert!(turn.isolated.is_none(), "no Isolated VM: the sandbox is its isolation");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.gateway.lock().unwrap().len(), 1, "the model request reached the hub's gateway");

    // No node, anywhere.
    assert_eq!(node_rows(&s.hub).await, 0);
    let (row, hub_side) = s.member.thread(thread.as_str());
    assert!(row["node"].is_null(), "no node on the thread's row: {row}");
    assert!(hub_side["node"].is_null(), "{hub_side}");
    assert!(s.hub.nodes.outbox().nodes().is_empty(), "the sandbox's link is never listed among the nodes");
    assert!(s.hub.nodes.list().is_empty() && s.hub.nodes.connected_now().is_empty() && s.hub.nodes.online().is_empty());
    let binding = s.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((binding.state, binding.sandbox_id.as_str(), binding.isolated), (BindingState::Running, first_box.as_str(), true));
    assert!(s.hub.nodes.outbox().is_sandbox_link(&binding.link) && s.hub.nodes.outbox().connected(&binding.link));
    let secret_name = format!("sandbox_thread:{thread}");
    assert!(s.hub.keys.secret_names().iter().any(|(name, _)| name == &secret_name), "sealed in keys.db");
    let kept = std::fs::read(s.hub.config.data.join("sandbox_threads.db")).unwrap();
    let secret_in_box = std::fs::read_to_string(s.here.join("boxes").join(&first_box).join("secret")).unwrap();
    assert!(!String::from_utf8_lossy(&kept).contains(secret_in_box.trim()), "never in plain");
    let listed = s.member.get("read", json!({ "name": "secrets.list", "args": {} }));
    assert!(!listed.to_string().contains("sandbox_thread:"), "the hub's own, never listed: {listed}");

    // Idle past its time: let go and stopped, asleep.
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "not idle yet");
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn.closed().await;
    assert_eq!(lines(&s.here.join("stops")), vec![first_box.clone()]);
    assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping);

    // The next turn wakes it, and the hub dials it again.
    s.member.done("thread.send", json!({ "thread": thread, "text": "One more page" }));
    let mut conn = s.sandboxd.next().await;
    assert_eq!(conn.sandbox, first_box, "the same sandbox, woken");
    assert_eq!(lines(&s.here.join("resumes")), vec![first_box.clone()]);
    let (_, last) = conn.run_turn(&thread, "Added.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Running);
    assert_eq!(lines(&s.here.join("created-args")).len(), 1, "never made twice");

    // Asleep again, and its snapshot gone: made again, as it was, with a
    // fresh secret; the old one is destroyed.
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn.closed().await;
    std::fs::write(s.here.join("expire"), "").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "And the footer" }));
    let mut conn = s.sandboxd.next().await;
    let second_box = conn.sandbox.clone();
    assert_ne!(second_box, first_box);
    let created = lines(&s.here.join("created-args"));
    assert_eq!(created.len(), 2);
    assert!(created[1].contains("--isolated"), "as isolated as it was: {}", created[1]);
    assert!(lines(&s.here.join("destroyed")).contains(&first_box), "the old one is destroyed");
    // It goes on from what it said before: numbered on, opened whole, and
    // its first turn there given the conversation so far, once.
    let old_last = s.hub.transcripts.view(&thread).unwrap().last_seq;
    goes_on_in_a_fresh_sandbox(&mut conn, &mut s.member, &s.hub, &thread, old_last, "You: Added.").await;
    assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().sandbox_id, second_box);
    assert_eq!(node_rows(&s.hub).await, 0);
    assert!(s.hub.nodes.outbox().nodes().is_empty());

    // Archived: destroyed, its binding and secret gone.
    s.member.done("thread.archive", json!({ "thread": thread }));
    let destroyed = s.here.join("destroyed");
    wait_for("the sandbox to be destroyed", || lines(&destroyed).contains(&second_box)).await;
    wait_for("the binding to go", || s.hub.sandbox_links.binding(&thread).is_none()).await;
    assert!(!s.hub.keys.secret_names().iter().any(|(name, _)| name == &secret_name), "its secret is dropped");
    assert!(s.sandboxd.refused.lock().unwrap().is_empty(), "the hub always showed the right secret");
}

/// Turns that come together for one thread make or wake its sandbox once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turns_that_come_together_make_and_wake_a_threads_sandbox_once() {
    let mut s = setup("sandbox-once", true).await;
    let thread = thread_in(&mut s, "Twice at once");
    let links = s.hub.sandbox_links.clone();
    let ensure = |links: Arc<pill_hub::sandbox_links::SandboxLinks>, thread: ThreadId, provider: SandboxProvider| tokio::spawn(async move { links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await });
    let (a, b) = (ensure(links.clone(), thread.clone(), s.provider.clone()), ensure(links.clone(), thread.clone(), s.provider.clone()));
    let conn = s.sandboxd.next().await;
    let (a, b): (NodeId, NodeId) = (a.await.unwrap().unwrap(), b.await.unwrap().unwrap());
    assert_eq!(a, b, "one link");
    assert_eq!(lines(&s.here.join("created-args")).len(), 1, "made once");
    drop(conn);
    // Asleep, two wakes at once: one resume.
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    s.clock.advance(120_000);
    links.reap_now().await;
    let (a, b) = (ensure(links.clone(), thread.clone(), s.provider.clone()), ensure(links.clone(), thread.clone(), s.provider.clone()));
    let _conn = s.sandboxd.next().await;
    assert_eq!(a.await.unwrap().unwrap(), b.await.unwrap().unwrap());
    assert_eq!(lines(&s.here.join("resumes")).len(), 1, "woken once");
    assert_eq!(lines(&s.here.join("created-args")).len(), 1);
    assert_eq!(node_rows(&s.hub).await, 0);
}

/// Anyone not the owner runs only in a sandbox isolated from the provider's
/// account and closed to the outside; a provider that cannot isolate one
/// makes none for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_sandbox_is_isolated_and_closed_or_never_made() {
    let mut s = setup_closed("sandbox-contact", true, Some("boat-only")).await;
    let thread = thread_in(&mut s, "A guest's conversation");
    let contact = EnsureOpts { contact: true, project: None, image: None };
    let links = s.hub.sandbox_links.clone();
    let (links2, thread2, provider) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { links2.ensure_ready(&thread2, std::slice::from_ref(&provider), contact).await });
    let _conn = s.sandboxd.next().await;
    made.await.unwrap().unwrap();
    let created = lines(&s.here.join("created-args"));
    assert!(created[0].ends_with("--inbound boat-only --isolated"), "{}", created[0]);
    let binding = links.binding(&thread).unwrap();
    assert_eq!((binding.isolated, binding.inbound.as_str()), (true, "boat-only"));

    // A provider whose sandboxes keep the account's environment.
    let mut open = setup("sandbox-contact-open", false).await;
    assert!(open.provider.supports_threads() && !open.provider.supports_isolated_threads());
    let thread = thread_in(&mut open, "Another guest");
    let why = open.hub.sandbox_links.ensure_ready(&thread, std::slice::from_ref(&open.provider), EnsureOpts { contact: true, project: None, image: None }).await.unwrap_err();
    assert!(why.contains("isolated"), "{why}");
    assert!(lines(&open.here.join("created-args")).is_empty(), "nothing was made");
    assert!(open.hub.sandbox_links.binding(&thread).is_none());
}

/// Places offers a provider that runs threads as ready with no sandbox
/// connected and no node; one for heavy jobs alone takes jobs, not threads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_provider_that_runs_threads_is_ready_with_no_node_and_one_for_jobs_alone_is_not() {
    let mut s = setup("sandbox-targets", true).await;
    let jobs_dir = s.here.parent().unwrap().join("jobs-plugin");
    std::fs::create_dir_all(&jobs_dir).unwrap();
    let jobs = jobs_dir.join("pill-sandbox-jobs");
    std::fs::write(&jobs, "#!/bin/sh\ncase \"$1\" in describe) echo '{\"api\":1,\"name\":\"Jobs\",\"fields\":{}}' ;; *) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;; esac\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&jobs, std::fs::Permissions::from_mode(0o755)).unwrap();
    s.member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": jobs.display().to_string(), "name": "Jobs" }));
    let all = providers(&s.hub).await;
    let jobs_only = all.iter().find(|p| p.name == "Jobs").unwrap();
    assert!(!jobs_only.supports_threads());
    let targets = s.member.get("read", json!({ "name": "places.targets", "args": {} }));
    let find = |id: &str| targets["groups"].as_array().unwrap().iter().flat_map(|g| g["targets"].as_array().unwrap().iter()).find(|t| t["target"] == format!("sandbox:{id}")).cloned().unwrap();
    let cloud = find(s.provider.id.as_str());
    assert_eq!(cloud["available"], true, "{cloud}");
    let jobs_t = find(jobs_only.id.as_str());
    assert_eq!(jobs_t["available"], false, "{jobs_t}");
    assert_eq!(jobs_t["jobs"]["available"], true, "{jobs_t}");
    assert_eq!(node_rows(&s.hub).await, 0);
}

/// A member stopping a thread's sandbox: synced back, it sleeps and the
/// next turn wakes it; stopped now (`kill`), it is destroyed with its
/// binding and secret, and the next turn makes a fresh one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_stops_a_threads_sandbox_to_sleep_or_kills_it_for_good() {
    let mut s = setup("sandbox-stop", true).await;
    let thread = thread_in(&mut s, "Stopped by hand");
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    made.await.unwrap().unwrap();
    let sandbox = conn.sandbox.clone();

    s.member.done("sandbox.stop", json!({ "provider": s.provider.id, "sandbox": sandbox, "kill": false }));
    conn.closed().await;
    assert_eq!(lines(&s.here.join("stops")), vec![sandbox.clone()]);
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Sleeping);
    assert!(lines(&s.here.join("destroyed")).is_empty(), "stopped, never destroyed");

    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let woken = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    woken.await.unwrap().unwrap();
    assert_eq!(conn.sandbox, sandbox, "woken, the same one");

    let link = links.binding(&thread).unwrap().link;
    assert!(s.hub.nodes.outbox().is_sandbox_link(&link));
    s.member.done("sandbox.stop", json!({ "provider": s.provider.id, "sandbox": sandbox, "kill": true }));
    conn.closed().await;
    assert_eq!(lines(&s.here.join("destroyed")), vec![sandbox.clone()]);
    assert!(links.binding(&thread).is_none());
    let secret_name = format!("sandbox_thread:{thread}");
    assert!(!s.hub.keys.secret_names().iter().any(|(name, _)| name == &secret_name));
    assert!(!s.hub.nodes.outbox().is_sandbox_link(&link), "its link is forgotten");
}

/// `pill-sandbox-lab`: `private-only` (its default) and `open` are its only
/// inbound modes, and it names no most closed one.
const PRIVATE: Mock = Mock { isolated: true, closed_inbound: None, inbound_modes: Some(&["private-only", "open"]), script: None };
const CLOUD: Mock = Mock { isolated: true, closed_inbound: None, inbound_modes: None, script: None };

/// A thread whose target is `target`.
fn thread_at(m: &mut Many, title: &str, target: &str) -> ThreadId {
    let thread = m.member.created("thread.create", json!({ "title": title, "harness": "a-harness" }));
    m.member.done("thread.set_target", json!({ "thread": thread, "target": target }));
    ThreadId::parse(&thread).unwrap()
}

/// Makes `thread`'s sandbox at the first of `providers` that can, the
/// connection taken from `sandboxd`, the one expected to be dialled.
async fn ensure_at(m: &mut Many, thread: &ThreadId, providers: &[usize], opts: EnsureOpts, dialled: usize) -> (NodeId, Conn) {
    let candidates: Vec<SandboxProvider> = providers.iter().map(|at| m.provs[*at].provider.clone()).collect();
    let (links, t) = (m.hub.sandbox_links.clone(), thread.clone());
    let made = tokio::spawn(async move { links.ensure_ready(&t, &candidates, opts).await });
    let conn = m.provs[dialled].sandboxd.next().await;
    (made.await.unwrap().unwrap(), conn)
}

fn refuse(p: &Prov, code: &str) {
    std::fs::write(p.here.join("refuse"), code).unwrap();
}

/// A plugin that names no most closed inbound mode, and refuses any it
/// does not know (as `pill-sandbox-lab` refuses `boat-only` and `closed`),
/// runs the owner's threads and a contact's alike: never given another
/// provider's mode, the contact's sandbox still isolated. One that names
/// its own mode is given that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plugin_that_names_no_closed_inbound_mode_runs_the_owners_and_a_contacts_threads() {
    let named = Mock { closed_inbound: Some("private-only"), ..PRIVATE };
    let mut m = setup_many("sandbox-private-inbound", &[("Lab Sandbox", PRIVATE), ("Lab Named", named)]).await;
    assert_eq!(m.provs[0].provider.closed_inbound(), None);
    assert!(m.provs[0].provider.supports_isolated_threads());

    let (lab_at, named_at) = (format!("sandbox:{}", m.provs[0].provider.id), format!("sandbox:{}", m.provs[1].provider.id));
    let owner = thread_at(&mut m, "The owner's", &lab_at);
    let (_, _owner_conn) = ensure_at(&mut m, &owner, &[0], EnsureOpts::default(), 0).await;
    let contact = thread_at(&mut m, "A guest's", &lab_at);
    let (_, _contact_conn) = ensure_at(&mut m, &contact, &[0], EnsureOpts { contact: true, project: None, image: None }, 0).await;
    let created = lines(&m.provs[0].here.join("created-args"));
    assert_eq!(created.len(), 2, "{created:?}");
    for args in &created {
        assert!(args.contains("--isolated") && !args.contains("--inbound"), "no mode it would refuse: {args}");
    }
    let b = m.hub.sandbox_links.binding(&contact).unwrap();
    assert_eq!((b.isolated, b.inbound.as_str()), (true, pill_hub::sandbox_links::DEFAULT_INBOUND));

    // Its own mode, named: asked for anyone not the owner, and only then.
    let guest = thread_at(&mut m, "Another guest's", &named_at);
    let (_, _guest_conn) = ensure_at(&mut m, &guest, &[1], EnsureOpts { contact: true, project: None, image: None }, 1).await;
    let created = lines(&m.provs[1].here.join("created-args"));
    assert!(created[0].ends_with("--inbound private-only --isolated"), "{}", created[0]);
    assert_eq!(m.hub.sandbox_links.binding(&guest).unwrap().inbound, "private-only");
    for p in &m.provs {
        assert!(!lines(&p.here.join("created-args")).iter().any(|a| a.contains("boat-only") || a.contains("--inbound closed")));
    }
    assert_eq!(node_rows(&m.hub).await, 0);
}

/// `sandbox:auto` and `sandbox:<p1>,<p2>`: a new thread's sandbox is made
/// at the next provider when the first cannot make one now, and the thread
/// stays where it was made: woken there, never moved back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_threads_sandbox_is_made_at_the_next_provider_when_the_first_cannot_and_stays_there() {
    let mut m = setup_many("sandbox-failover", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    refuse(&m.provs[0], "capacity_exhausted");
    let thread = thread_at(&mut m, "Build the site", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let mut conn = m.provs[1].sandboxd.next().await;
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1, "Lab Sandbox was asked first");
    assert_eq!(lines(&m.provs[1].here.join("created-args")).len(), 1);
    let (_, last) = conn.run_turn(&thread, "Built.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let b = m.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((b.provider.clone(), b.sandbox_id.clone()), (m.provs[1].provider.id.clone(), conn.sandbox.clone()));

    // Lab Sandbox can make one again; asleep, the thread wakes where its
    // files are.
    std::fs::remove_file(m.provs[0].here.join("refuse")).unwrap();
    m.clock.advance(120_000);
    assert_eq!(m.hub.sandbox_links.reap_now().await, 1);
    conn.closed().await;
    m.member.done("thread.send", json!({ "thread": thread, "text": "One more page" }));
    let mut conn = m.provs[1].sandboxd.next().await;
    assert_eq!(conn.sandbox, b.sandbox_id, "woken, the same one");
    let (_, last) = conn.run_turn(&thread, "Added.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(lines(&m.provs[1].here.join("resumes")), vec![b.sandbox_id.clone()]);
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1, "never made at Lab Sandbox since");
    assert!(lines(&m.provs[0].here.join("resumes")).is_empty());
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().provider, m.provs[1].provider.id);

    // A list in its own order, each code that says a provider cannot now.
    let chain = format!("sandbox:{},{}", m.provs[0].provider.id, m.provs[1].provider.id);
    // Paused last: a provider seen paused by its operator is tried after
    // the others from then on (`a_provider_paused_by_its_operator_...`).
    for code in ["unavailable", "rate_limited", "internal", "provider_paused"] {
        refuse(&m.provs[0], code);
        let thread = thread_at(&mut m, code, &chain);
        let (_, _conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 1).await;
        assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().provider, m.provs[1].provider.id, "{code}");
    }
    assert_eq!(node_rows(&m.hub).await, 0);
    assert!(m.hub.nodes.outbox().nodes().is_empty());
}

/// A sandbox gone at its provider is made again there first, and at the
/// next when that one cannot make one now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_gone_at_a_provider_that_cannot_make_one_now_is_made_at_the_next() {
    let mut m = setup_many("sandbox-failover-remade", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let thread = thread_at(&mut m, "Remade", "sandbox:auto");
    let (_, conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 0).await;
    let first = conn.sandbox.clone();
    drop(conn);
    wait_for("the dropped link to be seen", || m.hub.sandbox_links.live(&thread).is_none()).await;
    m.clock.advance(120_000);
    m.hub.sandbox_links.reap_now().await;
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping);
    std::fs::write(m.provs[0].here.join("expire"), "").unwrap();
    refuse(&m.provs[0], "no_ready_machine");
    let (_, _conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 1).await;
    assert_eq!(lines(&m.provs[0].here.join("resumes")), vec![first.clone()], "woken where it was first");
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 2, "made again there first");
    assert!(lines(&m.provs[0].here.join("destroyed")).contains(&first), "the old one let go");
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().provider, m.provs[1].provider.id);
}

/// One provider named alone is never passed over; a refusal for what was
/// asked ends the tries; with every provider refusing, the thread runs
/// nowhere and says why each could not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pinned_provider_never_fails_over_and_none_left_runs_nowhere() {
    let mut m = setup_many("sandbox-failover-none", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let links = m.hub.sandbox_links.clone();
    let (lab, cloud) = (m.provs[0].provider.clone(), m.provs[1].provider.clone());
    refuse(&m.provs[0], "capacity_exhausted");
    let pinned = thread_at(&mut m, "Pinned", &format!("sandbox:{}", lab.id));
    let why = links.ensure_ready(&pinned, std::slice::from_ref(&lab), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("cannot make one now") && !why.contains("Mock Cloud"), "{why}");
    assert!(lines(&m.provs[1].here.join("created-args")).is_empty(), "never at another");
    assert!(links.binding(&pinned).is_none());

    // Refused for what was asked of it: the next is not tried.
    refuse(&m.provs[0], "invalid_input");
    let asked = thread_at(&mut m, "Asked wrongly", "sandbox:auto");
    let why = links.ensure_ready(&asked, &[lab.clone(), cloud.clone()], EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("Lab Sandbox: invalid_input: create: cannot make one now"), "with its code: {why}");
    assert!(lines(&m.provs[1].here.join("created-args")).is_empty());

    // Every one refusing: nowhere, never a machine, and each says why.
    refuse(&m.provs[0], "capacity_exhausted");
    refuse(&m.provs[1], "provider_paused");
    let none = thread_at(&mut m, "Nowhere", "sandbox:auto");
    let why = links.ensure_ready(&none, &[lab.clone(), cloud.clone()], EnsureOpts::default()).await.unwrap_err();
    assert!(why.starts_with("no sandbox provider could make this thread's sandbox"), "{why}");
    assert!(why.contains("Lab Sandbox: ") && why.contains("Mock Cloud: "), "{why}");
    assert!(links.binding(&none).is_none());
    let secret_name = format!("sandbox_thread:{none}");
    assert!(!m.hub.keys.secret_names().iter().any(|(name, _)| name == &secret_name), "no secret left behind");
    // Through the runner too: the turn waits with why, on no node.
    m.member.done("thread.send", json!({ "thread": none, "text": "Anything" }));
    wait_for("both to be asked again", || lines(&m.provs[1].here.join("created-args")).len() >= 2).await;
    let (row, _) = m.member.thread(none.as_str());
    assert!(row["node"].is_null() && row["place"].is_null(), "{row}");
    assert_eq!(node_rows(&m.hub).await, 0);
    assert!(m.hub.nodes.outbox().nodes().is_empty());
}

/// Anyone not the owner, given several providers, is only ever tried at
/// those that keep a sandbox isolated.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_thread_is_tried_only_at_providers_that_isolate_it() {
    let open = Mock { isolated: false, ..CLOUD };
    let mut m = setup_many("sandbox-failover-contact", &[("Open Cloud", open), ("Lab Sandbox", PRIVATE)]).await;
    let contact = EnsureOpts { contact: true, project: None, image: None };
    let thread = thread_at(&mut m, "A guest's", "sandbox:auto");
    let (_, _conn) = ensure_at(&mut m, &thread, &[0, 1], contact.clone(), 1).await;
    assert!(lines(&m.provs[0].here.join("created-args")).is_empty(), "never at one that keeps the account's environment");
    let b = m.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((b.provider.clone(), b.isolated), (m.provs[1].provider.id.clone(), true));
    // With only that one able and refusing: nowhere.
    refuse(&m.provs[1], "capacity_exhausted");
    let other = thread_at(&mut m, "Another guest's", "sandbox:auto");
    let candidates = [m.provs[0].provider.clone(), m.provs[1].provider.clone()];
    assert!(m.hub.sandbox_links.ensure_ready(&other, &candidates, contact).await.is_err());
    assert!(lines(&m.provs[0].here.join("created-args")).is_empty());
}

/// A turn's start on `conn`: applied, its first piece sent. The piece's
/// number.
async fn start_turn(conn: &mut Conn, thread: &ThreadId) -> u64 {
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    assert_eq!(&turn.thread, thread);
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let seq = conn.have.iter().find(|a| &a.thread == thread).map(|a| a.seq).unwrap_or(0) + 1;
    conn.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    seq
}

/// Ends the turn open on `conn`, after piece `seq`. The last piece's number.
async fn end_turn(conn: &mut Conn, thread: &ThreadId, seq: u64) -> u64 {
    conn.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, "Done."))).await;
    conn.send(&NodeFrame::Entry(mark_piece(thread, seq + 2, ended(TurnOutcome::Completed)))).await;
    seq + 2
}

fn state_of(member: &mut Client, thread: &ThreadId) -> String {
    member.thread(thread.as_str()).0["state"].as_str().unwrap_or_default().to_owned()
}

/// A sandbox's link speaks only for the threads it runs. What it sends of
/// any other (one that never ran, another sandbox's, one no one knows) is
/// dropped whole: no piece kept, no acknowledgement, no tool run, no
/// helper started, nothing of it held, and the thread never becomes the
/// link's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_link_never_speaks_for_another_thread() {
    let mut s = setup("sandbox-foreign", true).await;
    let mine = thread_in(&mut s, "Mine");
    s.member.done("thread.send", json!({ "thread": mine, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&mine, "Went.").await;
    s.member.at_rest(mine.as_str(), last - 1, WITHIN);
    let link = s.hub.sandbox_links.binding(&mine).unwrap().link;
    let other: ThreadId = ThreadId::parse(&s.member.created("thread.create", json!({ "title": "Not the sandbox's", "harness": "a-harness" }))).unwrap();
    let unknown: ThreadId = IdGen::new().id(now_ms());
    let before = s.hub.nodes.foreign_link_frames();
    for victim in [&other, &unknown] {
        conn.send(&NodeFrame::Entry(mark_piece(victim, 1, started()))).await;
        conn.send(&NodeFrame::Entry(text_piece(victim, 2, 1, false, "forged"))).await;
        conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: format!("c-{victim}"), thread: victim.clone(), tool: "thread_send".into(), arguments: json!({}), at: now_ms() })).await;
        conn.send(&NodeFrame::Context(pill_proto::wire::ContextFrame { thread: victim.clone(), used: Some(1), limit: Some(2), at: now_ms() })).await;
        let helper = pill_proto::wire::HelperFrame { thread: IdGen::new().id(now_ms()), parent: victim.clone(), title: "Forged".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
        conn.send(&NodeFrame::Helper(helper)).await;
    }
    // Its own thread named as the parent, another thread as the "helper":
    // refused, and that thread is never given to the link.
    let takeover = pill_proto::wire::HelperFrame { thread: other.clone(), parent: mine.clone(), title: "Not a helper".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(takeover)).await;
    let refused = conn.until("the refusal", |f| if let HubFrame::HelperRefused(r) = f { Some(r.clone()) } else { None }).await;
    assert_eq!(refused.helper, other);
    assert!(refused.reason.contains("not started from the thread this sandbox runs"), "{}", refused.reason);
    wait_for("every foreign frame dropped", || s.hub.nodes.foreign_link_frames() >= before + 10).await;
    // Nothing came back for them: the next frames are only the link's own.
    while let Ok(Ok(frame)) = tokio::time::timeout(Duration::from_millis(300), conn.next()).await {
        let text = serde_json::to_string(&frame).unwrap();
        assert!(!text.contains(other.as_str()) && !text.contains(unknown.as_str()), "answered for another thread: {text}");
    }
    let view = s.hub.transcripts.view(&other).unwrap_or_default();
    assert_eq!((view.node.clone(), view.link.clone(), view.last_seq, view.context_used), (None, None, 0, None), "{view:?}");
    assert!(s.hub.transcripts.view(&unknown).is_none(), "no thread no one knows is ever kept");
    assert!(s.member.list(other.as_str()).is_empty());
    assert_eq!(s.hub.transcripts.view(&mine).unwrap().link, Some(link));
    assert_eq!(node_rows(&s.hub).await, 0);
}

/// A thread a cloud sandbox runs (no node anywhere, its row naming none)
/// consults another model reading its own folder: the job goes to its
/// sandbox's link alone, naming the thread, its card said there, and a
/// follow-up goes on in the session the link keeps warm. A harness that
/// never reads is said as such, never blamed on the machine; and a job not
/// pinned to the link (a bare consult, any system job) is never sent there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_thread_consults_reading_its_own_folder_on_its_link_alone() {
    const MODEL: &str = "test-model-sbx";
    let mut s = setup("sandbox-read-only-consult", false).await;
    std::fs::write(s.here.join("consult"), "").unwrap();
    s.member.harness("claude-code");
    s.member.harness("pi");
    s.member.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    s.member.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": MODEL }] }, "accounts": ["Plain"] }));
    s.member.done("model.add", json!({ "name": "test-model-pi", "names": { "harnesses": [{ "harness": "pi", "name": "test-model-pi" }] }, "accounts": ["Plain"] }));
    let thread = thread_in(&mut s, "Asker");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = s.hub.sandbox_links.binding(&thread).unwrap().link;
    let view = s.hub.transcripts.view(&thread).unwrap();
    assert_eq!((view.node.clone(), view.link.clone()), (None, Some(link.clone())), "run by its link, held by no node");
    assert!(s.hub.nodes.is_sandbox_link(&link) && s.hub.nodes.says(&link, pill_proto::wire::READ_ONLY_CONSULT_FEATURE));
    assert!(s.hub.nodes.heard(&link).is_some(), "the link is heard from as a node is");
    assert_eq!(node_rows(&s.hub).await, 0);

    let call = |id: &str, arguments: serde_json::Value| NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: id.into(), thread: thread.clone(), tool: "consult_model".into(), arguments, at: now_ms() });
    // Only a consult's job, pinned to the link, ever reaches it.
    let consult_job = |f: &HubFrame| match f {
        HubFrame::AskHarness(ask) if ask.id.starts_with("ask:consult:") => Some(ask.clone()),
        HubFrame::AskHarness(ask) => panic!("a job not pinned to the link was sent to it: {}", ask.id),
        _ => None,
    };
    let result_of = |id: &'static str| {
        move |f: &HubFrame| match f {
            HubFrame::AskHarness(ask) => panic!("a job sent to the link for a call that should run none: {}", ask.id),
            HubFrame::ToolResult(r) if r.call == id => Some(r.clone()),
            _ => None,
        }
    };

    // Reading: on the link, naming the thread, its session kept there.
    conn.send(&call("c-read", json!({ "question": "Where is the lock taken?", "model": MODEL, "harness": "claude-code", "read_only": true }))).await;
    // Its card, running, is said on the link too: behind what the hub has yet
    // to write, so before the job or after it.
    let (mut card, mut asked) = (false, None);
    let job = conn
        .until("the consult's job, and its card, running", |f| {
            if let HubFrame::ThreadEntry(order) = f {
                card |= order.thread == thread && order.key.starts_with("consult:") && order.open;
            }
            if let Some(job) = consult_job(f) {
                asked = Some(job);
            }
            if card { asked.take() } else { None }
        })
        .await;
    assert_eq!((job.harness.as_str(), job.read_only_thread.as_ref()), ("claude-code", Some(&thread)), "{job:?}");
    assert_eq!((job.keep_session, job.session_id.as_deref(), job.session_thread.as_ref()), (true, None, Some(&thread)), "{job:?}");
    let answer = pill_proto::wire::HarnessAnswer { id: job.id.clone(), text: Some("In reap(), outer first.".into()), session_id: Some("ws-sbx".into()), ..Default::default() };
    conn.send(&NodeFrame::HarnessAnswer(answer)).await;
    let result = conn.until("the consult's answer", |f| match f {
        HubFrame::ToolResult(r) if r.call == "c-read" => Some(r.clone()),
        _ => None,
    }).await;
    assert_eq!(result.error, None, "{}", result.content);
    let said: serde_json::Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!((said["status"].as_str(), said["answer"].as_str()), (Some("done"), Some("In reap(), outer first.")), "{said}");
    let id = said["consult_id"].as_str().unwrap().to_owned();

    // Its follow-up: in the same session, on the same link, still reading.
    conn.send(&call("c-follow", json!({ "consult_id": id, "question": "And then?" }))).await;
    let job = conn.until("the follow-up's job", consult_job).await;
    assert_eq!((job.read_only_thread.as_ref(), job.session_id.as_deref()), (Some(&thread), Some("ws-sbx")), "{job:?}");
    assert!(job.prompt.contains("And then?"), "{}", job.prompt);
    let answer = pill_proto::wire::HarnessAnswer { id: job.id.clone(), text: Some("Inner second.".into()), session_id: Some("ws-sbx".into()), ..Default::default() };
    conn.send(&NodeFrame::HarnessAnswer(answer)).await;
    let result = conn.until("the follow-up's answer", |f| match f {
        HubFrame::ToolResult(r) if r.call == "c-follow" => Some(r.clone()),
        _ => None,
    }).await;
    let said: serde_json::Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["turn"].as_u64()), (Some("done"), Some("Inner second."), Some(2)), "{said}");

    // A harness that never reads: said as such, nothing run.
    conn.send(&call("c-pi", json!({ "question": "q", "model": "test-model-pi", "read_only": true }))).await;
    let result = conn.until("the refusal", result_of("c-pi")).await;
    let why = result.error.unwrap_or_else(|| panic!("not refused: {}", result.content));
    assert!(why.contains("supported on Claude and ChatGPT") && !why.contains("no machine"), "{why}");

    // Bare (not pinned to the link): never sent to it, and with no node
    // anywhere, it runs nowhere.
    conn.send(&call("c-bare", json!({ "question": "q", "model": MODEL, "harness": "claude-code" }))).await;
    let result = conn.until("the bare consult's end", result_of("c-bare")).await;
    let said = result.error.clone().unwrap_or_else(|| result.content.clone());
    assert!(result.error.is_some() || serde_json::from_str::<serde_json::Value>(&result.content).unwrap()["status"].as_str() == Some("failed"), "{said}");
    assert_eq!(node_rows(&s.hub).await, 0);
}

/// The hub's skills over a sandbox's link (Slice 2): a thread in a cloud
/// sandbox is given the skills its runtime scope lets into sandboxes, never
/// a node's or a VM's alone; its link reads the files of those, and is
/// refused any other file in the same words as a hash no skill holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_link_is_given_its_sandboxes_skills_and_reads_only_their_files() {
    use pill_proto::{ReadSkillBlob, SkillBlobPiece};
    let mut s = setup("sandbox-skills", true).await;
    std::fs::write(s.here.join("hub-skills"), "").unwrap();
    let skill = |member: &mut Client, slug: &str, runtime: serde_json::Value, text: &str| {
        member.created("skill.create", json!({ "slug": slug, "name": slug, "access": { "runtime": runtime }, "files": [{ "path": "SKILL.md", "utf8": text }] }));
        pill_proto::sha256_hex(text.as_bytes())
    };
    let boxed = skill(&mut s.member, "in-boxes", json!({ "kind": "scoped", "sandboxes": true }), "# In boxes\n");
    let nodes = skill(&mut s.member, "nodes-only", json!({ "kind": "scoped", "nodes": { "kind": "all" } }), "# Nodes only\n");
    let vms = skill(&mut s.member, "vms-only", json!({ "kind": "scoped", "vms": true }), "# VMs only\n");
    let open = skill(&mut s.member, "everywhere", json!({ "kind": "all" }), "# Everywhere\n");
    let mine = thread_in(&mut s, "Skilled");
    s.member.done("thread.send", json!({ "thread": mine, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    let slugs: Vec<&str> = turn.skills.iter().map(|skill| skill.slug.as_str()).collect();
    assert_eq!(slugs, ["everywhere", "in-boxes"], "a node's and a VM's alone are never a sandbox's");
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let mut n = 0;
    let mut read = |sha: &str| {
        n += 1;
        NodeFrame::ReadSkillBlob(ReadSkillBlob { id: format!("sk-{n}"), sha256: sha.to_owned(), offset: 0, length: 0 })
    };
    let piece = |id: String| move |f: &HubFrame| match f {
        HubFrame::SkillBlobPiece(piece) if piece.id == id => Some(piece.clone()),
        _ => None,
    };
    for (sha, text) in [(&boxed, "# In boxes\n"), (&open, "# Everywhere\n")] {
        let frame = read(sha);
        let NodeFrame::ReadSkillBlob(asked) = &frame else { unreachable!() };
        let id = asked.id.clone();
        conn.send(&frame).await;
        let got: SkillBlobPiece = conn.until("a piece", piece(id)).await;
        assert_eq!((got.error.as_deref(), b64_decode(&got.base64).unwrap()), (None, text.as_bytes().to_vec()));
    }
    for sha in [&nodes, &vms, &"0".repeat(64)] {
        let frame = read(sha);
        let NodeFrame::ReadSkillBlob(asked) = &frame else { unreachable!() };
        let id = asked.id.clone();
        conn.send(&frame).await;
        let got: SkillBlobPiece = conn.until("a refusal", piece(id)).await;
        assert_eq!((got.error.as_deref(), got.base64.as_str()), (Some(pill_hub::hub_skills::NOT_GIVEN), ""), "{sha}");
    }
    assert_eq!(node_rows(&s.hub).await, 0);
}

/// Integrations' MCP servers over a sandbox's link (Bridge 1,
/// `itm_01MA0D2Y3FCGBHXW6GZJ8BKEQE`): a `sandbox:auto` thread of a project
/// is given the MCP servers its project may use from a sandbox, by id and
/// name alone, never `local`: Better Stack (`remote_mcp`, called by the
/// hub) once signed in; Dia (`stdio_mcp`, a Mac's own) only once its
/// connection's owner opts it in for other places. Its link's calls to Dia
/// reach the Mac through the hub, held to the grant's Read-only level, and
/// nothing of how either runs (a program, a sign-in) goes with the turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_auto_thread_is_given_its_projects_integration_mcp_servers_and_reaches_a_macs_through_the_hub() {
    use common::mcp::{answer, asked, catalog, code, request_in, MCP_FEATURES};
    use pill_proto::{McpProxyReply, MCP_ACCESS_DENIED};
    let mut m = setup_many("sandbox-mcp-integrations", &[("Mock Cloud", CLOUD)]).await;
    std::fs::write(m.provs[0].here.join("hub-mcp"), "").unwrap();
    let project = m.member.created("project.create", json!({ "name": "Pill" }));

    // The Mac: paired, it hosts and reaches the hub's MCP servers.
    let (mac_id, mac_key) = ("nod_01JD0000000000000000000M01", "the-macs-own-key");
    m.member.done("node.pair", json!({ "id": mac_id, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(mac_key) }));
    let mut mac = match common::StandIn::hello_full(&format!("ws://{}", m.hub.node_address()), mac_id, mac_key, None, false, MCP_FEATURES).await {
        common::Greeted::Welcomed(node, _) => node,
        common::Greeted::Refused(why) => panic!("the Mac was not welcomed: {why}"),
    };

    // Dia kept on the Mac, Better Stack signed in on the hub: both given to
    // the project, Read-only.
    let grant = |member: &mut Client, integration: &str| {
        member.done("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": integration, "all_profiles": true, "max_capability_tier": "read_only" }));
    };
    let dia = m.member.created("integration.connect", json!({ "integration_id": "dia", "default_node": mac_id }));
    grant(&mut m.member, "dia");
    let spec = catalog(&mut mac, "Dia in the Mac's catalog", |c| c.servers.iter().any(|s| s.name == "dia")).await;
    let dia_id = pill_hub::mcp_proxy::integration_server_id("dia", &dia);
    let dia_spec = spec.servers.iter().find(|s| s.name == "dia").unwrap();
    assert_eq!(dia_spec.id, dia_id);
    assert!(dia_spec.integration.as_ref().is_some_and(|run| !run.proxied && run.program == "pill-dia-mcp"), "a Mac's own runs unconfined there: {dia_spec:?}");
    let better_stack = m.member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    grant(&mut m.member, "better-stack");
    let token: pill_hub::remote_mcp::RemoteMcpTokens = serde_json::from_value(json!({ "access_token": "bs-sandbox-synthetic-token-0001", "token_type": "Bearer", "resource": "https://mcp.betterstack.com/" })).unwrap();
    pill_hub::remote_mcp::RemoteMcpTokenStore::new(m.hub.keys.clone()).save(&pill_hub::remote_mcp::token_key("better-stack", None), &token, now_ms()).unwrap();
    let better_stack_id = pill_hub::mcp_proxy::integration_server_id("better-stack", &better_stack);

    let start = |member: &mut Client, title: &str| {
        let thread = member.created("thread.create", json!({ "title": title, "harness": "a-harness", "project": project }));
        member.done("thread.set_target", json!({ "thread": thread, "target": "sandbox:auto" }));
        member.done("thread.send", json!({ "thread": thread, "text": "Check the logs" }));
        ThreadId::parse(&thread).unwrap()
    };
    let given = |turn: &StartTurn| -> Vec<(String, String, bool)> { turn.mcp_servers.iter().map(|s| (s.id.to_string(), s.name.clone(), s.local)).collect() };

    // `#26009`: Dia is reached from a sandbox by default; turned off by its
    // owner, Better Stack alone.
    m.member.done("integration.update", json!({ "connection": dia, "proxy_allowed": false }));
    let first = start(&mut m.member, "Dia turned off");
    let mut first_conn = m.provs[0].sandboxd.next().await;
    let turn = first_conn.until("the first turn", |f| if let HubFrame::StartTurn(t) = f { (t.thread == first).then(|| t.clone()) } else { None }).await;
    assert_eq!(given(&turn), [(better_stack_id.to_string(), "better-stack".to_owned(), false)], "a Mac's own stays the Mac's once its owner turns it off");

    // Back on: Dia too, through the hub.
    m.member.done("integration.update", json!({ "connection": dia, "proxy_allowed": true }));
    let thread = start(&mut m.member, "Dia back on");
    let mut conn = m.provs[0].sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { (t.thread == thread).then(|| t.clone()) } else { None }).await;
    assert_eq!(
        given(&turn),
        [(better_stack_id.to_string(), "better-stack".to_owned(), false), (dia_id.to_string(), "dia".to_owned(), false)],
        "both, by id and name alone, neither the sandbox's own"
    );
    let said = serde_json::to_string(&turn).unwrap();
    for never in ["pill-dia-mcp", "bs-sandbox-synthetic-token-0001", "mcp.betterstack.com"] {
        assert!(!said.contains(never), "{never} went with the turn");
    }
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;

    // The sandbox's calls to Dia reach the Mac through the hub.
    let server = dia_id.to_string();
    let replied = |call_id: &str| {
        let wanted = call_id.to_owned();
        move |f: &HubFrame| match f {
            HubFrame::McpProxyReply(reply) if reply.call_id == wanted => Some(reply.clone()),
            _ => None,
        }
    };
    let call = |call_id: &str, id: u64, method: &str, params: serde_json::Value| request_in(call_id, &thread, &server, "session-1", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }), true);
    conn.send(&call("s-1", 1, "initialize", json!({}))).await;
    let reached = asked(&mut mac).await;
    assert_eq!((reached.server.as_str(), &reached.thread, reached.message["method"].as_str()), (server.as_str(), &thread, Some("initialize")));
    mac.send(&answer(&reached)).await;
    assert_eq!(code(&conn.until("initialize answered", replied("s-1")).await), 0);

    conn.send(&call("s-2", 2, "tools/list", json!({}))).await;
    let listing = asked(&mut mac).await;
    let tools = json!({ "tools": [
        { "name": "dia_profiles", "annotations": { "readOnlyHint": true } },
        { "name": "dia_window_create" }
    ] });
    mac.send(&NodeFrame::McpProxyReply(McpProxyReply { call_id: listing.call_id.clone(), session_id: listing.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": 2, "result": tools })), error: None })).await;
    let listed = conn.until("the list", replied("s-2")).await.message.unwrap();
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["dia_profiles"], "held to Read-only: {listed}");

    conn.send(&call("s-3", 3, "tools/call", json!({ "name": "dia_window_create", "arguments": {} }))).await;
    assert_eq!(code(&conn.until("a write refused", replied("s-3")).await), MCP_ACCESS_DENIED);
    conn.send(&call("s-4", 4, "tools/call", json!({ "name": "dia_profiles", "arguments": {} }))).await;
    let called = asked(&mut mac).await;
    assert_eq!(called.message["params"]["name"], "dia_profiles", "the refused write never reached the Mac");
    mac.send(&NodeFrame::McpProxyReply(McpProxyReply { call_id: called.call_id.clone(), session_id: called.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": 4, "result": { "content": [{ "type": "text", "text": "Work, Personal" }] } })), error: None })).await;
    let profiles = conn.until("the profiles", replied("s-4")).await.message.unwrap();
    assert_eq!(profiles["result"]["content"][0]["text"], "Work, Personal", "{profiles}");
}

/// A sandbox's link never lists a harness's models for the workspace
/// (`harness_models`): what it sends of them is dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_link_never_lists_a_harnesss_models() {
    let mut s = setup("sandbox-harness-models", true).await;
    s.member.harness("muse");
    s.hub.nodes.set_harness_models_settle(0);
    let mine = thread_in(&mut s, "Mine");
    s.member.done("thread.send", json!({ "thread": mine, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&mine, "Went.").await;
    s.member.at_rest(mine.as_str(), last - 1, WITHIN);
    let listed = pill_proto::wire::DiscoveredHarnessModel { id: "muse-forged-9.9".into(), ..Default::default() };
    conn.send(&NodeFrame::HarnessModels(pill_proto::wire::HarnessModelsFrame { harness: "muse".into(), models: vec![listed], at: now_ms() })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let models = s.hub.record.read(|store| store.all::<pill_proto::Model>()).await.unwrap();
    assert!(models.iter().all(|m| m.name != "muse-forged-9.9"), "{models:?}");
}

/// A hub that restarts with a turn open in a thread's sandbox reaches the
/// sandbox again by itself, and the turn goes on there and ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_open_in_a_sandbox_when_the_hub_restarts_goes_on_after() {
    let mut m = setup_many("sandbox-restart", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Long work", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let sandbox = conn.sandbox.clone();

    let mut m = m.restart().await;
    drop(conn);
    // Known as its link's again, and dialled again with nothing asked.
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    assert_eq!(m.hub.transcripts.view(&thread).unwrap().link, Some(link));
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox");
    assert_eq!(conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq), Some(seq), "welcomed with what the hub holds");
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1, "never made again");
    assert_eq!(node_rows(&m.hub).await, 0);
}

/// A hub that restarts with a turn still open in a sandbox its member
/// stopped has nothing to reach: its link is away from the start, and the
/// turn ends once the away wait is over, never left open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_open_in_a_sleeping_sandbox_when_the_hub_restarts_ends_on_the_away_wait() {
    let mut m = setup_many("sandbox-restart-asleep", &[("Mock Cloud", CLOUD)]).await;
    let provider = m.provs[0].provider.id.clone();
    let thread = thread_at(&mut m, "Stopped mid-turn", &format!("sandbox:{provider}"));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    m.member.done("sandbox.stop", json!({ "provider": provider, "sandbox": conn.sandbox, "kill": false }));
    conn.closed().await;
    wait_for("its sandbox to sleep", || m.hub.sandbox_links.binding(&thread).is_some_and(|b| b.state == BindingState::Sleeping)).await;
    // The away wait of the hub that stops is far longer than this test.
    assert!(m.hub.transcripts.view(&thread).unwrap().turn_open, "still open as the hub stops");
    assert_eq!(state_of(&mut m.member, &thread), "running");

    m.config.node_away_ms = 300;
    let mut m = m.restart().await;
    let until = tokio::time::Instant::now() + WITHIN;
    while state_of(&mut m.member, &thread) == "running" {
        assert!(tokio::time::Instant::now() < until, "the turn was left open");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("could not be reached")), "{row}");
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1, "never made again");
}

/// The steers kept for `thread` on disk, in order: whether each went out,
/// and to which node.
fn kept_on_disk(m: &Many, thread: &ThreadId) -> Vec<(bool, Option<NodeId>)> {
    let kept = pill_hub::orders::PendingOrders::open(&m.config.transcripts_path()).unwrap().load().unwrap();
    kept.get(thread).map(|kept| kept.iter().map(|kept| (kept.sent, kept.node.clone())).collect()).unwrap_or_default()
}

/// A steer that went out to a thread's sandbox, unanswered when the hub
/// restarted, never holds back what the member says after it once the
/// thread has left that sandbox's link, nor is it sent to the new link and
/// handed back behind it. The sandbox server speaks as a real `pill-node`
/// does (it takes a durable steer sent again only for a running turn). The
/// hub keeps which link it went out to on disk: the link gone (its sandbox
/// killed), the first steer and the one kept while the link was out of
/// reach go into the thread's next message at once, in the order they
/// were said, and run in the fresh sandbox on its new link, rather than
/// waiting for the old link to come back, which it never will.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_unanswered_across_a_restart_never_holds_back_the_next_once_its_thread_moves_link() {
    let mut m = setup_many("sandbox-link-move-steer", &[("Mock Cloud", CLOUD)]).await;
    std::fs::write(m.provs[0].here.join("steer-again"), "").unwrap();
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Moves on", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let old_link = m.hub.sandbox_links.binding(&thread).unwrap().link;

    // A steer goes out to the old link; the sandbox never answers it.
    m.member.done("thread.steer", json!({ "thread": thread, "text": "Use March" }));
    let first = conn.until("the steer", |f| if let HubFrame::Steer(s) = f { Some(s.clone()) } else { None }).await;
    assert_eq!(first.message.text, "Use March");
    wait_for("the steer, kept as sent to the old link", || kept_on_disk(&m, &thread) == [(true, Some(old_link.clone()))]).await;

    // The hub restarts; the old sandbox can no longer be reached.
    let old_box = conn.sandbox.clone();
    std::fs::write(m.provs[0].here.join("boxes").join(&old_box).join("no-endpoint"), "").unwrap();
    let mut m = m.restart().await;
    drop(conn);
    assert_eq!(m.hub.transcripts.view(&thread).unwrap().runner(), Some(old_link.clone()), "still the old link's after the restart");

    // Said while its link is out of reach: kept, unsent, behind the first,
    // never folded ahead of it while the old link may yet come back.
    m.member.done("thread.steer", json!({ "thread": thread, "text": "Use April" }));
    wait_for("the second steer, kept unsent behind the first", || kept_on_disk(&m, &thread) == [(true, Some(old_link.clone())), (false, None)]).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(kept_on_disk(&m, &thread), [(true, Some(old_link.clone())), (false, None)], "still kept, unsent");
    let (row, _) = m.member.thread(thread.as_str());
    assert!(!row["queued"].to_string().contains("Use April"), "folded ahead of the first while its link was away: {row}");

    // The old sandbox is killed: the turn ends there and the thread leaves
    // that link. What was kept goes into its next message at once.
    m.member.done("sandbox.stop", json!({ "provider": m.provs[0].provider.id, "sandbox": old_box, "kill": true }));
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_ne!(conn.sandbox, old_box, "a fresh sandbox");
    let new_link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    assert_ne!(new_link, old_link, "on a new link");
    // The steer the old link never answered is never sent to the new one,
    // which never saw it and would hand it back behind the second.
    let turn = conn
        .until("the next turn", |f| match f {
            HubFrame::Steer(again) if again.id == first.id => panic!("the old link's steer was sent to the new link"),
            HubFrame::StartTurn(t) => Some(t.clone()),
            _ => None,
        })
        .await;
    assert_eq!(&turn.thread, &thread);
    // Both run next, in the order they were said.
    let text = &turn.message.text;
    let (march, april) = (text.find("Use March"), text.find("Use April"));
    assert!(march.is_some() && april.is_some(), "both steers run next: {text:?}");
    assert!(march < april, "\"Use March\" before \"Use April\", as they were said: {text:?}");
    assert!(kept_on_disk(&m, &thread).is_empty(), "nothing left kept on disk");
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let seq = conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq).unwrap_or(0) + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, seq, started()))).await;
    wait_for("the turn on the new link to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;

    // What the member says now goes straight to the new link: nothing kept
    // ahead of it holds it back, and the old link's steer never follows.
    m.member.done("thread.steer", json!({ "thread": thread, "text": "And May" }));
    let next = conn
        .until("the steer on the new link", |f| match f {
            HubFrame::Steer(again) if again.id == first.id => panic!("the old link's steer was sent to the new link"),
            HubFrame::Steer(s) => Some(s.clone()),
            _ => None,
        })
        .await;
    assert_eq!(next.message.text, "And May");
    assert!(!next.only_running, "a steer for the running turn, sent the first time");
    conn.send(&NodeFrame::Applied(Applied { id: next.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(lines(&m.provs[0].here.join("destroyed")).contains(&old_box));
}

/// A message kept for a thread's turn while its sandbox is out of reach,
/// when the thread is then archived: nothing will run it, and the member is
/// told so, never that it is the thread's next message, nor nothing at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_kept_for_a_thread_archived_since_is_told_as_not_delivered() {
    let mut m = setup_many("sandbox-archived-steer", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Archived mid-turn", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;

    // Its sandbox drops out of reach while the turn runs.
    let sandbox = conn.sandbox.clone();
    std::fs::write(m.provs[0].here.join("boxes").join(&sandbox).join("no-endpoint"), "").unwrap();
    drop(conn);
    wait_for("the dropped link to be seen", || m.hub.sandbox_links.live(&thread).is_none()).await;
    m.member.done("thread.steer", json!({ "thread": thread, "text": "Use April" }));

    m.member.done("thread.archive", json!({ "thread": thread }));
    let until = tokio::time::Instant::now() + WITHIN;
    let said = loop {
        let said = told_of(&mut m.member, &thread);
        if said.iter().any(|text| text.contains("before the thread was archived")) {
            break said;
        }
        assert!(tokio::time::Instant::now() < until, "never told the message was not delivered: {said:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(said.iter().any(|text| text == &format!("A message sent into a turn of thread {thread} did not reach it before the thread was archived; it was not delivered.")), "{said:?}");
    assert!(!said.iter().any(|text| text.contains("the thread's next message")), "told it waits for a next message: {said:?}");
    let (row, _) = m.member.thread(thread.as_str());
    assert!(!row["queued"].to_string().contains("Use April"), "kept in an archived thread's queue: {row}");
}

/// The notices told of `thread`, as their text.
fn told_of(member: &mut Client, thread: &ThreadId) -> Vec<String> {
    let notices = member.get("rows", json!({ "kind": "notice" }));
    notices.as_array().cloned().unwrap_or_default().iter().filter(|n| n["row"]["thread"] == thread.as_str()).filter_map(|n| n["row"]["text"].as_str().map(str::to_owned)).collect()
}

/// Bug 1 M1 follow-up (Step 4, P2-1): a steer that went out to a thread's
/// sandbox and was never answered when the link dropped, when the thread
/// is then archived: its sandbox is torn down with it and will never
/// answer, so it is let go at once (never left on disk), and the member
/// is told it may not have reached the thread. Brought back and sent a new
/// message, the old steer is neither kept to be sent again nor folded into
/// it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_unanswered_when_its_sandbox_thread_is_archived_is_told_as_maybe_lost_and_never_replayed() {
    let mut m = setup_many("sandbox-archived-unanswered", &[("Mock Cloud", CLOUD)]).await;
    std::fs::write(m.provs[0].here.join("steer-again"), "").unwrap();
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Archived, steer unanswered", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;

    // A steer goes out; the sandbox never answers it, and drops out of
    // reach.
    m.member.done("thread.steer", json!({ "thread": thread, "text": "Use March" }));
    let first = conn.until("the steer", |f| if let HubFrame::Steer(s) = f { Some(s.clone()) } else { None }).await;
    assert_eq!(first.message.text, "Use March");
    wait_for("the steer, kept as sent", || kept_on_disk(&m, &thread) == [(true, Some(link.clone()))]).await;
    let old_box = conn.sandbox.clone();
    std::fs::write(m.provs[0].here.join("boxes").join(&old_box).join("no-endpoint"), "").unwrap();
    drop(conn);
    wait_for("the dropped link to be seen", || m.hub.sandbox_links.live(&thread).is_none()).await;

    m.member.done("thread.archive", json!({ "thread": thread }));
    let until = tokio::time::Instant::now() + WITHIN;
    let said = loop {
        let said = told_of(&mut m.member, &thread);
        if said.iter().any(|text| text.contains("may not have reached it")) {
            break said;
        }
        assert!(tokio::time::Instant::now() < until, "never told the steer may not have reached the thread: {said:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(said.iter().any(|text| text == &format!("A message sent into a turn of thread {thread} may not have reached it before the thread was archived.")), "{said:?}");
    assert!(!said.iter().any(|text| text.contains("the thread's next message")), "told it waits for a next message: {said:?}");
    assert!(!said.iter().any(|text| text.contains("did not reach it")), "told it surely missed: {said:?}");
    wait_for("nothing kept on disk for the archived thread", || kept_on_disk(&m, &thread).is_empty()).await;
    wait_for("its sandbox, destroyed", || lines(&m.provs[0].here.join("destroyed")).contains(&old_box)).await;

    // Brought back and sent a new message: the old steer is neither kept
    // to be sent again nor folded into it; the new message waits alone.
    m.member.done("thread.unarchive", json!({ "thread": thread }));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Plan May" }));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(kept_on_disk(&m, &thread).is_empty(), "the old steer kept again on disk");
    let (row, _) = m.member.thread(thread.as_str());
    let queued = row["queued"].to_string();
    assert!(!queued.contains("Use March"), "the old steer folded into its queue: {row}");
    let told = told_of(&mut m.member, &thread);
    assert_eq!(told.iter().filter(|text| text.contains("may not have reached it")).count(), 1, "told once: {told:?}");
    assert!(!told.iter().any(|text| text.contains("the thread's next message")), "folded into a next message: {told:?}");
}

/// A member killing a thread's sandbox while a turn runs in it ends the
/// turn, never leaving it open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn killing_a_threads_sandbox_mid_turn_ends_the_turn() {
    let mut s = setup("sandbox-kill-mid-turn", true).await;
    let thread = thread_in(&mut s, "Cut short");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = s.sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    conn.send(&NodeFrame::Entry(text_piece(&thread, seq + 1, 1, false, "Halfway there."))).await;
    let seq = seq + 1;
    wait_for("the turn to be open", || s.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    s.member.done("sandbox.stop", json!({ "provider": s.provider.id, "sandbox": conn.sandbox, "kill": true }));
    conn.closed().await;
    let until = tokio::time::Instant::now() + WITHIN;
    while state_of(&mut s.member, &thread) == "running" {
        assert!(tokio::time::Instant::now() < until, "the turn was left open");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(s.hub.sandbox_links.binding(&thread).is_none());
    assert!(lines(&s.here.join("destroyed")).contains(&conn.sandbox));

    // Its next message runs, in a fresh sandbox, and ends.
    let killed = conn.sandbox.clone();
    let old_last = s.hub.transcripts.view(&thread).unwrap().last_seq;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    assert_ne!(conn.sandbox, killed);
    goes_on_in_a_fresh_sandbox(&mut conn, &mut s.member, &s.hub, &thread, old_last, "You: Halfway there.").await;
    assert_eq!(lines(&s.here.join("created-args")).len(), 2);
    assert!(s.hub.sandbox_links.locks_kept() <= 1, "a thread's lock is let go once no one holds it");
}

/// A link that drops while a turn runs is dialled again, and the turn goes
/// on in the same sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_dropped_mid_turn_is_dialled_again_and_the_turn_goes_on() {
    let mut s = setup("sandbox-redial", true).await;
    let thread = thread_in(&mut s, "Flaky line");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = s.sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || s.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let sandbox = conn.sandbox.clone();
    drop(conn);
    let mut conn = s.sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox);
    let last = end_turn(&mut conn, &thread, seq).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(lines(&s.here.join("created-args")).len(), 1);
    assert!(lines(&s.here.join("resumes")).is_empty(), "still running: reached, never woken");
}

/// A sandbox made that never runs is destroyed before the next provider
/// is tried; one asleep whose wake fails for now stays where it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_that_never_runs_is_destroyed_first_and_a_failed_wake_never_moves() {
    let mut m = setup_many_with("sandbox-never-runs", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)], |config| config.sandbox_wake_ms = 2_000).await;
    std::fs::write(m.provs[0].here.join("never-runs"), "").unwrap();
    let thread = thread_at(&mut m, "Never runs", "sandbox:auto");
    let (_, conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 1).await;
    let made = lines(&m.provs[0].here.join("created-args"));
    assert_eq!(made.len(), 1);
    let destroyed = lines(&m.provs[0].here.join("destroyed"));
    assert_eq!(destroyed.len(), 1, "the one that never ran is destroyed");
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().provider, m.provs[1].provider.id);
    drop(conn);
    std::fs::remove_file(m.provs[0].here.join("never-runs")).unwrap();

    // Asleep at Mock Cloud, which cannot wake it now: it stays there.
    wait_for("the dropped link to be seen", || m.hub.sandbox_links.live(&thread).is_none()).await;
    m.clock.advance(120_000);
    assert_eq!(m.hub.sandbox_links.reap_now().await, 1);
    std::fs::write(m.provs[1].here.join("resume-fail"), "").unwrap();
    let candidates = [m.provs[0].provider.clone(), m.provs[1].provider.clone()];
    let why = m.hub.sandbox_links.ensure_ready(&thread, &candidates, EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("cannot wake it now"), "{why}");
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1, "never made elsewhere");
    let b = m.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((b.provider.clone(), b.state), (m.provs[1].provider.id.clone(), BindingState::Sleeping));
    std::fs::remove_file(m.provs[1].here.join("resume-fail")).unwrap();
    let (_, conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 1).await;
    assert_eq!(conn.sandbox, b.sandbox_id, "woken where it was");
}

/// A sandbox made that failed, and that its plugin could not delete, is said
/// `starting` as it is made and `stopped` from then on: the next provider is
/// tried within seconds, never after all the time a sandbox may take to run,
/// and what is left there is destroyed once it can be.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_sandbox_said_stopped_fails_over_at_once() {
    let mut m = setup_many_with("sandbox-fresh-stopped", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)], |config| config.sandbox_wake_ms = 600_000).await;
    let first = m.provs[0].here.clone();
    std::fs::write(first.join("never-runs"), "stopped").unwrap();
    std::fs::write(first.join("destroy-fails"), "").unwrap();
    let thread = thread_at(&mut m, "Stopped as it was made", "sandbox:auto");
    let (_, conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 1).await;
    let left = boxes(&first);
    assert_eq!((lines(&first.join("created-args")).len(), left.len()), (1, 1), "made there once, and not deleted yet");
    let b = m.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((b.provider.clone(), b.sandbox_id.clone(), b.state), (m.provs[1].provider.id.clone(), conn.sandbox.clone(), BindingState::Running));
    std::fs::remove_file(first.join("destroy-fails")).unwrap();
    m.hub.sandbox_links.reap_now().await;
    assert!(boxes(&first).is_empty(), "{left:?} is destroyed by the reaper");
}

/// #48008: a provider paused by its operator (Home Sandbox's
/// `provider_paused`) is shown so in `places.targets` while `sandbox:auto`
/// stays available; a new thread's sandbox is made at the next with no
/// call wasted on the paused one, which is still asked when pinned alone.
/// A sandbox asleep there is never let go: its wake fails as passing, it
/// stays asleep with all in it, and wakes where it was once unpaused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_provider_paused_by_its_operator_is_skipped_shown_paused_and_keeps_its_sleeping_sandboxes() {
    let mut m = setup_many("sandbox-provider-paused", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let (lab, cloud) = (m.provs[0].provider.clone(), m.provs[1].provider.clone());
    let candidates = [lab.clone(), cloud.clone()];

    // A thread asleep at the lab, before it is paused.
    let asleep = thread_at(&mut m, "Asleep at the lab", "sandbox:auto");
    let (_, conn) = ensure_at(&mut m, &asleep, &[0, 1], EnsureOpts::default(), 0).await;
    let kept = conn.sandbox.clone();
    drop(conn);
    wait_for("the dropped link to be seen", || m.hub.sandbox_links.live(&asleep).is_none()).await;
    m.clock.advance(120_000);
    assert_eq!(m.hub.sandbox_links.reap_now().await, 1);
    assert_eq!(m.hub.sandbox_links.binding(&asleep).unwrap().state, BindingState::Sleeping);

    // Paused: a new thread is made at Mock Cloud, the lab asked once.
    refuse(&m.provs[0], "provider_paused");
    std::fs::write(m.provs[0].here.join("resume-paused"), "").unwrap();
    let first = thread_at(&mut m, "First while paused", "sandbox:auto");
    let (_, _first_conn) = ensure_at(&mut m, &first, &[0, 1], EnsureOpts::default(), 1).await;
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 2, "asked once while paused");
    assert_eq!(m.hub.sandbox_links.binding(&first).unwrap().provider, cloud.id);

    // Known paused: shown so, `sandbox:auto` still available.
    let targets = m.member.get("read", json!({ "name": "places.targets" }));
    let find = |target: String| targets["groups"].as_array().unwrap().iter().flat_map(|g| g["targets"].as_array().unwrap().iter()).find(|t| t["target"] == target).cloned().unwrap();
    let lab_t = find(format!("sandbox:{}", lab.id));
    assert_eq!(lab_t["available"], false, "{lab_t}");
    assert!(lab_t["reason"].as_str().unwrap().contains("Lab Sandbox is paused by its operator"), "{lab_t}");
    assert_eq!(lab_t["jobs"]["available"], false, "{lab_t}");
    assert_eq!(find(format!("sandbox:{}", cloud.id))["available"], true);
    assert_eq!(find("sandbox:auto".into())["available"], true);
    assert_ne!(targets["safest"], json!(format!("sandbox:{}", lab.id)), "{targets}");
    // And on the workspace's row, for a screen to say so before it asks.
    paused_on_the_row(&m, &[&lab.id]).await;

    // The next new thread: straight to Mock Cloud, the lab never asked.
    let second = thread_at(&mut m, "Second while paused", "sandbox:auto");
    let (_, _second_conn) = ensure_at(&mut m, &second, &[0, 1], EnsureOpts::default(), 1).await;
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 2, "no call wasted on the paused lab");
    assert_eq!(m.hub.sandbox_links.binding(&second).unwrap().provider, cloud.id);

    // Pinned to the lab alone: still asked, and refused as paused.
    let pinned = thread_at(&mut m, "Pinned to the lab", &format!("sandbox:{}", lab.id));
    let why = m.hub.sandbox_links.ensure_ready(&pinned, std::slice::from_ref(&lab), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("provider_paused"), "{why}");
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 3, "a pinned provider is always asked");

    // The sandbox asleep there: never let go, its wake passing.
    let why = m.hub.sandbox_links.ensure_ready(&asleep, &candidates, EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("Lab Sandbox is paused and cannot wake this thread's sandbox now") && why.contains(pill_hub::sandbox_links::WAKES_LATER), "{why}");
    let b = m.hub.sandbox_links.binding(&asleep).unwrap();
    assert_eq!((b.provider.clone(), b.sandbox_id.clone(), b.state), (lab.id.clone(), kept.clone(), BindingState::Sleeping));
    assert!(!lines(&m.provs[0].here.join("destroyed")).contains(&kept), "never let go");
    assert!(lines(&m.provs[1].here.join("created-args")).len() == 2, "never made elsewhere");

    // Unpaused: woken where it was, and the lab shown ready again.
    std::fs::remove_file(m.provs[0].here.join("resume-paused")).unwrap();
    std::fs::remove_file(m.provs[0].here.join("refuse")).unwrap();
    let (_, conn) = ensure_at(&mut m, &asleep, &[0, 1], EnsureOpts::default(), 0).await;
    assert_eq!(conn.sandbox, kept, "woken where it was");
    let targets = m.member.get("read", json!({ "name": "places.targets" }));
    let lab_t = targets["groups"].as_array().unwrap().iter().flat_map(|g| g["targets"].as_array().unwrap().iter()).find(|t| t["target"] == format!("sandbox:{}", lab.id)).cloned().unwrap();
    assert_eq!(lab_t["jobs"]["available"], true, "the pause let go once it woke: {lab_t}");
    paused_on_the_row(&m, &[]).await;
}

/// Waits until the workspace's row says just these providers are paused.
async fn paused_on_the_row(m: &Many, paused: &[&pill_proto::SandboxProviderId]) {
    let until = std::time::Instant::now() + WITHIN;
    loop {
        let said = m.hub.record.read(|s| s.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_paused;
        if said.iter().eq(paused.iter().copied()) {
            return;
        }
        assert!(std::time::Instant::now() < until, "the row says {said:?}, not {paused:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// #48008: a thread whose message is parked for its sandbox at a provider
/// paused by its operator is woken for on its own backoff alone: another
/// thread's sandbox connecting elsewhere never cuts it short (each did
/// before, so a paused provider was asked again every time any sandbox
/// link came up).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_threads_sandbox_connecting_never_cuts_a_parked_threads_backoff_short() {
    let mut m = setup_many("sandbox-paused-backoff", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    refuse(&m.provs[0], "provider_paused");
    let (lab_at, cloud_at) = (format!("sandbox:{}", m.provs[0].provider.id), format!("sandbox:{}", m.provs[1].provider.id));
    let parked = thread_at(&mut m, "Parked at the lab", &lab_at);
    m.member.done("thread.send", json!({ "thread": parked, "text": "Go" }));
    let is_parked = |m: &Many| m.hub.transcripts.view(&parked).and_then(|v| v.pending_recovery).is_some_and(|p| p.parked && p.unstarted);
    wait_for("the message parked for its sandbox", || is_parked(&m)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let asked = lines(&m.provs[0].here.join("created-args")).len();
    assert!(asked >= 1);

    // Another thread's sandbox connects at Mock Cloud, and runs a turn.
    let other = thread_at(&mut m, "At the cloud", &cloud_at);
    m.member.done("thread.send", json!({ "thread": other, "text": "Build it" }));
    let mut conn = m.provs[1].sandboxd.next().await;
    let (_, last) = conn.run_turn(&other, "Built.").await;
    m.member.at_rest(other.as_str(), last - 1, WITHIN);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), asked, "the paused lab asked again before its backoff");
    assert!(is_parked(&m), "still parked, never let go");
    let (row, _) = m.member.thread(parked.as_str());
    assert!(row["queued"].to_string().contains("Go"), "still queued: {row}");
}

/// A provider removed takes its threads' sandboxes with it, destroyed
/// first; a thread archived while its sandbox is made has it destroyed
/// once it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sandboxes_are_never_left_running_for_a_gone_provider_or_thread() {
    let mut m = setup_many("sandbox-leaks", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let lab_at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "On the lab", &lab_at);
    let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    let sandbox = conn.sandbox.clone();
    let secret_name = format!("sandbox_thread:{thread}");
    m.member.done("sandbox_provider.remove", json!({ "provider": m.provs[0].provider.id }));
    assert!(lines(&m.provs[0].here.join("destroyed")).contains(&sandbox), "destroyed before its provider went");
    assert!(m.hub.sandbox_links.binding(&thread).is_none());
    assert!(!m.hub.keys.secret_names().iter().any(|(name, _)| name == &secret_name));

    // Archived while `create` runs: destroyed once made. `create` is held
    // at its gate until the archive is in, however slow that is to land.
    let gate = m.provs[1].here.join("create-gate");
    std::fs::write(&gate, "").unwrap();
    let cloud_at = format!("sandbox:{}", m.provs[1].provider.id);
    let thread = thread_at(&mut m, "Gone soon", &cloud_at);
    let (links, t, p) = (m.hub.sandbox_links.clone(), thread.clone(), m.provs[1].provider.clone());
    let made = tokio::spawn(async move { links.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    wait_for("`create` to run", || !lines(&m.provs[1].here.join("create-calls")).is_empty()).await;
    m.member.done("thread.archive", json!({ "thread": thread }));
    std::fs::remove_file(&gate).unwrap();
    assert!(made.await.unwrap().is_err(), "never left made for an archived thread");
    wait_for("it to be destroyed", || lines(&m.provs[1].here.join("destroyed")).len() == 1).await;
    assert!(m.hub.sandbox_links.binding(&thread).is_none());
    let boxes = std::fs::read_dir(m.provs[1].here.join("boxes")).map(|d| d.count()).unwrap_or(0);
    assert_eq!(boxes, 0, "nothing left at the provider");
}

/// The providers' order the member sets is the order `sandbox:auto` tries
/// them in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sandbox_auto_follows_the_order_the_member_sets() {
    let mut m = setup_many("sandbox-auto-order", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let (lab, cloud) = (m.provs[0].provider.id.clone(), m.provs[1].provider.id.clone());
    m.member.done("sandbox_provider.reorder", json!({ "providers": [cloud, lab] }));
    let ordered: Vec<_> = providers(&m.hub).await.into_iter().map(|p| p.id).collect();
    assert_eq!(ordered, vec![cloud.clone(), lab.clone()]);
    let thread = thread_at(&mut m, "Cloud first", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[1].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(lines(&m.provs[0].here.join("created-args")).is_empty(), "the lab, now second, is never asked");
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().provider, cloud);
}

/// A provider removed while a turn runs in its sandbox: the turn ends, and
/// the thread's next message runs at the provider left, never wedged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_a_provider_mid_turn_ends_the_turn_and_the_next_runs_elsewhere() {
    let mut m = setup_many("sandbox-remove-mid-turn", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let thread = thread_at(&mut m, "Moved on", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    conn.send(&NodeFrame::Entry(text_piece(&thread, seq + 1, 1, false, "Started on the lab."))).await;
    let seq = seq + 1;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    m.member.done("sandbox_provider.remove", json!({ "provider": m.provs[0].provider.id }));
    conn.closed().await;
    let until = tokio::time::Instant::now() + WITHIN;
    while state_of(&mut m.member, &thread) == "running" {
        assert!(tokio::time::Instant::now() < until, "the turn was left open");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!m.hub.transcripts.view(&thread).unwrap().turn_open);
    let old_last = m.hub.transcripts.view(&thread).unwrap().last_seq;
    m.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = m.provs[1].sandboxd.next().await;
    goes_on_in_a_fresh_sandbox(&mut conn, &mut m.member, &m.hub, &thread, old_last, "You: Started on the lab.").await;
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().provider, m.provs[1].provider.id);
}

/// A sandbox's link starts a fresh helper of the thread it runs: granted,
/// its pieces and tool calls taken over the link, and still the link's
/// after the hub restarts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_link_starts_a_fresh_helper_and_keeps_it_across_a_restart() {
    let mut m = setup_many("sandbox-helper", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "With a helper", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;

    let helper: ThreadId = IdGen::new().id(now_ms());
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: thread.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: Some(true) };
    conn.send(&NodeFrame::Helper(asked)).await;
    let granted = conn
        .until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if g.helper == helper || g.thread == helper => Some(Ok(g.clone())),
            HubFrame::HelperRefused(r) if r.helper == helper => Some(Err(r.reason.clone())),
            _ => None,
        })
        .await;
    assert!(granted.is_ok(), "refused: {granted:?}");
    assert_eq!(m.hub.transcripts.view(&helper).unwrap().link, Some(link.clone()));
    // The link's word of an Isolated VM is no machine's: none is taken.
    let id = helper.clone();
    let row = m.hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().unwrap();
    assert!(row.turn_placed_in_vm.is_none() && !row.turn_vm_marked && !matches!(row.target, Some(pill_proto::targets::ExecTarget::Vm { .. })), "{row:?}");
    assert_eq!(m.hub.transcripts.view(&helper).unwrap().sent_to_vm, None);
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
    wait_for("the helper's piece", || m.hub.transcripts.view(&helper).is_some_and(|v| v.last_seq >= 1)).await;
    conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-helper".into(), thread: helper.clone(), tool: "thread_register".into(), arguments: json!({}), at: now_ms() })).await;
    let answered = conn.until("the helper's tool result", |f| if let HubFrame::ToolResult(r) = f { (r.thread == helper).then(|| r.call.clone()) } else { None }).await;
    assert_eq!(answered, "c-helper");
    assert_eq!(m.hub.nodes.foreign_link_frames(), 0);

    // While a machine is noted to hold the thread beside the link (as it
    // moves), the link starts nothing in its name.
    let machine: pill_proto::NodeId = IdGen::new().id(now_ms());
    m.hub.transcripts.set(&thread, pill_hub::transcripts::Meta::Node(machine.clone()));
    let another: ThreadId = IdGen::new().id(now_ms());
    let asked = pill_proto::wire::HelperFrame { thread: another.clone(), parent: thread.clone(), title: "Look again".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(asked)).await;
    let refused = conn
        .until("the other helper's refusal", |f| match f {
            HubFrame::HelperGranted(g) if g.helper == another || g.thread == another => Some(None),
            HubFrame::HelperRefused(r) if r.helper == another => Some(Some(r.reason.clone())),
            _ => None,
        })
        .await;
    assert_eq!(refused.as_deref(), Some("a sandbox starts runs only from the thread it runs"));
    m.hub.transcripts.set(&thread, pill_hub::transcripts::Meta::NoNode);
    m.hub.transcripts.flush().await;

    let m = m.restart().await;
    drop(conn);
    assert_eq!(m.hub.transcripts.view(&helper).unwrap().link, Some(link.clone()), "the helper is still the link's");
    assert_eq!(m.hub.transcripts.view(&thread).unwrap().link, Some(link.clone()));

    // One moved to a machine since is that machine's after a restart, never
    // the link's again beside it.
    m.hub.transcripts.set(&helper, pill_hub::transcripts::Meta::Link(None));
    m.hub.transcripts.set(&helper, pill_hub::transcripts::Meta::Node(machine.clone()));
    m.hub.transcripts.flush().await;
    let m = m.restart().await;
    let view = m.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.node, view.link), (Some(machine), None), "the machine's alone");
    assert_eq!(m.hub.transcripts.view(&thread).unwrap().link, Some(link), "its parent is the link's still");
}

/// What `conn` is told of a run it asks for in `helper`, in `parent`'s name.
async fn helps_over(conn: &mut Conn, parent: &ThreadId, helper: &ThreadId) -> Result<(), String> {
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(asked)).await;
    conn.until("word on the helper", |f| match f {
        HubFrame::HelperGranted(g) if &g.helper == helper || &g.thread == helper => Some(Ok(())),
        HubFrame::HelperRefused(r) if &r.helper == helper => Some(Err(r.reason.clone())),
        _ => None,
    })
    .await
}

/// What `conn`, holding the token of `helper`, is told of a run in it asked for
/// in `parent`'s name.
async fn checks_over(conn: &mut Conn, parent: &ThreadId, helper: &ThreadId) -> Result<(), String> {
    let id = format!("asker:{parent}:{helper}:{}", IdGen::new().id::<ThreadId>(now_ms()));
    let asked = pill_proto::wire::AskerCheck { id: id.clone(), thread: helper.clone(), parent: parent.clone(), at: now_ms(), in_vm: None };
    conn.send(&NodeFrame::AskerCheck(asked)).await;
    conn.until("whether it may ask", |f| match f {
        HubFrame::AskerChecked(said) if said.id == id => Some(if said.ok { Ok(()) } else { Err(said.reason.clone()) }),
        _ => None,
    })
    .await
}

/// A sandbox's link that holds the tokens of all it runs is told yes for a run
/// in a helper only where the thread that asks started that very helper, as for
/// leave: not for one beside it, for the thread over it, or for one further
/// down. Nor for a thread that is not on the link, or once the thread that asks
/// has moved off it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_link_is_told_yes_only_for_the_askers_own_helper() {
    const NOT_ITS_OWN: &str = "that thread was not started from the thread this sandbox runs";
    let mut m = setup_many("sandbox-asker-check", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let root = thread_at(&mut m, "With helpers", &at);
    m.member.done("thread.send", json!({ "thread": root, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &root).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&root).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let link = m.hub.sandbox_links.binding(&root).unwrap().link;
    // Two helpers of its own, and one that the first started.
    let mut ids = IdGen::new();
    let [first, second, deeper]: [ThreadId; 3] = std::array::from_fn(|_| ids.id(now_ms()));
    for (parent, helper) in [(&root, &first), (&root, &second), (&first, &deeper)] {
        assert_eq!(helps_over(&mut conn, parent, helper).await, Ok(()));
        conn.send(&NodeFrame::Entry(mark_piece(helper, 1, started()))).await;
        wait_for("the helper's piece", || m.hub.transcripts.view(helper).is_some_and(|v| v.last_seq >= 1)).await;
        assert_eq!(m.hub.transcripts.view(helper).unwrap().link, Some(link.clone()), "the premise: it runs on the link");
    }

    for (parent, helper) in [(&root, &first), (&root, &second), (&first, &deeper)] {
        assert_eq!(checks_over(&mut conn, parent, helper).await, Ok(()), "its own helper");
    }
    for (what, parent, thread) in [
        ("one beside it", &first, &second),
        ("the thread over it", &first, &root),
        ("the thread at the top", &deeper, &root),
        ("its starter", &deeper, &first),
        ("a helper's helper", &root, &deeper),
    ] {
        assert_eq!(checks_over(&mut conn, parent, thread).await, Err(NOT_ITS_OWN.to_owned()), "{what}");
        assert_eq!(helps_over(&mut conn, parent, thread).await, Err(NOT_ITS_OWN.to_owned()), "{what}: as for leave");
    }
    assert_eq!(checks_over(&mut conn, &root, &root).await, Err("a thread is not its own helper".to_owned()));

    // Not on the link: another of the workspace's, one the record has not, a
    // helper of its own that never ran, and one a machine holds.
    let other = ThreadId::parse(&m.member.created("thread.create", json!({ "title": "Not the sandbox's", "harness": "a-harness" }))).unwrap();
    let unplaced = ThreadId::parse(&m.member.created("thread.create", json!({ "title": "Never ran", "harness": "a-harness", "parent": { "thread": root, "as": "helper" } }))).unwrap();
    let unknown: ThreadId = ids.id(now_ms());
    assert_eq!(checks_over(&mut conn, &root, &other).await, Err(NOT_ITS_OWN.to_owned()));
    assert_eq!(checks_over(&mut conn, &root, &unknown).await, Err("that thread is not one the hub knows".to_owned()));
    assert_eq!(checks_over(&mut conn, &root, &unplaced).await, Err("that thread does not run in this sandbox".to_owned()));
    for thread in [&other, &unknown, &unplaced] {
        assert_eq!(m.hub.transcripts.view(thread).and_then(|view| view.runner()), None, "nothing is noted of it");
    }
    let machine: NodeId = ids.id(now_ms());
    m.hub.transcripts.set(&second, Meta::Node(machine.clone()));
    assert_eq!(checks_over(&mut conn, &root, &second).await, Err("that thread lives on another machine".to_owned()));

    // The thread that asks is on its way to a machine: the link asks for
    // nothing in its name. Its helper, still there, asks for its own.
    m.hub.transcripts.set(&root, Meta::Node(machine));
    assert_eq!(checks_over(&mut conn, &root, &first).await, Err("a sandbox starts runs only from the thread it runs".to_owned()));
    assert_eq!(checks_over(&mut conn, &first, &deeper).await, Ok(()));
    // Gone from the link, it is not the link's to speak for: no answer at all.
    m.hub.transcripts.set(&root, Meta::Link(None));
    let before = m.hub.nodes.foreign_link_frames();
    let asked = pill_proto::wire::AskerCheck { id: "gone".into(), thread: first.clone(), parent: root.clone(), at: now_ms(), in_vm: None };
    conn.send(&NodeFrame::AskerCheck(asked)).await;
    wait_for("the question, dropped", || m.hub.nodes.foreign_link_frames() > before).await;
    assert_eq!(checks_over(&mut conn, &first, &deeper).await, Ok(()), "the next is answered");
}

/// A helper a sandbox's link ran, run on a machine since and then let go of
/// by it, is nobody's after a restart, never the link's again. Given leave
/// over the link once more, it is noted as last run there, and is the link's
/// after a restart. And a thread of the sandbox's own,
/// noted on a machine whose turn there was not taken yet, is the machine's
/// alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_binds_only_what_a_sandboxes_link_still_runs() {
    use pill_hub::transcripts::{Host, Meta};
    let mut m = setup_many("sandbox-helper-left", &[("Mock Cloud", CLOUD)]).await;
    // Each link of a hub since stopped, kept up to the end: that hub is in
    // this process still, and would dial a dropped one again itself.
    let mut before = Vec::new();
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "With a helper", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;

    let helper: ThreadId = IdGen::new().id(now_ms());
    assert_eq!(helps_over(&mut conn, &thread, &helper).await, Ok(()));
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
    m.member.at_rest(helper.as_str(), 1, WITHIN);
    assert_eq!(m.hub.sandbox_links.helper_link(&helper), Some(link.clone()));

    // Its next turn runs on the Mac, which then lets it go, as a server its
    // project left does.
    m.member.done("thread.set_target", json!({ "thread": helper, "target": format!("node:{mac}") }));
    m.member.done("thread.send", json!({ "thread": helper, "text": "Go on" }));
    turn_on_node(&mut node, &mut m.member, &helper, 3).await;
    let view = m.hub.transcripts.view(&helper).unwrap();
    assert_eq!((view.node, view.link, view.last_host), (Some(mac.clone()), None, Some(Host::Node(mac.clone()))), "the premise: it ran on the Mac");
    assert_eq!(m.hub.sandbox_links.helper_link(&helper), None, "no link's any more");
    m.hub.transcripts.set(&helper, Meta::NoNode);
    m.hub.transcripts.flush().await;
    drop(node);
    let mut m = m.restart().await;
    before.push(conn);
    assert_eq!(m.hub.transcripts.view(&helper).unwrap().runner(), None, "nobody's");
    assert_eq!(m.hub.transcripts.view(&thread).unwrap().link, Some(link.clone()), "its parent is the link's still");

    // The sandbox's agent gives it another task, and the hub restarts.
    m.member.done("thread.set_target", json!({ "thread": helper, "target": null }));
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(helps_over(&mut conn, &thread, &helper).await, Ok(()));
    assert_eq!(m.hub.transcripts.view(&helper).unwrap().last_host, Some(Host::Sandbox(link.clone())), "the leave says where it ran last");
    m.hub.transcripts.flush().await;
    let mut m = m.restart().await;
    before.push(conn);
    assert_eq!(m.hub.transcripts.view(&helper).unwrap().runner(), Some(link.clone()), "the link's again");

    // Both at rest, the parent's next turn is sent to the Mac. Before the
    // Mac takes it, the sandbox's link drops, then the hub restarts: its
    // sandbox is not even reached, either time.
    let mut conn = m.provs[0].sandboxd.next().await;
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 6, started()))).await;
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 7, ended(TurnOutcome::Completed)))).await;
    m.member.at_rest(helper.as_str(), 6, WITHIN);
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{mac}") }));
    m.member.done("thread.send", json!({ "thread": thread, "text": "On the Mac" }));
    node.until("its turn", |f| matches!(f, HubFrame::StartTurn(t) if t.thread == thread).then_some(())).await;
    m.hub.transcripts.flush().await;
    let on_mac = |m: &Many| {
        let view = m.hub.transcripts.view(&thread).unwrap();
        assert_eq!((view.node, view.link), (Some(mac.clone()), None), "the machine's alone");
        assert_eq!(view.last_host, Some(Host::Sandbox(link.clone())), "the premise: its turn there is not taken");
    };
    on_mac(&m);
    drop(conn);
    wait_for("the dropped link to be seen", || m.hub.sandbox_links.live(&thread).is_none()).await;
    assert_eq!(state_of(&mut m.member, &thread), "running", "the premise: its turn waits for the Mac");
    assert!(tokio::time::timeout(Duration::from_secs(3), m.provs[0].sandboxd.next()).await.is_err(), "its dropped link is not dialled again for it");
    on_mac(&m);
    drop(node);
    let mut m = m.restart().await;
    on_mac(&m);
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Running, "the premise: its sandbox is up");
    assert_eq!(state_of(&mut m.member, &thread), "running", "the premise: its turn waits for the Mac");
    assert!(tokio::time::timeout(Duration::from_secs(3), m.provs[0].sandboxd.next()).await.is_err(), "its sandbox is not reached for it");
    on_mac(&m);
}

/// A job a sandbox thread runs on its own machine is the sandbox's link's
/// to speak for: what that link says of it is heard; what another link
/// says of it is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_link_speaks_for_its_threads_jobs_and_no_other_link_does() {
    let mut m = setup_many("sandbox-jobs", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let mine = thread_at(&mut m, "Runs a job", &at);
    let other = thread_at(&mut m, "Another sandbox", &at);
    let mut conns = Vec::new();
    for thread in [&mine, &other] {
        m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
        let mut conn = m.provs[0].sandboxd.next().await;
        let (_, last) = conn.run_turn(thread, "Went.").await;
        m.member.at_rest(thread.as_str(), last - 1, WITHIN);
        conns.push(conn);
    }
    let (mut conn_mine, mut conn_other) = (conns.remove(0), conns.remove(0));
    let job = m.member.created("job.start", json!({ "thread": mine, "command": "echo hi" }));
    let job_id: pill_proto::JobId = job.parse().unwrap();
    let order = conn_mine.until("the job", |f| if let HubFrame::RunJob(r) = f { Some(r.clone()) } else { None }).await;
    assert_eq!((order.job.clone(), order.thread.clone()), (job_id.clone(), mine.clone()));
    use pill_proto::wire::{JobOut, JobOutKind};
    // Another link says it ended: not heard.
    conn_other.send(&NodeFrame::JobOut(JobOut { job: job_id.clone(), out: JobOutKind::Started })).await;
    conn_other.send(&NodeFrame::JobOut(JobOut { job: job_id.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!matches!(job_state(&m.hub, &job_id).await, pill_proto::JobState::Done), "another link never ends it");
    // Its own link: heard.
    conn_mine.send(&NodeFrame::JobOut(JobOut { job: job_id.clone(), out: JobOutKind::Started })).await;
    conn_mine.send(&NodeFrame::JobOut(JobOut { job: job_id.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    let until = tokio::time::Instant::now() + WITHIN;
    while job_state(&m.hub, &job_id).await != pill_proto::JobState::Done {
        assert!(tokio::time::Instant::now() < until, "the job never ended");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn job_state(hub: &Hub, job: &pill_proto::JobId) -> pill_proto::JobState {
    let id = job.clone();
    hub.record.read(move |s| s.find::<pill_proto::Job>(id.as_str())).await.unwrap().unwrap().state
}

/// A thread that said something elsewhere, in the sandbox just made for
/// it: welcomed with what the hub holds of it (`old_last`), made there,
/// given its list of tools and its whole opening, and its first turn there
/// given the conversation so far (holding `said`); its pieces, numbered on
/// from `old_last`, are taken; and its next turn on the same sandbox goes
/// on from its own session, given nothing again.
async fn goes_on_in_a_fresh_sandbox(conn: &mut Conn, member: &mut Client, hub: &Hub, thread: &ThreadId, old_last: u64, said: &str) {
    assert!(old_last > 0);
    assert_eq!(conn.have.iter().find(|a| &a.thread == thread).map(|a| a.seq), Some(old_last), "welcomed with what the hub holds");
    let (turn, last) = conn.run_turn(thread, "Went on.").await;
    member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(conn.made.contains(thread), "made in the fresh sandbox");
    assert!(conn.tooled.contains(thread), "given its list of tools");
    assert!(turn.opening.is_some(), "opened whole");
    let earlier = turn.fork.as_ref().map(|f| f.earlier.clone()).unwrap_or_default();
    assert!(earlier.contains(said), "given the conversation so far: {earlier:?}");
    assert!(turn.fork.as_ref().is_some_and(|f| f.carryover), "given it as a fresh sandbox's, never as an edit");
    assert_eq!(hub.transcripts.view(thread).unwrap().last_seq, last, "its pieces from {} on were taken", old_last + 1);
    assert!(!hub.sandbox_links.needs_carryover(thread));
    member.done("thread.send", json!({ "thread": thread, "text": "And once more" }));
    let (again, last) = conn.run_turn(thread, "Once more.").await;
    member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(again.fork.is_none(), "never given the conversation again");
}

/// A hub that restarts while a thread's sandbox is being woken for a turn
/// not yet begun leaves that turn waiting for the wake: it is never taken
/// for one left open and cut short as away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_while_a_sandbox_wakes_never_cuts_the_turn_waiting_for_it() {
    let mut m = setup_many_with("sandbox-restart-waking", &[("Mock Cloud", CLOUD)], |config| config.node_away_ms = 300).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Woken late", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    drop(conn);
    wait_for("the dropped link to be seen", || m.hub.sandbox_links.live(&thread).is_none()).await;
    m.clock.advance(120_000);
    assert_eq!(m.hub.sandbox_links.reap_now().await, 1);
    // Its next turn wakes it, slowly; the hub restarts meanwhile.
    std::fs::write(m.provs[0].here.join("resume-wait"), "20").unwrap();
    m.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    wait_for("the wake to start", || m.hub.sandbox_links.binding(&thread).is_some_and(|b| b.state == BindingState::Waking)).await;
    assert_eq!(state_of(&mut m.member, &thread), "running");
    let mut m = m.restart().await;
    assert!(!m.hub.transcripts.view(&thread).unwrap().turn_open);
    // Well past the away wait: still waiting for its sandbox, never cut.
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    assert_eq!(state_of(&mut m.member, &thread), "running", "the turn waiting for the wake was cut short");
}

/// A thread whose idle sandbox the hub just put to sleep, sent a message
/// within the away wait of that sleep: its turn waits for the wake, and the
/// away check of the link the sleep closed never cuts it, however long the
/// wake takes. `advance` moves the hub's clock on between the sleep and the
/// message (0: the turn begins at the very time the link went, so only its
/// sandbox being woken spares it); `past_wait` moves it on past the away
/// wait as the turn begins, as a stalled hub would see it.
async fn wakes_within_the_away_wait(name: &str, advance: i64, past_wait: bool, resume_wait: &str) {
    let mut m = setup_many_with(name, &[("Mock Cloud", CLOUD)], |config| config.node_away_ms = 300).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Woken within the wait", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);

    // Idle past its time: put to sleep by the hub, its link closed.
    m.clock.advance(120_000);
    assert_eq!(m.hub.sandbox_links.reap_now().await, 1);
    conn.closed().await;
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping);
    m.clock.advance(advance);

    // A message at once: its wake outlasts the away wait of the sleep.
    std::fs::write(m.provs[0].here.join("resume-wait"), resume_wait).unwrap();
    m.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    if past_wait {
        m.clock.advance(1_000);
    }
    wait_for("the wake to start", || m.hub.sandbox_links.binding(&thread).is_some_and(|b| b.state == BindingState::Waking)).await;
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["state"], "running", "{row}");
    let turn = row["turn"].as_str().expect("its turn").to_owned();
    // Well past the away wait, still waking: never cut.
    tokio::time::sleep(Duration::from_millis(800)).await;
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["state"], "running", "the turn waiting for the wake was cut short: {row}");
    assert_eq!(row["turn"].as_str(), Some(turn.as_str()), "the same turn, never ended and begun again: {row}");
    assert!(row["last_turn"]["reason"].as_str().is_none_or(|why| !why.contains("could not be reached")), "{row}");

    // Woken: the very turn the message began runs there, and completes.
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Ran second.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["last_turn"]["turn"].as_str(), Some(turn.as_str()), "{row}");
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "nothing parked to run again: {row}");
    let said = told_of(&mut m.member, &thread);
    assert!(!said.iter().any(|text| text.contains("could not be reached")), "{said:?}");
}

/// A hub, a Claude Code thread idle in its cloud sandbox after a turn, and
/// an idle compaction of the hub's own begun there: its link, the number of
/// the compaction's start.
async fn compacting_in_a_sandbox(name: &str) -> (Many, ThreadId, Conn, u64) {
    const MODEL: &str = "test-model-sbx";
    let mut m = setup_many_with(name, &[("Mock Cloud", CLOUD)], |config| config.node_away_ms = 300).await;
    std::fs::write(m.provs[0].here.join("hub-compact"), "").unwrap();
    m.member.harness("claude-code");
    m.member.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    m.member.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": MODEL }] }, "accounts": ["Plain"] }));
    let thread: ThreadId = m.member.created("thread.create", json!({ "title": "Compacted there", "harness": "claude-code", "model": MODEL })).parse().unwrap();
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", m.provs[0].provider.id) }));
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let ended = m.member.thread(thread.as_str()).0["last_turn"]["at"].as_i64().expect("its last turn's end");
    // Asked for until it begins: on a busy machine the thread can be at rest
    // while the runner still has its turn as handed. An ask that comes then is
    // dropped, never kept, as is one that comes once it has begun.
    let ask = async {
        loop {
            m.hub.compact_standalone(&thread, ended, None);
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    };
    let compact = tokio::select! {
        compact = conn.until("the compaction", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }) => compact,
        () = ask => unreachable!("asked for until it begins"),
    };
    assert!(compact.compact.is_some(), "{}", compact.message.text);
    conn.send(&NodeFrame::Applied(Applied { id: compact.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, last + 1, started()))).await;
    wait_for("the compaction, open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq > last)).await;
    (m, thread, conn, last + 1)
}

/// A cloud sandbox whose link went under an idle compaction of the hub's
/// own, and stays gone past its away wait: a message sent before that is
/// over is dispatched to it, never held behind a compaction that is gone.
/// Once it is over the idle sandbox is put to sleep as any is, and a message
/// then wakes it. Either runs there as itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_reaches_a_sandbox_whose_link_went_under_an_idle_compaction() {
    for (name, after) in [("sandbox-compaction-gone-before", false), ("sandbox-compaction-gone-after", true)] {
        let (mut m, thread, conn, _) = compacting_in_a_sandbox(name).await;
        let here = m.provs[0].here.clone();
        drop(conn);
        wait_for("the dropped link to be seen", || m.hub.sandbox_links.live(&thread).is_none()).await;
        if after {
            wait_for("no turn left open", || m.hub.transcripts.view(&thread).is_some_and(|v| !v.turn_open)).await;
            assert_eq!(m.hub.transcripts.view(&thread).unwrap().outcome, Some(TurnOutcome::Completed), "{name}: its last turn ended as it did");
            m.clock.advance(120_000);
            assert_eq!(m.hub.sandbox_links.reap_now().await, 1, "{name}: idle, so put to sleep");
        }
        m.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
        let mut conn = m.provs[0].sandboxd.next().await;
        let next = conn.until("the message's turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
        assert!(next.compact.is_none() && next.message.text.contains("Second"), "{name}: {:?} {}", next.compact, next.message.text);
        assert!(!next.message.id.starts_with("again-"), "{name}: never a carry-on: {}", next.message.id);
        assert_eq!(lines(&here.join("resumes")).len(), usize::from(after), "{name}: woken where it slept");
        assert_eq!(state_of(&mut m.member, &thread), "running", "{name}");
    }
}

/// A cloud sandbox killed under an idle compaction of the hub's own: no turn
/// of the thread's failed, so nothing says one did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn killing_a_sandbox_under_an_idle_compaction_fails_no_turn() {
    let (mut m, thread, mut conn, _) = compacting_in_a_sandbox("sandbox-compaction-killed").await;
    let before = m.member.thread(thread.as_str()).0;
    m.member.done("sandbox.stop", json!({ "provider": m.provs[0].provider.id, "sandbox": conn.sandbox, "kill": true }));
    conn.closed().await;
    wait_for("no turn left open", || m.hub.transcripts.view(&thread).is_some_and(|v| !v.turn_open)).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let view = m.hub.transcripts.view(&thread).unwrap();
    assert_eq!((view.outcome, view.error), (Some(TurnOutcome::Completed), None));
    let row = m.member.thread(thread.as_str()).0;
    assert_eq!((&row["state"], &row["last_turn"]), (&before["state"], &before["last_turn"]), "{row}");
}

/// Zero-stall wake inside the away wait: a message sent just after the
/// hub put its idle sandbox to sleep begins a turn after the link went;
/// the link's away check never cuts it while the wake outlasts that wait,
/// and it completes once the sandbox is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_begun_after_its_idle_sandbox_slept_is_never_cut_by_the_sleeps_away_check() {
    wakes_within_the_away_wait("sandbox-wake-within-away", 50, false, "1.5").await;
}

/// A stale away check of the link an idle sleep closed, arriving while
/// the turn begun at that very time runs, its dispatch already waiting for
/// the sandbox it is waking (`waiting`, its binding Waking), the hub's
/// clock past the away wait: the turn was never on the link, so it is not
/// that link's to end, and it completes once woken. One whose dispatch the
/// check comes ahead of (its sandbox still asleep, nothing waiting) is
/// [`a_stalled_away_check_ahead_of_the_turns_dispatch_wakes_the_sandbox_rather_than_cutting_it`].
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_away_check_never_cuts_a_turn_whose_sandbox_is_being_woken() {
    wakes_within_the_away_wait("sandbox-stale-away-waking", 0, true, "2").await;
}

/// The away check of the link an idle sleep closed, dealt with by a stalled
/// hub after the record began the next turn and before that turn was
/// dispatched (a stall seen on a Linux node): its sandbox still asleep, nothing waiting
/// on it, the turn begun at the very time the link went, and the hub's
/// clock past the away wait. The turn was never on the link: never cut, it
/// is dispatched again from the check, wakes its sandbox once, and runs
/// there as the same turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stalled_away_check_ahead_of_the_turns_dispatch_wakes_the_sandbox_rather_than_cutting_it() {
    let mut m = setup_many_with("sandbox-stalled-away-check", &[("Mock Cloud", CLOUD)], |config| config.node_away_ms = 300).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Stalled ahead of its dispatch", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;

    // Idle past its time: put to sleep by the hub, its link closed, and its
    // going (with the away check it sets) dealt with before the stall.
    m.clock.advance(120_000);
    assert_eq!(m.hub.sandbox_links.reap_now().await, 1);
    conn.closed().await;
    wait_for("the link to be gone", || !m.hub.nodes.outbox().connected(&link)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    m.hub.settle().await;
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping);

    // The hub stalls past the away wait: the check waits for its runner.
    let release = m.hub.pause_runner().await;
    tokio::time::sleep(Duration::from_millis(450)).await;
    // The next message, and the record begins its turn (as the runner's
    // ask would) at the very time the link went: what tells the runner so
    // waits behind the check.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let wanted = TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false };
    m.hub.record.hub("stalled-turn-wanted", Command::HubTurnWanted(wanted)).await.expect("the turn begins");
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["state"], "running", "{row}");
    let turn = row["turn"].as_str().expect("its turn").to_owned();
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping, "never dispatched yet: {row}");
    m.clock.advance(1_000);
    let _ = release.send(());

    // Dealt with ahead of the turn's own dispatch: woken for, never cut.
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Ran second.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["last_turn"]["turn"].as_str(), Some(turn.as_str()), "the same turn, never ended and begun again: {row}");
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "nothing parked to run again: {row}");
    assert_eq!(lines(&m.provs[0].here.join("resumes")).len(), 1, "woken once, its two dispatches together");
    let said = told_of(&mut m.member, &thread);
    assert!(!said.iter().any(|text| text.contains("could not be reached")), "{said:?}");
}

/// A thread that ran in its sandbox once, put to sleep since: its link
/// kept, closed.
async fn asleep_after_a_turn(m: &mut Many, title: &str) -> ThreadId {
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(m, title, &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    m.clock.advance(120_000);
    assert_eq!(m.hub.sandbox_links.reap_now().await, 1);
    conn.closed().await;
    m.clock.advance(1_000);
    thread
}

/// `thread`'s turn once it runs in the record, said to wait for its
/// sandbox's wake.
async fn waiting_for_the_wake(m: &mut Many, thread: &ThreadId) -> String {
    wait_for("the turn to wait for the wake", || m.member.thread(thread.as_str()).0["sandbox_status"] == "waking").await;
    // Said a little before its binding is marked.
    wait_for("the wake to start", || m.hub.sandbox_links.binding(thread).is_some_and(|b| b.state == BindingState::Waking)).await;
    assert!(m.hub.transcripts.view(thread).unwrap().runner().is_some(), "its sandbox's link is kept while it sleeps");
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["state"], "running", "{row}");
    row["turn"].as_str().expect("its turn").to_owned()
}

/// A wake that lasts until [`let_it_wake`], however long the test takes.
fn hold_the_wake(m: &Many) {
    std::fs::write(m.provs[0].here.join("resume-gate"), "").unwrap();
}

/// Ends what [`hold_the_wake`] holds.
fn let_it_wake(m: &Many) {
    std::fs::remove_file(m.provs[0].here.join("resume-gate")).unwrap();
}

/// [`asleep_after_a_turn`], sent `text` while its wake is held
/// ([`hold_the_wake`]), and the turn that waits for it
/// ([`waiting_for_the_wake`]).
async fn asleep_then_sent(m: &mut Many, title: &str, text: &str) -> (ThreadId, String) {
    let thread = asleep_after_a_turn(m, title).await;
    hold_the_wake(m);
    m.member.done("thread.send", json!({ "thread": thread, "text": text }));
    let turn = waiting_for_the_wake(m, &thread).await;
    (thread, turn)
}

/// No turn is handed on `conn` for a while.
async fn hands_no_turn(conn: &mut Conn) {
    let handed = tokio::time::timeout(Duration::from_millis(2_000), conn.until("a turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.message.text.clone()) } else { None })).await;
    assert!(handed.is_err(), "the stopped turn was handed to its sandbox: {handed:?}");
}

/// A turn waiting for its slept sandbox to wake, stopped: nothing of it was
/// ever handed, so it ends interrupted at once, while the sandbox still
/// wakes, its message out of the queue. The sandbox coming back runs none
/// of it, and the thread's next message runs there as any does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_its_sandbox_wakes_ends_the_turn_and_it_never_runs() {
    let mut m = setup_many("sandbox-stop-waking", &[("Mock Cloud", CLOUD)]).await;
    let (thread, turn) = asleep_then_sent(&mut m, "Stopped mid-wake", "Second").await;
    m.member.done("thread.interrupt", json!({ "thread": thread }));
    wait_for("the turn to end", || state_of(&mut m.member, &thread) != "running").await;
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Waking, "ended without waiting for the wake");
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!((row["last_turn"]["turn"].as_str(), row["last_turn"]["how"].as_str()), (Some(turn.as_str()), Some("interrupted")), "{row}");
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "its message left the queue: {row}");
    assert!(row["sandbox_status"].is_null(), "no longer said to wait for its sandbox: {row}");
    assert!(kept_on_disk(&m, &thread).is_empty(), "no stop is kept for a turn that is over");

    // Woken all the same: nothing is handed on its link.
    let_it_wake(&m);
    let mut conn = m.provs[0].sandboxd.next().await;
    hands_no_turn(&mut conn).await;
    assert_ne!(state_of(&mut m.member, &thread), "running");

    m.member.done("thread.send", json!({ "thread": thread, "text": "Third" }));
    let (next, last) = conn.run_turn(&thread, "Ran third.").await;
    assert_eq!(next.message.text, "Third");
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(m.member.thread(thread.as_str()).0["last_turn"]["how"], "completed");
}

/// The same stop with a later message waiting behind the stopped one: only
/// the stopped turn's own message goes. The later one runs, alone, in a
/// turn of its own once the very same wake is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_its_sandbox_wakes_leaves_the_message_behind_it_to_run() {
    let mut m = setup_many("sandbox-stop-waking-queued", &[("Mock Cloud", CLOUD)]).await;
    let (thread, turn) = asleep_then_sent(&mut m, "Stopped with one behind", "Second").await;
    m.member.done("thread.send", json!({ "thread": thread, "text": "Third" }));
    m.member.done("thread.interrupt", json!({ "thread": thread }));
    wait_for("the stopped turn to end", || m.member.thread(thread.as_str()).0["last_turn"]["turn"].as_str() == Some(turn.as_str())).await;
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(!row["queued"].to_string().contains("Second"), "{row}");

    let_it_wake(&m);
    let mut conn = m.provs[0].sandboxd.next().await;
    let (next, last) = conn.run_turn(&thread, "Ran third.").await;
    assert_eq!(next.message.text, "Third", "the stopped message never runs, nor is it folded into the next");
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(lines(&m.provs[0].here.join("resumes")).len(), 1, "woken once for both");
}

/// The turn stopped mid-wake was for a notice of the hub's own (a wake that
/// came due): the notice is never lost to the stop. It stays at the head of
/// the queue, held: the sandbox coming back runs nothing by itself, and the
/// member's next message has it told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_its_sandbox_wakes_keeps_a_notice_of_the_hubs_until_the_member_acts() {
    let mut m = setup_many("sandbox-stop-waking-notice", &[("Mock Cloud", CLOUD)]).await;
    let thread = asleep_after_a_turn(&mut m, "Stopped with a notice").await;
    hold_the_wake(&m);
    m.member.done("wake.set", json!({ "target": { "kind": "thread", "thread": thread }, "due_at": m.clock.now() + 100 }));
    m.clock.advance(1_000);
    let turn = waiting_for_the_wake(&mut m, &thread).await;
    let (row, _) = m.member.thread(thread.as_str());
    let notice = row["queued"][0]["id"].as_str().unwrap_or_default().to_owned();
    assert!(notice.starts_with("wake:"), "the wake's notice heads the queue: {row}");

    m.member.done("thread.interrupt", json!({ "thread": thread }));
    wait_for("the turn to end", || state_of(&mut m.member, &thread) != "running").await;
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!((row["last_turn"]["turn"].as_str(), row["last_turn"]["how"].as_str()), (Some(turn.as_str()), Some("interrupted")), "{row}");
    assert_eq!(row["queued"][0]["id"], notice.as_str(), "never lost: {row}");

    let_it_wake(&m);
    let mut conn = m.provs[0].sandboxd.next().await;
    hands_no_turn(&mut conn).await;
    assert_eq!(m.member.thread(thread.as_str()).0["queued"][0]["id"], notice.as_str(), "still held");

    m.member.done("thread.send", json!({ "thread": thread, "text": "Carry on" }));
    let (next, _) = conn.run_turn(&thread, "Told.").await;
    assert!(next.message.text.contains("Your wake"), "{}", next.message.text);
}

/// A stop of a turn that waits for its sandbox's wake, kept on disk as the
/// hub stopped before it was dealt with. The hub that starts again hands
/// nothing of that turn to the sandbox once it is back: the turn was never
/// there to be stopped, so it ends as the kept stop is met, and the
/// thread's next message runs. The stop itself goes from the disk once the
/// sandbox is linked again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_kept_across_a_restart_ends_a_turn_still_waiting_for_its_sandbox() {
    let mut m = setup_many("sandbox-stop-waking-restart", &[("Mock Cloud", CLOUD)]).await;
    // The first hub's wake outlives it here, where both run in one process:
    // it never lands within the test, so the sandbox's only link is the
    // second hub's. That one wakes it quickly.
    let here = m.provs[0].here.clone();
    std::fs::write(here.join("resume-wait"), "60").unwrap();
    let (thread, turn) = asleep_then_sent(&mut m, "Stopped as the hub restarts", "Second").await;
    wait_for("the first hub's wake to take its time", || lines(&here.join("resume-calls")).len() == 1).await;
    std::fs::write(here.join("resume-wait"), "0.3").unwrap();
    let_it_wake(&m);
    let orders = rusqlite::Connection::open(m.config.transcripts_path()).unwrap();
    orders
        .execute(
            "INSERT INTO pending_node_order (frame_id, thread, turn, kind, order_id) VALUES (?1, ?2, ?3, 'interrupt', 'stop-kept')",
            rusqlite::params![format!("interrupt:{thread}:stop-kept"), thread.to_string(), turn],
        )
        .unwrap();
    drop(orders);
    assert_eq!(kept_on_disk(&m, &thread).len(), 1);

    let mut m = m.restart().await;
    wait_for("the stopped turn to end", || m.member.thread(thread.as_str()).0["last_turn"]["turn"].as_str() == Some(turn.as_str())).await;
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "its message left the queue: {row}");

    m.member.done("thread.send", json!({ "thread": thread, "text": "Third" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (next, _) = conn.run_turn(&thread, "Ran third.").await;
    assert_eq!(next.message.text, "Third", "the stopped message never runs, nor is it folded into the next");
    wait_for("the stop to be done with", || kept_on_disk(&m, &thread).is_empty()).await;
}

/// Its sandbox let go while asleep (its snapshot gone), so the next turn
/// makes it a fresh one: the conn of its first sandbox closed, and the
/// fresh one the provider makes next.
async fn let_go_while_asleep(m: &mut Many, at: usize, conn: Conn) {
    let mut conn = conn;
    m.clock.advance(120_000);
    assert!(m.hub.sandbox_links.reap_now().await >= 1);
    conn.closed().await;
    std::fs::write(m.provs[at].here.join("expire"), "").unwrap();
}

/// A sandbox whose `pill-node` does not honour the hub's sequence bases
/// (`thread_bases`) is refused for a thread that already said something:
/// it would number from 1 again, over pieces the hub has. A thread that
/// never ran may run there, and a sandbox that honours them is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_too_old_to_number_on_is_refused_for_a_thread_that_already_ran() {
    let mut m = setup_many("sandbox-thread-bases", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let (links, provider) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone());
    let older = m.provs[0].here.join("no-thread-bases");

    // A thread that never ran: nothing to number on from, so an older one
    // takes it.
    std::fs::write(&older, "").unwrap();
    let new = thread_at(&mut m, "Never ran", &at);
    let (_, conn) = ensure_at(&mut m, &new, &[0], EnsureOpts::default(), 0).await;
    assert_eq!(conn.have.iter().find(|a| a.thread == new).map(|a| a.seq), Some(0), "named, with nothing to number on from: {:?}", conn.have);
    let new_box = conn.sandbox.clone();
    drop(conn);
    std::fs::remove_file(&older).unwrap();

    // One that ran, then given a fresh sandbox by an older pill-node.
    let thread = thread_at(&mut m, "Ran before", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let_go_while_asleep(&mut m, 0, conn).await;
    std::fs::write(&older, "").unwrap();
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("too old to go on with a thread that already ran") && why.contains(THREAD_BASES_FEATURE) && why.contains("update the sandbox's image"), "{why}");
    assert!(m.provs[0].sandboxd.conns.try_recv().is_err(), "never welcomed");
    assert_eq!(m.hub.transcripts.view(&thread).unwrap().last_seq, last, "nothing of the thread was taken from it");
    // The sandbox made for it is let go at once: destroyed, its binding
    // gone, never left wedged in the making.
    assert!(links.binding(&thread).is_none(), "{:?}", links.binding(&thread));
    assert_eq!(boxes(&m.provs[0].here), vec![new_box.clone()], "no sandbox of the thread's left running");
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 3);

    // Its image updated: taken, and welcomed with where the thread is.
    std::fs::remove_file(&older).unwrap();
    let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert_eq!(conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq), Some(last));
    assert!(links.needs_carryover(&thread));
}

/// A fresh sandbox is told to make its thread even when the hub holds that
/// it was made (a hub that stopped before it noted otherwise): the turn
/// never reaches a sandbox that has no such thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_sandbox_always_makes_its_thread_whatever_the_hub_last_noted() {
    let mut m = setup_many("sandbox-carryover-create", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Made again", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let_go_while_asleep(&mut m, 0, conn).await;
    let (_, mut conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert!(m.hub.sandbox_links.needs_carryover(&thread));
    // What the fresh sandbox's making noted, lost (not kept on disk).
    m.hub.transcripts.set(&thread, Meta::Created(true));
    let old_last = m.hub.transcripts.view(&thread).unwrap().last_seq;
    m.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    goes_on_in_a_fresh_sandbox(&mut conn, &mut m.member, &m.hub, &thread, old_last, "You: Ran first.").await;
}

/// A turn whose sandbox was lost under it, said to be cut by the fresh
/// sandbox made for the thread, goes on as a carry-on: the first turn there,
/// given the conversation so far, once; the turns after go on from that
/// sandbox's own session, never given it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_that_is_a_fresh_sandboxs_first_turn_ends_its_carryover() {
    let mut m = setup_many("sandbox-again-carryover", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Lost mid-turn", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    conn.send(&NodeFrame::Entry(text_piece(&thread, seq + 1, 1, false, "Halfway there."))).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq > seq)).await;
    // Its sandbox lost under the open turn: the hub dials again, finds it
    // gone, and makes the thread a fresh one.
    let lost = conn.sandbox.clone();
    std::fs::remove_dir_all(m.provs[0].here.join("boxes").join(&lost)).unwrap();
    drop(conn);
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_ne!(conn.sandbox, lost, "a fresh sandbox");
    let links = m.hub.sandbox_links.clone();
    assert!(links.needs_carryover(&thread));
    // The fresh sandbox says the turn was cut under it: run again, as a
    // carry-on, its first turn there.
    let base = conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq).expect("welcomed with where the thread is");
    let cut = pill_proto::wire::TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("the sandbox was lost".into()), how: Some(pill_proto::wire::TurnEnd::Cut), grant: None, prompt_persisted: false, turn_id: None };
    conn.send(&NodeFrame::Entry(mark_piece(&thread, base + 1, cut))).await;
    let again = conn.until("the carry-on", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    assert!(again.message.id.starts_with("again-"), "the cut turn's carry-on: {}", again.message.id);
    assert!(conn.made.contains(&thread), "made in the fresh sandbox");
    let fork = again.fork.clone().expect("given the conversation so far");
    assert!(fork.carryover && fork.earlier.contains("Halfway there."), "{fork:?}");
    conn.send(&NodeFrame::Applied(Applied { id: again.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    wait_for("the carry-on to end its carryover", || !links.needs_carryover(&thread)).await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, base + 2, started()))).await;
    let last = end_turn(&mut conn, &thread, base + 2).await;
    conn.have = vec![Ack { thread: thread.clone(), seq: last }];
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    // The next turn there goes on from the sandbox's own session.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Next" }));
    let (next, _) = conn.run_turn(&thread, "Next done.").await;
    assert!(next.fork.is_none(), "never given the conversation again: {:?}", next.fork);
}

/// A provider removed while it makes a thread's sandbox: the sandbox made
/// there is let go at once (none left running at a provider that is
/// going), the thread's sandbox is made at the next provider, and the
/// removal never destroys that new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_provider_removed_while_it_makes_a_sandbox_keeps_none_and_never_takes_the_next_ones() {
    let mut m = setup_many("sandbox-removed-mid-create", &[("Slow Cloud", CLOUD), ("Mock Cloud", CLOUD)]).await;
    let links = m.hub.sandbox_links.clone();
    let (slow, next) = (m.provs[0].provider.clone(), m.provs[1].provider.clone());
    std::fs::write(m.provs[0].here.join("create-wait"), "2").unwrap();
    let thread = thread_at(&mut m, "Caught between", "sandbox:auto");
    let (l, t, c) = (links.clone(), thread.clone(), vec![slow.clone(), next.clone()]);
    let made = tokio::spawn(async move { l.ensure_ready(&t, &c, EnsureOpts::default()).await });
    wait_for("its sandbox to be in the making at the first", || links.binding(&thread).is_some_and(|b| b.provider == slow.id && b.state == BindingState::Creating)).await;
    let first_link = links.binding(&thread).unwrap().link;
    // The provider goes while `create` runs there.
    let (l, p) = (links.clone(), slow.clone());
    let removed = tokio::spawn(async move { l.provider_removed(&p).await });
    let _conn = m.provs[1].sandboxd.next().await;
    let link = made.await.unwrap().expect("made at the next provider");
    removed.await.unwrap();
    let b = links.binding(&thread).expect("the thread keeps its new sandbox");
    assert_eq!((&b.provider, &b.link), (&next.id, &link));
    assert_ne!(b.link, first_link);
    // The one made at the going provider: destroyed, none left there.
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1);
    let left = std::fs::read_dir(m.provs[0].here.join("boxes")).map(|d| d.count()).unwrap_or(0);
    assert_eq!(left, 0, "nothing left running at the provider that went");
    assert_eq!(lines(&m.provs[0].here.join("destroyed")).len(), 1);
    // The new one, at the next provider, untouched by the removal.
    assert!(lines(&m.provs[1].here.join("destroyed")).is_empty(), "the removal destroyed the thread's new sandbox");
    assert!(links.live(&thread).is_some());
}

/// A provider whose sandboxes each run a real `pill-node sandbox-server`
/// (from `bin`, beside the plugin), each in a folder of its own with its own
/// home (so its own empty `store.db`), engine port and prompt log, all on
/// the one port the hub gives (`server-port`). Its `exec` runs what the hub
/// asks, the bootstrap, there, in a session of its own, as a sandbox
/// elsewhere is: the hub ends the plugin's own process group once a call
/// returns, never what runs in the sandbox. `destroy` ends its processes.
#[cfg(target_os = "linux")]
const REAL_NODE_PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
gone() { echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; }
case "$c" in
describe) echo '{"api":1,"name":"Real Node Cloud","create":["project","ttl"],"fields":{"live_sandboxes":true},"capabilities":{"endpoint":true}}' ;;
create) n="sb-$$"; mkdir -p "$root/$n/home"; k=$(( $(cat "$here/made" 2>/dev/null | wc -l) + 1 ))
  cp "$here/engine-port-$k" "$root/$n/engine-port"; echo running > "$root/$n/state"; echo "$n" >> "$here/made"
  echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; [ -d "$root/$1" ] || gone; echo "{\"id\":\"$1\",\"state\":\"$(cat "$root/$1/state")\"}" ;;
endpoint) shift; [ -d "$root/$1" ] || gone; p=$(cat "$here/server-port"); echo "{\"url\":\"http://127.0.0.1:$p/\",\"port\":$p,\"public\":false}" ;;
exec) shift; id="$1"; shift; [ -d "$root/$id" ] || exit 1; cd "$root/$id" || exit 1
  HOME="$root/$id/home" PILL_SANDBOX_HOME="$root/$id/home/.pill" PILL_SANDBOX_RESERVED_PORTS="$root/$id/reserved-ports" PILL_ENGINE_PORT="$(cat "$root/$id/engine-port")" PILL_HEARTBEAT_MS=500 \
  ZERON_MOCK_PROMPT_LOG="$root/$id/prompts.jsonl" ZERON_MOCK_DELAY_MS=5 PATH="$(cat "$here/bin"):$PATH" exec setsid -w "$@" ;;
destroy) shift; pkill -f "$root/$1/" >/dev/null 2>&1; rm -rf "$root/$1"; echo "$1" >> "$here/destroyed"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
list) echo '{"sandboxes":[],"next":null}' ;;
count) echo '{"active":0}' ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

/// Waits for the thread to be at rest past `after`; failing, says how the
/// thread stands and what each real sandbox server logged.
#[cfg(target_os = "linux")]
async fn real_at_rest(m: &mut Many, here: &Path, thread: &str, after: u64, within: Duration) {
    let until = tokio::time::Instant::now() + within;
    loop {
        let (row, hub) = m.member.thread(thread);
        if row["state"] == "warm" && hub["turn_open"] == false && hub["ended_seq"].as_u64().unwrap_or(0) > after {
            return;
        }
        if tokio::time::Instant::now() > until {
            let mut logs = String::new();
            for entry in std::fs::read_dir(here.join("boxes")).into_iter().flatten().flatten() {
                let log = std::fs::read_to_string(entry.path().join("home/.pill/sandbox-server.log")).unwrap_or_default();
                let tail: Vec<&str> = log.lines().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect();
                let listed = std::process::Command::new("ls").arg("-laR").arg(entry.path()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
                logs.push_str(&format!("--- {} ---\n{listed}\n{}\n", entry.path().display(), tail.join("\n")));
            }
            panic!("thread {thread} never at rest: {row}\n{hub}\n{logs}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Ends every process a real-node provider's sandboxes left, however the
/// test ends.
#[cfg(target_os = "linux")]
struct EndsBoxes(PathBuf);

#[cfg(target_os = "linux")]
impl Drop for EndsBoxes {
    fn drop(&mut self) {
        let _ = std::process::Command::new("pkill").arg("-f").arg(self.0.join("boxes")).status();
    }
}

/// With a real `pill-node`: a thread runs a turn in its sandbox; the
/// sandbox is lost and the next turn runs in a fresh one, a new
/// `pill-node sandbox-server` with an empty store. The hub's welcome gives
/// it where the thread is (`have`), kept as its `thread_bases`: the
/// thread's pieces go on numbered from there, every one taken once, none
/// twice; and its harness is given the conversation so far, as a thread
/// going on in a fresh sandbox, its message never the member's edit.
///
/// Needs the node's program (`PILL_NODE_BIN=/path/to/pill-node cargo test
/// -p pill-hub --test sandboxes sandbox_threads::a_real_node -- --ignored`).
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
async fn a_real_node_rebuilt_from_nothing_numbers_on_and_carries_the_conversation() {
    let bin = common::node_program();
    let server_port = free_port();
    let real = Mock { isolated: false, closed_inbound: None, inbound_modes: None, script: Some(REAL_NODE_PLUGIN) };
    let mut m = setup_many_with("sandbox-real-node", &[("Real Node Cloud", real)], |config| config.sandbox_port = server_port).await;
    let here = m.provs[0].here.clone();
    let _ends = EndsBoxes(here.clone());
    std::fs::write(here.join("server-port"), server_port.to_string()).unwrap();
    std::fs::write(here.join("bin"), bin.parent().unwrap().display().to_string()).unwrap();
    for k in 1..=4 {
        std::fs::write(here.join(format!("engine-port-{k}")), free_port().to_string()).unwrap();
    }
    // Its harness sends its model requests through the gateway, as one on
    // an API provider or pill-router does: a real sandbox server refuses a
    // turn of one that would run on a sign-in kept on a computer.
    m.member.done("harness.add", json!({ "name": STAND_IN, "version": "1", "settings": { "env.PILL_MODELS_AT": "{address}" } }));
    let thread = m.member.created("thread.create", json!({ "title": "Real", "harness": STAND_IN }));
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", m.provs[0].provider.id) }));
    let thread_id = ThreadId::parse(&thread).unwrap();
    let slow = Duration::from_secs(120);

    // A first turn, in the first sandbox.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Remember the word heliotrope" }));
    real_at_rest(&mut m, &here, &thread, 0, slow).await;
    let first_box = lines(&here.join("made"))[0].clone();
    let old_last = m.hub.transcripts.view(&thread_id).unwrap().last_seq;
    assert!(old_last > 0);

    // The sandbox is lost whole: its server ended and its folder gone.
    let _ = std::process::Command::new("pkill").arg("-f").arg(here.join("boxes").join(&first_box)).status();
    std::fs::remove_dir_all(here.join("boxes").join(&first_box)).unwrap();
    let links = m.hub.sandbox_links.clone();
    wait_for("the lost link to be seen", || links.live(&thread_id).is_none()).await;

    // The next turn: a fresh sandbox, a new pill-node with nothing of it.
    m.member.done("thread.send", json!({ "thread": thread, "text": "What was the word?" }));
    real_at_rest(&mut m, &here, &thread, old_last, slow).await;
    let made = lines(&here.join("made"));
    assert_eq!(made.len(), 2, "{made:?}");
    let second_box = made[1].clone();
    assert_ne!(second_box, first_box);
    let view = m.hub.transcripts.view(&thread_id).unwrap();
    assert!(view.last_seq > old_last, "it numbered on: {} after {old_last}", view.last_seq);
    // Every piece once, in order, from the first: none said twice.
    let pieces = m.hub.transcripts.read_before(&thread_id, u64::MAX, 10_000).unwrap();
    let seqs: Vec<u64> = pieces.iter().map(|p| p.seq).collect();
    assert_eq!(seqs, (1..=view.last_seq).collect::<Vec<_>>(), "no gap and no collision");
    assert!(!links.needs_carryover(&thread_id));
    // Its harness was given the conversation so far, as a fresh sandbox's.
    let prompts = std::fs::read_to_string(here.join("boxes").join(&second_box).join("prompts.jsonl")).unwrap_or_default();
    let first: serde_json::Value = serde_json::from_str(prompts.lines().next().expect("a run in the fresh sandbox")).unwrap();
    let prompt = first["prompt"].as_str().unwrap_or_default();
    assert!(prompt.contains("This thread goes on in a fresh sandbox"), "{prompt}");
    assert!(prompt.contains("heliotrope") && prompt.contains("New message:") && prompt.contains("What was the word?"), "{prompt}");
    assert!(!prompt.contains("edited message"), "{prompt}");
}

/// The sandboxes a stand-in provider holds now.
fn boxes(here: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(here.join("boxes")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// A sandbox that already ran a thread keeps it in its own store: woken
/// again with a `pill-node` of the hub's own release that does not say
/// `thread_bases` (an older node in what it speaks, not in its release: one
/// of an older release is upgraded, see
/// [`a_sandbox_server_older_than_the_hub_is_upgraded_in_place_before_its_next_turn`]),
/// it goes on numbering from there, and is never refused for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_pill_node_keeps_running_the_thread_it_already_holds() {
    let mut m = setup_many("sandbox-older-node-keeps", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Ran here", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let first_box = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    m.clock.advance(120_000);
    assert_eq!(m.hub.sandbox_links.reap_now().await, 1);
    conn.closed().await;
    // Its image never said `thread_bases`: woken, it is taken all the same.
    std::fs::write(m.provs[0].here.join("no-thread-bases"), "").unwrap();
    m.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, first_box, "the same sandbox, woken");
    assert_eq!(conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq), Some(last));
    let (turn, next_last) = conn.run_turn(&thread, "Ran second.").await;
    m.member.at_rest(thread.as_str(), next_last - 1, WITHIN);
    assert!(turn.fork.is_none(), "its own session goes on");
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1, "never made again");
}

/// A fresh sandbox made for a thread that already ran, at a provider whose
/// image is too old to go on with it, is let go at once and the thread's
/// sandbox made at the next provider, whose image can.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_sandbox_too_old_to_go_on_is_let_go_and_the_next_provider_tried() {
    let mut m = setup_many("sandbox-too-old-failover", &[("Old Image", CLOUD), ("Mock Cloud", CLOUD)]).await;
    let thread = thread_at(&mut m, "Ran at the first", "sandbox:auto");
    let (old, next) = (m.provs[0].provider.clone(), m.provs[1].provider.clone());
    let (_, mut conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 0).await;
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let_go_while_asleep(&mut m, 0, conn).await;
    std::fs::write(m.provs[0].here.join("no-thread-bases"), "").unwrap();
    let (_, conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 1).await;
    assert_eq!(conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq), Some(last), "welcomed with where the thread is");
    let b = m.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((b.provider, b.state, b.fresh), (next.id.clone(), BindingState::Running, true));
    assert!(boxes(&m.provs[0].here).is_empty(), "none left at {}", old.name);
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 2, "made there fresh once, and let go");
    assert_eq!(lines(&m.provs[0].here.join("destroyed")).len(), 2);
}

/// A sandbox woken (running at its provider) and then not reached stays
/// running in the hub's eyes: the reaper stops it once idle, and the next
/// turn reaches it rather than waking it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_woken_but_not_reached_stays_running_for_the_reaper() {
    let mut m = setup_many("sandbox-woken-unreached", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let (links, provider) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone());
    let thread = thread_at(&mut m, "Woken, not reached", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let first_box = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    m.clock.advance(120_000);
    assert_eq!(links.reap_now().await, 1);
    conn.closed().await;
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Sleeping);
    // Woken, its endpoint not to be had: running all the same.
    std::fs::write(m.provs[0].here.join("no-endpoint"), "").unwrap();
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("no endpoint now"), "{why}");
    assert_eq!(lines(&m.provs[0].here.join("resumes")), vec![first_box.clone()]);
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Running, "it runs at its provider");
    // Idle past its time: the reaper stops it.
    std::fs::remove_file(m.provs[0].here.join("no-endpoint")).unwrap();
    m.clock.advance(120_000);
    assert_eq!(links.reap_now().await, 1);
    assert_eq!(lines(&m.provs[0].here.join("stops")), vec![first_box.clone(), first_box.clone()]);
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Sleeping);
}

/// A thread's sandbox made for it and never yet given a turn, its link
/// dropped: bound, running at its provider, nothing of the thread's in it.
async fn bound_and_dropped(m: &mut Many, thread: &ThreadId, at: usize) -> String {
    let (_, conn) = ensure_at(m, thread, &[at], EnsureOpts::default(), at).await;
    let sandbox = conn.sandbox.clone();
    drop(conn);
    let links = m.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(thread).is_none()).await;
    assert!(m.hub.transcripts.view(thread).is_none_or(|v| v.last_seq == 0 && !v.turn_open), "no turn ever ran in it");
    sandbox
}

/// A virgin thread's sandbox (nothing ever run in it) that runs at its only
/// provider but whose endpoint is wedged: one failed reach is borne, and at
/// the next it is let go for a fresh one there, never tried for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wedged_virgin_sandbox_is_replaced_after_repeated_endpoint_failures_on_single_provider() {
    let mut m = setup_many("sandbox-wedged-virgin", &[("Mock Cloud", CLOUD)]).await;
    let (links, provider, here) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone(), m.provs[0].here.clone());
    let at = format!("sandbox:{}", provider.id);
    let thread = thread_at(&mut m, "Wedged, never started", &at);
    let first_box = bound_and_dropped(&mut m, &thread, 0).await;
    std::fs::write(here.join("boxes").join(&first_box).join("no-endpoint"), "").unwrap();

    // Once: borne, kept where it is.
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("no endpoint now"), "{why}");
    assert_eq!(links.binding(&thread).unwrap().sandbox_id, first_box, "one blip is borne");
    assert!(!lines(&here.join("destroyed")).contains(&first_box), "not destroyed on one blip");

    // Twice in a row: let go, and a fresh one made and reached.
    let (link, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert_ne!(conn.sandbox, first_box, "a fresh sandbox");
    assert!(lines(&here.join("destroyed")).contains(&first_box), "the wedged one is destroyed");
    let b = links.binding(&thread).unwrap();
    assert_eq!((b.sandbox_id.clone(), b.link.clone(), b.state), (conn.sandbox.clone(), link, BindingState::Running));
    assert_eq!(lines(&here.join("created-args")).len(), 2);
    assert_eq!(boxes(&here), vec![conn.sandbox.clone()]);
}

/// Under `sandbox:auto`, a virgin thread's wedged sandbox is let go at its
/// provider and the thread's made at another usable one first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wedged_virgin_sandbox_fails_over_to_another_healthy_provider_under_auto() {
    let mut m = setup_many("sandbox-wedged-virgin-failover", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let links = m.hub.sandbox_links.clone();
    let thread = thread_at(&mut m, "Wedged at the second", "sandbox:auto");
    let first_box = bound_and_dropped(&mut m, &thread, 1).await;
    std::fs::write(m.provs[1].here.join("boxes").join(&first_box).join("no-endpoint"), "").unwrap();
    let candidates = [m.provs[0].provider.clone(), m.provs[1].provider.clone()];

    let why = links.ensure_ready(&thread, &candidates, EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("no endpoint now"), "{why}");
    let b = links.binding(&thread).unwrap();
    assert_eq!((b.provider.clone(), b.sandbox_id.clone()), (m.provs[1].provider.id.clone(), first_box.clone()), "one blip is borne");
    assert!(lines(&m.provs[0].here.join("created-args")).is_empty(), "never made elsewhere on one blip");

    let (_, conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 0).await;
    assert!(lines(&m.provs[1].here.join("destroyed")).contains(&first_box), "the wedged one is destroyed");
    let b = links.binding(&thread).unwrap();
    assert_eq!((b.provider.clone(), b.sandbox_id.clone(), b.state), (m.provs[0].provider.id.clone(), conn.sandbox.clone(), BindingState::Running));
    assert_eq!(lines(&m.provs[1].here.join("created-args")).len(), 1, "never made again at the wedged provider");
    assert_eq!(links.bindings().len(), 1);
}

/// A sandbox a turn ran in is never let go for not being reached, however
/// many times in a row: its files are kept, and it is reached again once
/// it can be.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_with_completed_turns_is_never_auto_destroyed_on_repeated_endpoint_failures() {
    let mut m = setup_many("sandbox-wedged-with-work", &[("Mock Cloud", CLOUD)]).await;
    let (links, provider, here) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone(), m.provs[0].here.clone());
    let at = format!("sandbox:{}", provider.id);
    let thread = thread_at(&mut m, "Has work in it", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let first_box = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    m.clock.advance(120_000);
    assert_eq!(links.reap_now().await, 1);
    conn.closed().await;
    std::fs::write(here.join("boxes").join(&first_box).join("no-endpoint"), "").unwrap();

    for n in 1..=3 {
        let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
        assert!(why.contains("no endpoint now"), "reach {n}: {why}");
        assert_eq!(links.binding(&thread).unwrap().sandbox_id, first_box, "reach {n}: kept where its files are");
    }
    assert!(!lines(&here.join("destroyed")).contains(&first_box), "never destroyed");
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");

    std::fs::remove_file(here.join("boxes").join(&first_box).join("no-endpoint")).unwrap();
    let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert_eq!(conn.sandbox, first_box, "reached again where it was");
}

/// A binding left as still being made, its sandbox running but never to be
/// reached: never once reached, so let go at once and a fresh one made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_creating_binding_left_over_is_expired_and_reprovisioned_on_connect_failure() {
    let mut m = setup_many("sandbox-wedged-creating", &[("Mock Cloud", CLOUD)]).await;
    let (links, provider, here) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone(), m.provs[0].here.clone());
    let at = format!("sandbox:{}", provider.id);
    let thread = thread_at(&mut m, "Left in the making", &at);
    let first_box = bound_and_dropped(&mut m, &thread, 0).await;
    let mut b = links.binding(&thread).unwrap();
    b.state = BindingState::Creating;
    links.put_binding_for_tests(&b).unwrap();
    std::fs::write(here.join("boxes").join(&first_box).join("no-endpoint"), "").unwrap();

    let (link, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert_ne!(conn.sandbox, first_box, "a fresh sandbox");
    assert!(lines(&here.join("destroyed")).contains(&first_box), "the one left in the making is destroyed");
    let b = links.binding(&thread).unwrap();
    assert_eq!((b.sandbox_id.clone(), b.link.clone(), b.state), (conn.sandbox.clone(), link, BindingState::Running));
    assert_eq!(lines(&here.join("created-args")).len(), 2);
    assert_eq!(boxes(&here), vec![conn.sandbox.clone()]);
}

/// A sandbox handed a turn whose start was never heard may already run it
/// (F3): never taken for virgin, so never let go for not being reached,
/// however many times in a row; reached again where it is once it can be.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_handed_a_turn_never_begun_is_never_auto_destroyed_on_repeated_endpoint_failures() {
    let mut m = setup_many("sandbox-wedged-handed", &[("Mock Cloud", CLOUD)]).await;
    let (links, provider, here) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone(), m.provs[0].here.clone());
    let at = format!("sandbox:{}", provider.id);
    let thread = thread_at(&mut m, "Handed, never begun", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let first_box = conn.sandbox.clone();
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    assert_eq!(&turn.thread, &thread);
    // Handed, its start never heard: nothing of it written.
    let handed = |v: &pill_hub::transcripts::ThreadView| !v.sent.is_empty() || v.pending_recovery.is_some();
    wait_for("the message, kept as handed", || m.hub.transcripts.view(&thread).is_some_and(|v| handed(&v))).await;
    std::fs::write(here.join("boxes").join(&first_box).join("no-endpoint"), "").unwrap();
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    let view = m.hub.transcripts.view(&thread).unwrap();
    assert!(view.last_seq == 0 && !view.turn_open && view.started_seq == 0 && handed(&view), "handed, never begun: {view:?}");

    for n in 1..=3 {
        let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
        assert!(why.contains("no endpoint now"), "reach {n}: {why}");
        assert_eq!(links.binding(&thread).unwrap().sandbox_id, first_box, "reach {n}: kept where its turn may run");
    }
    assert!(!lines(&here.join("destroyed")).contains(&first_box), "never destroyed");
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");

    // Reachable again: reached where it is (by the turn's own wake, or this).
    std::fs::remove_file(here.join("boxes").join(&first_box).join("no-endpoint")).unwrap();
    let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert_eq!(conn.sandbox, first_box, "reached again where it was");
    assert!(!lines(&here.join("destroyed")).contains(&first_box));
}

/// A member's wake from Settings and a dropped link's redial never let a
/// wedged virgin sandbox go, however many times they fail, and never count
/// toward a turn's: only a turn's own reaches do.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wedged_virgin_sandbox_is_never_let_go_by_a_members_wake_or_a_dropped_links_redial() {
    let mut m = setup_many("sandbox-wedged-wake-redial", &[("Mock Cloud", CLOUD)]).await;
    let (links, provider, here) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone(), m.provs[0].here.clone());
    let at = format!("sandbox:{}", provider.id);
    let thread = thread_at(&mut m, "Wedged, woken and redialled", &at);
    let first_box = bound_and_dropped(&mut m, &thread, 0).await;
    std::fs::write(here.join("boxes").join(&first_box).join("no-endpoint"), "").unwrap();
    let kept = |what: &str| {
        assert_eq!(links.binding(&thread).unwrap().sandbox_id, first_box, "{what}: kept");
        assert!(!lines(&here.join("destroyed")).contains(&first_box), "{what}: never destroyed");
        assert_eq!(lines(&here.join("created-args")).len(), 1, "{what}: never made again");
    };

    for n in 1..=3 {
        let said = links.wake_sandbox(&provider, &first_box).await.expect("the thread's sandbox");
        let unwoken = said.unwrap_err();
        assert!(!unwoken.transient, "wake {n}: a failure, not a passing one: {unwoken:?}");
        let why = unwoken.why;
        assert!(why.contains("no endpoint now"), "wake {n}: {why}");
        kept(&format!("wake {n}"));
    }
    for n in 1..=3 {
        let why = links.redial_for_tests(&thread, &provider, EnsureOpts::default()).await.unwrap_err();
        assert!(why.contains("no endpoint now"), "redial {n}: {why}");
        kept(&format!("redial {n}"));
    }

    // Neither counted: a turn's first failed reach is still borne, its next
    // lets it go for a fresh one.
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("no endpoint now"), "{why}");
    kept("the turn's first reach");
    let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert_ne!(conn.sandbox, first_box, "a fresh sandbox at the turn's second reach");
    assert!(lines(&here.join("destroyed")).contains(&first_box));
}

/// A woken sandbox whose server neither its snapshot nor systemd brought
/// back is bootstrapped after a brief dial, never after a quarter of the
/// wake's time (105 s of the default 420 s) of dials into a dead port: the
/// turn reaches it in seconds, the secret put in again over `exec`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_woken_sandbox_whose_server_did_not_come_back_is_bootstrapped_at_once() {
    let mut m = setup_many("sandbox-woken-cold", &[("Mock Cloud", CLOUD)]).await;
    assert_eq!(m.config.sandbox_wake_ms, 420_000, "the default wake: its quarter is 105 s");
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let links = m.hub.sandbox_links.clone();
    let thread = thread_at(&mut m, "Woken cold", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let first_box = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(lines(&m.provs[0].here.join("execs")), vec![first_box.clone()]);
    m.clock.advance(120_000);
    assert_eq!(links.reap_now().await, 1);
    conn.closed().await;
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Sleeping);

    // Woken, its server gone: bootstrapped within seconds, and reached.
    std::fs::write(m.provs[0].here.join("resume-forgets"), "").unwrap();
    let started = std::time::Instant::now();
    m.member.done("thread.send", json!({ "thread": thread, "text": "One more" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let took = started.elapsed();
    assert_eq!(conn.sandbox, first_box, "the same sandbox, woken");
    assert_eq!(lines(&m.provs[0].here.join("resumes")), vec![first_box.clone()]);
    assert_eq!(lines(&m.provs[0].here.join("execs")), vec![first_box.clone(), first_box.clone()], "bootstrapped again once woken");
    assert!(took < Duration::from_secs(20), "reached in seconds, not after a 105 s dial: {took:?}");
    let (_, last) = conn.run_turn(&thread, "Ran again.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Running);
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1, "never made twice");
}

// --- the gateway tunnel wherever the gateway listens ---------------------------

/// A hub with one stand-in provider, its config changed by `tweak`.
async fn setup_with(name: &str, tweak: impl FnOnce(&mut Config)) -> (Setup, Config) {
    let mut m = setup_many_with(name, &[("Mock Cloud", Mock { isolated: true, ..Mock::default() })], tweak).await;
    let p = m.provs.remove(0);
    let config = m.config.clone();
    (Setup { _scratch: m._scratch, here: p.here, hub: m.hub, clock: m.clock, member: m.member, sandboxd: p.sandboxd, provider: p.provider, gateway: m.gateway }, config)
}

/// A stand-in gateway on `bind` (a wildcard), answering `hello`.
async fn gateway_on(bind: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind(bind).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let noted = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, from)) = listener.accept().await else { return };
            let noted = noted.clone();
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let Ok(n) = stream.read(&mut buf).await else { return };
                    if n == 0 {
                        return;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                noted.lock().unwrap().push(from.ip().to_string());
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello").await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (port, seen)
}

/// Told of a gateway on a wildcard (`http://0.0.0.0:<port>`), the hub sends
/// sandboxes' model requests to it on loopback: the turn's request is
/// answered, never refused with a 502.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gateway_on_a_wildcard_address_is_reached_through_the_tunnel() {
    let (port, seen) = gateway_on("0.0.0.0:0").await;
    let (mut s, _) = setup_with("sandbox-gateway-wildcard", |config| config.models_address = Some(format!("http://0.0.0.0:{port}"))).await;
    let status = s.member.get("status", json!({}));
    assert_eq!(status["sandbox_model_access"]["ready"], true, "{status}");
    assert_eq!(status["sandbox_model_access"]["gateway"], format!("http://127.0.0.1:{port}"), "{status}");
    let thread = thread_in(&mut s, "Through a wildcard");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    conn.run_turn(&thread, "Done.").await;
    assert_eq!(*seen.lock().unwrap(), vec!["127.0.0.1".to_owned()], "the request came on loopback");
    assert!(s.gateway.lock().unwrap().is_empty(), "the request went to another gateway");
}

/// An IP address of this machine's that is not loopback, if it has one.
fn non_loopback_ip() -> Option<std::net::IpAddr> {
    // A UDP socket's connect sends nothing: it only picks the way out.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified() && std::net::TcpListener::bind((ip, 0)).is_ok()).then_some(ip)
}

/// A stand-in `pill-gateway`: listens on every address its setup names, its
/// own (`listen`) and those it takes where it can (`listen_optional`), and
/// answers each request with `hello`, noting the listener it came on. Once
/// it listens it says so on the hub's link, as the gateway does: sandboxes
/// are sent nowhere before.
const GATEWAY_STAND_IN: &str = r#"#!/usr/bin/env python3
import json, os, socket, sys, threading, time
setup = sys.argv[1]
settings = json.load(open(setup))
gateway = settings["gateway"]
listen = gateway["listen"] + gateway.get("listen_optional", [])
# Every listener is bound and listening before any is served, and before
# it says it is up: a request never comes before its socket is there.
sockets = []
for at in listen:
    host, port = at.rsplit(":", 1)
    host = host.strip("[]")
    family = socket.AF_INET6 if ":" in host else socket.AF_INET
    s = socket.socket(family, socket.SOCK_STREAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind((host, int(port)))
    s.listen(16)
    sockets.append((at, s))
def serve(at, s):
    while True:
        c, _ = s.accept()
        got = b""
        while b"\r\n\r\n" not in got:
            more = c.recv(4096)
            if not more:
                break
            got += more
        with open(setup + ".seen", "a") as out:
            out.write(at + "\n")
        c.sendall(b"HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello")
        c.shutdown(socket.SHUT_WR)
        c.settimeout(1)
        try:
            while c.recv(4096):
                pass
        except Exception:
            pass
        c.close()
for at, s in sockets:
    threading.Thread(target=serve, args=(at, s), daemon=True).start()
def tell(link):
    def say(frame):
        link.sendall((json.dumps(frame) + "\n").encode())
    say({"t": "hello", "v": 1, "features": ["listening"], "instance": "%d-1" % os.getpid()})
    def ping():
        try:
            while True:
                time.sleep(1)
                say({"t": "ping", "id": 1})
        except OSError:
            pass
    for line in link.makefile("r"):
        if json.loads(line)["t"] == "welcome":
            say({"t": "listening", "addrs": listen})
            threading.Thread(target=ping, daemon=True).start()
with open(setup + ".up", "w") as out:
    out.write("\n".join(listen))
while True:
    try:
        link = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        link.connect(settings["link"]["path"])
        tell(link)
    except OSError:
        pass
    time.sleep(0.1)
"#;

/// The stand-in gateway's folder and the hub's: once dropped, even by a
/// failed assertion, the stand-in (which outlives the hub, as the gateway
/// does) is stopped and its folder removed.
struct StandIn {
    dir: PathBuf,
    data: PathBuf,
}

impl Drop for StandIn {
    fn drop(&mut self) {
        if let Ok(pid) = std::fs::read_to_string(self.data.join("gateway.pid")) {
            let _ = std::process::Command::new("kill").arg(pid.trim()).status();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A hub keeping the stand-in gateway, listening on `listen`; None where
/// this machine has no `python3` to run it.
async fn with_kept_gateway(name: &str, listen: String) -> Option<(Setup, Config, StandIn)> {
    if !std::process::Command::new("python3").arg("--version").output().is_ok_and(|out| out.status.success()) {
        eprintln!("skipped: no python3 to run the stand-in gateway");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("pill-gw-stand-in-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("pill-gateway");
    std::fs::write(&program, GATEWAY_STAND_IN).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (s, config) = setup_with(name, move |config| {
        config.gateway = Some(program);
        config.models_listen = listen;
        config.models_address = None;
    })
    .await;
    let stand_in = StandIn { dir, data: config.data.clone() };
    Some((s, config, stand_in))
}

/// The hub's own gateway on one non-loopback IP (a tailnet's), or on a
/// wildcard: sandboxes' model requests reach it on loopback, through a
/// second listener where it needs one, and are answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_gateway_on_a_non_loopback_or_wildcard_address_is_reached_through_the_tunnel() {
    let mut cases = vec![("sandbox-gateway-kept-any", "0.0.0.0:0".to_owned())];
    match non_loopback_ip() {
        Some(ip) => cases.push(("sandbox-gateway-kept-ip", std::net::SocketAddr::new(ip, 0).to_string())),
        None => eprintln!("no non-loopback IP here: the one-IP case is not run"),
    }
    for (name, listen) in cases {
        let Some((mut s, config, stand_in)) = with_kept_gateway(name, listen.clone()).await else { return };
        let setup = config.data.join("gateway.json");
        wait_for("the stand-in gateway to listen", || setup.with_extension("json.up").exists()).await;
        wait_for("the hub to hear that it does", || s.member.get("status", json!({}))["sandbox_model_access"]["ready"] == true).await;
        let gateway = s.member.get("gateway", json!({}));
        let address: std::net::SocketAddr = gateway["process"]["address"].as_str().unwrap().parse().unwrap();
        let tunnel: std::net::SocketAddr = gateway["process"]["tunnel_address"].as_str().expect("a loopback address").parse().unwrap();
        assert!(tunnel.ip().is_loopback(), "{gateway}");
        let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&setup).unwrap()).unwrap();
        let listens: Vec<String> = written["gateway"]["listen"].as_array().unwrap().iter().map(|at| at.as_str().unwrap().to_owned()).collect();
        let optional = &written["gateway"]["listen_optional"];
        if address.ip().is_unspecified() {
            assert_eq!(listens, vec![address.to_string()], "a wildcard is the gateway's own listener");
            // Elsewhere than on Linux another program could have loopback
            // beside it: the gateway has that too.
            let beside = if cfg!(target_os = "linux") { serde_json::Value::Null } else { json!([tunnel.to_string()]) };
            assert_eq!(*optional, beside, "{written}");
            assert_eq!(tunnel, std::net::SocketAddr::new("127.0.0.1".parse().unwrap(), address.port()));
        } else {
            assert_eq!(listens, vec![address.to_string()], "one IP is the gateway's own listener, which it must have");
            assert_eq!(*optional, json!([tunnel.to_string()]), "and a loopback listener beside it, taken where it can be had");
            assert_ne!(tunnel.port(), 0, "{gateway}");
            // The same port on loopback where it is free; where another
            // program (a test running beside this one) holds it, a free one
            // the hub chose and kept.
            if tunnel.port() != address.port() {
                let kept = std::fs::read_to_string(config.data.join(pill_hub::gateway::TUNNEL_ADDRESS_FILE)).expect("the chosen loopback port kept");
                assert_eq!(kept.trim(), tunnel.to_string(), "the loopback listener the hub chose is the one it kept");
            }
        }
        let status = s.member.get("status", json!({}));
        assert_eq!(status["sandbox_model_access"]["ready"], true, "{status}");
        assert_eq!(status["sandbox_model_access"]["gateway"], format!("http://{tunnel}"), "{status}");

        let thread = thread_in(&mut s, "Through the hub's gateway");
        s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
        let mut conn = s.sandboxd.next().await;
        conn.run_turn(&thread, "Done.").await;
        let seen = lines(&setup.with_extension("json.seen"));
        let came_on = if address.ip().is_unspecified() { address.to_string() } else { tunnel.to_string() };
        assert_eq!(seen, vec![came_on], "the request came on the loopback listener");

        // The stand-in outlives the hub, as the gateway does: stopped as
        // `stand_in` goes, after the hub.
        s.hub.stop().await;
        drop(stand_in);
    }
}

/// The real `pill-gateway` beside the hub's own program, or named in
/// `PILL_GATEWAY_BIN`; None where it was not built.
fn real_gateway() -> Option<PathBuf> {
    let path = match std::env::var_os("PILL_GATEWAY_BIN") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_BIN_EXE_pill-hub")).with_file_name("pill-gateway"),
    };
    path.exists().then_some(path)
}

/// A sandbox's model request on its link: the status the gateway answered
/// with, or the error the request ended with.
async fn ask_through(conn: &mut Conn, req_id: &str) -> Result<u16, String> {
    let req = GatewayHttpReq {
        req_id: req_id.into(),
        method: "POST".into(),
        path_and_query: "/v1/messages".into(),
        headers: vec![("authorization".into(), "Bearer not-a-thread-token".into()), ("content-type".into(), "application/json".into())],
        body_b64: b64_encode(b"{}"),
        body_chunked: false,
    };
    conn.send(&NodeFrame::GatewayHttpReq(req)).await;
    let first = conn
        .until("the gateway's answer", |f| match f {
            HubFrame::GatewayHttpHead(h) if h.req_id == req_id => Some(Ok(h.status)),
            HubFrame::GatewayHttpEnd(e) if e.req_id == req_id => Some(Err(e.error.clone().unwrap_or_else(|| "ended with no head".into()))),
            _ => None,
        })
        .await;
    if first.is_ok() {
        let end = conn.until("the gateway's end", |f| if let HubFrame::GatewayHttpEnd(e) = f { (e.req_id == req_id).then(|| e.error.clone()) } else { None }).await;
        assert_eq!(end, None, "the answer was cut");
    }
    first
}

/// Another program on a loopback port, counting the connections it takes.
struct Squatter {
    taken: Arc<std::sync::atomic::AtomicUsize>,
    on: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Squatter {
    /// Takes `at` once it is free.
    async fn take(at: std::net::SocketAddr) -> Squatter {
        let until = tokio::time::Instant::now() + WITHIN;
        let listener = loop {
            match std::net::TcpListener::bind(at) {
                Ok(listener) => break listener,
                Err(err) => assert!(tokio::time::Instant::now() < until, "{at} never came free: {err}"),
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        listener.set_nonblocking(true).unwrap();
        let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let on = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (counting, running) = (taken.clone(), on.clone());
        let thread = std::thread::spawn(move || {
            while running.load(std::sync::atomic::Ordering::SeqCst) {
                if listener.accept().is_ok() {
                    counting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Squatter { taken, on, thread: Some(thread) }
    }

    fn taken(&self) -> usize {
        self.taken.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Drop for Squatter {
    fn drop(&mut self) {
        self.on.store(false, std::sync::atomic::Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The real gateway of a hub on one non-loopback IP loses its loopback
/// port to another program as it is started again: a sandbox already linked
/// has its request refused while no gateway runs, and the other program is
/// sent nothing; the gateway is given another loopback port, its own address
/// kept, and the same link's requests reach it there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gateway_that_loses_its_loopback_port_keeps_its_address_and_sandboxes_reach_it_on_another() {
    let Some(ip) = non_loopback_ip() else {
        eprintln!("skipped: no non-loopback IP here");
        return;
    };
    let Some(real) = real_gateway() else {
        eprintln!("skipped: no pill-gateway built beside pill-hub (build it, or name it in PILL_GATEWAY_BIN)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("pill-gw-aux-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // The gateway, held back from starting while `hold` is there: a test
    // takes its port before a gateway started again can.
    let hold = dir.join("hold");
    let program = dir.join("pill-gateway");
    std::fs::write(&program, format!("#!/bin/sh\nwhile [ -e '{}' ]; do sleep 0.05; done\nexec '{}' \"$@\"\n", hold.display(), real.display())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let listen = std::net::SocketAddr::new(ip, 0).to_string();
    let (mut s, config) = setup_with("sandbox-gateway-aux-lost", move |config| {
        config.gateway = Some(program);
        config.models_listen = listen;
        config.models_address = None;
    })
    .await;
    let stand_in = StandIn { dir: dir.clone(), data: config.data.clone() };
    let pid_file = config.data.join("gateway.pid");
    let pid = || std::fs::read_to_string(&pid_file).ok().and_then(|text| text.trim().parse::<u32>().ok());
    let alive = |pid: u32| std::process::Command::new("kill").args(["-0", &pid.to_string()]).status().is_ok_and(|s| s.success());
    let kill = |pid: u32| assert!(std::process::Command::new("kill").args(["-9", &pid.to_string()]).status().unwrap().success());

    wait_for("the gateway to say where it listens", || s.member.get("gateway", json!({}))["process"]["link"]["listeners"]["addrs"].as_array().is_some_and(|addrs| !addrs.is_empty())).await;
    let process = s.member.get("gateway", json!({}))["process"].clone();
    let address: std::net::SocketAddr = process["address"].as_str().unwrap().parse().unwrap();
    let tunnel: std::net::SocketAddr = process["tunnel_address"].as_str().unwrap().parse().unwrap();
    assert!(tunnel.ip().is_loopback() && address.ip() == ip, "{process}");
    let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(config.data.join("gateway.json")).unwrap()).unwrap();
    assert_eq!(written["gateway"]["listen"], json!([address.to_string()]), "{written}");
    assert_eq!(written["gateway"]["listen_optional"], json!([tunnel.to_string()]), "{written}");
    wait_for("the hub to say sandboxes have model access", || s.member.get("status", json!({}))["sandbox_model_access"]["ready"] == true).await;
    let status = s.member.get("status", json!({}));
    assert_eq!(status["sandbox_model_access"], json!({ "ready": true, "gateway": format!("http://{tunnel}") }), "{status}");

    // A sandbox linked, its turn open, its request answered by the gateway.
    let thread = thread_in(&mut s, "Through a gateway that loses its loopback port");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    assert!(ask_through(&mut conn, "g1").await.is_ok());

    // The gateway is started again, and another program has its loopback
    // port by then.
    let first = pid().unwrap();
    std::fs::write(&hold, "").unwrap();
    kill(first);
    let squatter = Squatter::take(tunnel).await;
    // No gateway runs (held back by `hold`), and another program has its
    // port: from the moment the gateway went, sandboxes are sent nothing,
    // before any gateway is back to say so.
    wait_for("the hub to say sandboxes have no model access once the gateway went", || s.member.get("status", json!({}))["sandbox_model_access"]["ready"] == false).await;
    let refused = ask_through(&mut conn, "g-held").await.unwrap_err();
    assert!(refused.contains("no model access"), "{refused}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(squatter.taken(), 0, "a request went to the program on the gateway's loopback port while no gateway ran");

    // The next gateway may have been set to start before the port was taken,
    // and finds so itself; either way one is started on another loopback
    // port, and the same link's requests reach it there.
    std::fs::remove_file(&hold).unwrap();
    wait_for("the hub to say sandboxes have model access again", || s.member.get("status", json!({}))["sandbox_model_access"]["ready"] == true).await;
    let process = s.member.get("gateway", json!({}))["process"].clone();
    let moved: std::net::SocketAddr = process["tunnel_address"].as_str().unwrap().parse().unwrap();
    assert!(moved.ip().is_loopback() && moved != tunnel, "{process}");
    assert_eq!(process["address"], address.to_string(), "its own address is kept: {process}");
    assert!(process.get("failed_optional").is_none(), "{process}");
    let status = s.member.get("status", json!({}));
    assert_eq!(status["sandbox_model_access"], json!({ "ready": true, "gateway": format!("http://{moved}") }), "{status}");
    let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(config.data.join("gateway.json")).unwrap()).unwrap();
    assert_eq!((&written["gateway"]["listen"], &written["gateway"]["listen_optional"]), (&json!([address.to_string()]), &json!([moved.to_string()])), "{written}");
    assert!(ask_through(&mut conn, "g-moved").await.is_ok());
    // It runs on: neither crash-looping nor started again and again.
    let second = pid().unwrap();
    assert_ne!(second, first);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(alive(second) && pid() == Some(second), "the gateway exited");
    assert!(std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)).is_ok(), "nothing listens on {address}");
    assert_eq!(squatter.taken(), 0, "the program on the gateway's old loopback port was dialled");

    s.hub.stop().await;
    drop(stand_in);
}

/// The real gateway on loopback alone, as a hub has it by default, on a port
/// the hub chose. A sandbox's requests are refused until the gateway has
/// said it listens, and again from the moment it goes; another program that
/// takes the port meanwhile is sent nothing. The hub then starts the next
/// gateway on another port, and the same link's requests reach it there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_loopback_gateways_port_taken_while_the_hub_runs_is_sent_nothing_and_left_for_another() {
    let Some(real) = real_gateway() else {
        eprintln!("skipped: no pill-gateway built beside pill-hub (build it, or name it in PILL_GATEWAY_BIN)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("pill-gw-own-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // The gateway, held back from starting while `hold` is there.
    let hold = dir.join("hold");
    std::fs::write(&hold, "").unwrap();
    let program = dir.join("pill-gateway");
    std::fs::write(&program, format!("#!/bin/sh\nwhile [ -e '{}' ]; do sleep 0.05; done\nexec '{}' \"$@\"\n", hold.display(), real.display())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (mut s, config) = setup_with("sandbox-gateway-own-lost", move |config| {
        config.gateway = Some(program);
        config.models_listen = "127.0.0.1:0".into();
        config.models_address = None;
    })
    .await;
    let stand_in = StandIn { dir: dir.clone(), data: config.data.clone() };
    let first: std::net::SocketAddr = s.member.get("gateway", json!({}))["process"]["address"].as_str().unwrap().parse().unwrap();

    // Not up yet: a linked sandbox's request is refused.
    let access = s.member.get("status", json!({}))["sandbox_model_access"].clone();
    assert!(access["ready"] == false && access["warning"].as_str().is_some_and(|why| why.contains("has not said")), "{access}");
    let thread = thread_in(&mut s, "Through a gateway that loses its port");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let refused = ask_through(&mut conn, "o-early").await.unwrap_err();
    assert!(refused.contains("no model access") && refused.contains(&first.to_string()), "{refused}");

    // Up: answered.
    std::fs::remove_file(&hold).unwrap();
    wait_for("the hub to say sandboxes have model access", || s.member.get("status", json!({}))["sandbox_model_access"]["ready"] == true).await;
    assert_eq!(s.member.get("status", json!({}))["sandbox_model_access"]["gateway"], format!("http://{first}"));
    assert!(ask_through(&mut conn, "o-up").await.is_ok());

    // It goes, and another program has its port.
    std::fs::write(&hold, "").unwrap();
    let pid = std::fs::read_to_string(config.data.join("gateway.pid")).unwrap();
    assert!(std::process::Command::new("kill").args(["-9", pid.trim()]).status().unwrap().success());
    let squatter = Squatter::take(first).await;
    wait_for("the hub to say sandboxes have no model access once the gateway went", || s.member.get("status", json!({}))["sandbox_model_access"]["ready"] == false).await;
    let refused = ask_through(&mut conn, "o-gone").await.unwrap_err();
    assert!(refused.contains("no model access"), "{refused}");

    // The next gateway may have been started before the port was taken, and
    // finds so itself; either way one is started on another port.
    std::fs::remove_file(&hold).unwrap();
    wait_for("the hub to say sandboxes have model access again", || s.member.get("status", json!({}))["sandbox_model_access"]["ready"] == true).await;
    let process = s.member.get("gateway", json!({}))["process"].clone();
    let new = process["address"].as_str().unwrap().to_owned();
    assert_ne!(new, first.to_string(), "{process}");
    let status = s.member.get("status", json!({}));
    assert_eq!((&status["sandbox_model_access"]["gateway"], &status["models_address"]), (&json!(format!("http://{new}")), &json!(new)), "{status}");
    assert_eq!(std::fs::read_to_string(config.data.join("models.addr")).unwrap(), new);
    assert!(ask_through(&mut conn, "o-moved").await.is_ok());
    assert_eq!(squatter.taken(), 0, "the program on the gateway's old port was dialled");

    s.hub.stop().await;
    drop(stand_in);
}

/// A gateway sandboxes cannot reach (told of one on another machine) is
/// said in the hub's status and on every sandbox target that takes threads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_whose_gateway_sandboxes_cannot_reach_says_so_in_its_status_and_targets() {
    let (mut s, _) = setup_with("sandbox-gateway-missing", |config| config.models_address = Some("http://100.64.0.10:7422".into())).await;
    let status = s.member.get("status", json!({}));
    let access = &status["sandbox_model_access"];
    assert_eq!(access["ready"], false, "{status}");
    let warning = access["warning"].as_str().unwrap();
    assert!(warning.contains("no model access") && warning.contains("100.64.0.10:7422"), "{warning}");
    let targets = s.member.get("read", json!({ "name": "places.targets", "args": {} }));
    assert_eq!(targets["sandbox_model_access"], *access, "{targets}");
    let cloud = targets["groups"].as_array().unwrap().iter().flat_map(|g| g["targets"].as_array().unwrap().iter()).find(|t| t["target"] == format!("sandbox:{}", s.provider.id)).cloned().unwrap();
    assert_eq!(cloud["model_access_warning"], warning, "{cloud}");
    assert_eq!(cloud["available"], true, "the warning is beside the target, which is still offered: {cloud}");
}

/// The stand-in provider's `exec` made real ([`PLUGIN`]'s `real-exec`):
/// `tools` holds this machine's basic programs alone (no `systemctl`, no
/// `pill-node`) and a `uname` that says Linux on x86_64.
fn real_exec(here: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let tools = here.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::create_dir_all(here.join("old")).unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    for name in ["sh", "cat", "chmod", "mkdir", "rm", "mv", "cp", "gzip", "base64", "sha256sum", "ln", "setsid", "nohup", "grep", "printf", "id", "git"] {
        if let Some(found) = std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()) {
            let _ = std::os::unix::fs::symlink(found, tools.join(name));
        }
    }
    let uname = tools.join("uname");
    std::fs::write(&uname, "#!/bin/sh\ncase \"$1\" in -m) echo x86_64 ;; *) echo Linux ;; esac\n").unwrap();
    std::fs::set_permissions(&uname, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(here.join("real-exec"), "").unwrap();
}

/// A stand-in `pill-node` of `version`: it says its version, and its
/// sandbox server is the stand-in in this process.
fn node_program(path: &Path, version: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\ncase \"$1\" in --version) echo \"pill-node {version}\" ;; esac\nexit 0\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The hub sends the `pill-node` at `pill-node-to-send` beside its data
/// (`PILL_HUB_SANDBOX_NODE_BIN`); each sandbox works in a folder of its own.
fn sends_node(config: &mut Config) {
    config.sandbox_node_bin = Some(config.data.parent().unwrap().join("pill-node-to-send"));
    config.sandbox_workspace = "/proc/pill-no-workspace".into();
}

fn node_to_send(m: &Many) -> PathBuf {
    m.config.data.parent().unwrap().join("pill-node-to-send")
}

/// A sandbox made from an image with no `pill-node`: its bootstrap says
/// so (127), the hub puts its own in over `exec`, starts it, reaches it
/// and runs the turn there. Nothing is made twice or let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_with_no_pill_node_is_given_the_hubs_and_runs_the_turn() {
    let mut m = setup_many_with("sandbox-node-provisioned", &[("Bare Image", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "On a bare image", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Built.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);

    let sent = here.join("boxes").join(&conn.sandbox).join("pill/bin/pill-node");
    assert_eq!(std::fs::read(&sent).unwrap(), std::fs::read(node_to_send(&m)).unwrap(), "the hub's pill-node, whole");
    assert!(!here.join("boxes").join(&conn.sandbox).join("pill/bin/.pill-node.stage").exists());
    let runs = lines(&here.join("real-execs"));
    let bootstraps: Vec<&String> = runs.iter().filter(|r| r.starts_with("bootstrap")).collect();
    assert_eq!(bootstraps, vec!["bootstrap 127", "bootstrap 0"], "{runs:?}");
    for step in ["probe 0", "stage 0", "finish 0"] {
        assert!(runs.iter().any(|r| r == step), "{step}: {runs:?}");
    }
    assert_eq!(lines(&here.join("created-args")).len(), 1, "made once");
    assert!(lines(&here.join("destroyed")).is_empty(), "never let go");
    let b = m.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((b.state, b.sandbox_id.as_str()), (BindingState::Running, conn.sandbox.as_str()));
}

/// A sleeping sandbox whose image's `pill-node` is too old to go on with
/// its thread is not let go: the hub puts its own in, in place, starts it,
/// and the thread goes on there, its sandbox and its files kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sleeping_sandbox_too_old_to_go_on_is_upgraded_in_place_and_kept() {
    let mut m = setup_many_with("sandbox-node-upgraded", &[("Old Image", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&here.join("old/pill-node"), "0.0.1");
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let links = m.hub.sandbox_links.clone();
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Ran before", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let first = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);

    // Its sandbox lost while asleep: a fresh one, reached before its first
    // turn there, then asleep.
    let_go_while_asleep(&mut m, 0, conn).await;
    let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    std::fs::remove_file(here.join("expire")).unwrap();
    let second = conn.sandbox.clone();
    assert_ne!(second, first);
    assert!(links.needs_carryover(&thread));
    std::fs::write(here.join("boxes").join(&second).join("work-in-progress"), "kept").unwrap();
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    m.clock.advance(120_000);
    assert_eq!(links.reap_now().await, 1);
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Sleeping);

    // Its image's pill-node cannot go on with the thread: upgraded in place.
    std::fs::write(here.join("no-thread-bases"), "").unwrap();
    m.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, second, "the same sandbox, upgraded in place");
    assert_eq!(conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq), Some(last), "welcomed with where the thread is");
    let (_, next_last) = conn.run_turn(&thread, "Ran second.").await;
    m.member.at_rest(thread.as_str(), next_last - 1, WITHIN);

    assert_eq!(std::fs::read(here.join("boxes").join(&second).join("pill/bin/pill-node")).unwrap(), std::fs::read(node_to_send(&m)).unwrap());
    assert_eq!(std::fs::read_to_string(here.join("boxes").join(&second).join("work-in-progress")).unwrap(), "kept", "its files kept");
    assert_eq!(lines(&here.join("created-args")).len(), 2, "never made again");
    assert_eq!(lines(&here.join("destroyed")), vec![first.clone()], "only the one lost before");
    assert_eq!(boxes(&here), vec![second.clone()]);
    let b = links.binding(&thread).unwrap();
    assert_eq!((b.sandbox_id.as_str(), b.state), (second.as_str(), BindingState::Running));
    assert_eq!(lines(&here.join("resumes")), vec![first.clone(), second.clone()]);
}

/// A fresh sandbox at the only provider that never runs, or runs and is
/// never reached, is destroyed at once: no sandbox left billed, no
/// binding left wedged in the making, no secret kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_sandbox_never_run_or_never_reached_is_destroyed_at_the_only_provider() {
    let mut m = setup_many_with("sandbox-cold-leaks", &[("Mock Cloud", CLOUD)], |config| config.sandbox_wake_ms = 1_500).await;
    let (links, provider, here) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone(), m.provs[0].here.clone());
    let at = format!("sandbox:{}", provider.id);

    std::fs::write(here.join("never-runs"), "").unwrap();
    let thread = thread_at(&mut m, "Never runs", &at);
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("did not run within"), "{why}");
    assert_eq!(lines(&here.join("destroyed")).len(), 1, "destroyed");
    assert!(boxes(&here).is_empty());
    assert!(links.binding(&thread).is_none() && links.bindings().is_empty(), "no row left in the making");
    let secret_name = format!("sandbox_thread:{thread}");
    assert!(!m.hub.keys.secret_names().iter().any(|(name, _)| name == &secret_name));
    std::fs::remove_file(here.join("never-runs")).unwrap();

    std::fs::write(here.join("no-endpoint"), "").unwrap();
    let thread = thread_at(&mut m, "Never reached", &at);
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("no endpoint now"), "{why}");
    assert_eq!(lines(&here.join("destroyed")).len(), 2, "destroyed");
    assert!(boxes(&here).is_empty());
    assert!(links.binding(&thread).is_none() && links.bindings().is_empty(), "no row left in the making");
    let secret_name = format!("sandbox_thread:{thread}");
    assert!(!m.hub.keys.secret_names().iter().any(|(name, _)| name == &secret_name));
    assert_eq!(lines(&here.join("created-args")).len(), 2);

    // Reached again once it can be: made fresh, and runs.
    std::fs::remove_file(here.join("no-endpoint")).unwrap();
    let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert_eq!(boxes(&here), vec![conn.sandbox.clone()]);
}

/// Under `sandbox:auto`, a fresh sandbox that runs but is never reached is
/// destroyed at the first provider and the thread's made at the next.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_sandbox_never_reached_is_destroyed_and_the_next_provider_tried() {
    let mut m = setup_many("sandbox-cold-unreached-failover", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    std::fs::write(m.provs[0].here.join("no-endpoint"), "").unwrap();
    let thread = thread_at(&mut m, "Unreached at the first", "sandbox:auto");
    let (_, conn) = ensure_at(&mut m, &thread, &[0, 1], EnsureOpts::default(), 1).await;
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1, "tried at the first");
    assert_eq!(lines(&m.provs[0].here.join("destroyed")).len(), 1, "and let go there");
    assert!(boxes(&m.provs[0].here).is_empty());
    let b = m.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((b.provider.clone(), b.sandbox_id.clone(), b.state), (m.provs[1].provider.id.clone(), conn.sandbox.clone(), BindingState::Running));
    assert_eq!(m.hub.sandbox_links.bindings().len(), 1);
}

/// A fresh sandbox let go whose destroy fails is never forgotten while it is
/// billed: noted, said, and destroyed by the reaper once its provider can.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_sandbox_whose_destroy_fails_is_noted_and_destroyed_by_the_reaper() {
    let mut m = setup_many_with("sandbox-destroy-fails", &[("Mock Cloud", CLOUD)], |config| config.sandbox_wake_ms = 1_500).await;
    let (links, provider, here) = (m.hub.sandbox_links.clone(), m.provs[0].provider.clone(), m.provs[0].here.clone());
    let doomed = m.hub.config.data.join("sandbox-threads-doomed.json");
    std::fs::write(here.join("never-runs"), "").unwrap();
    std::fs::write(here.join("destroy-fails"), "").unwrap();
    let thread = thread_at(&mut m, "Never runs, never destroyed", &format!("sandbox:{}", provider.id));
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("did not run within"), "{why}");
    let left = boxes(&here);
    assert_eq!(left.len(), 1, "still at its provider");
    assert!(links.binding(&thread).is_none(), "its binding let go all the same");
    let noted = std::fs::read_to_string(&doomed).unwrap_or_default();
    assert!(noted.contains(&left[0]) && noted.contains("\"doomed\":true"), "{noted}");
    // Its thread's still, for as long as it is there.
    assert_eq!((links.bound_thread(&provider.id, &left[0]), links.owner_thread(&provider.id, &left[0])), (None, Some(thread.clone())));
    assert_eq!(links.owner_thread(&provider.id, "another"), None);

    // Still down: kept, tried again next time.
    links.reap_now().await;
    assert_eq!(boxes(&here), left);
    assert!(std::fs::read_to_string(&doomed).unwrap_or_default().contains(&left[0]));
    // Back: destroyed, and its note let go.
    std::fs::remove_file(here.join("destroy-fails")).unwrap();
    links.reap_now().await;
    assert!(boxes(&here).is_empty());
    assert_eq!(lines(&here.join("destroyed")), left);
    assert!(!std::fs::read_to_string(&doomed).unwrap_or_default().contains(&left[0]));
    assert_eq!(links.owner_thread(&provider.id, &left[0]), None, "nobody's once destroyed");
}

/// A sandbox with no `pill-node` that the hub cannot give one (none to
/// send) is let go at once: destroyed, its binding and secret gone, and
/// why said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_that_cannot_be_given_a_pill_node_is_destroyed_and_says_why() {
    let mut m = setup_many_with("sandbox-node-unsendable", &[("Bare Image", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    assert!(!node_to_send(&m).exists(), "nothing to send");
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Nothing to send", &format!("sandbox:{}", provider.id));
    let links = m.hub.sandbox_links.clone();
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("pill-node could not be put into") && why.contains("PILL_HUB_SANDBOX_NODE_BIN"), "{why}");
    let runs = lines(&here.join("real-execs"));
    assert_eq!(runs.iter().filter(|r| r.starts_with("bootstrap")).collect::<Vec<_>>(), vec!["bootstrap 127"], "{runs:?}");
    assert!(boxes(&here).is_empty(), "destroyed");
    assert_eq!(lines(&here.join("destroyed")).len(), 1);
    assert!(links.binding(&thread).is_none() && links.bindings().is_empty());
    let secret_name = format!("sandbox_thread:{thread}");
    assert!(!m.hub.keys.secret_names().iter().any(|(name, _)| name == &secret_name));
}

// Credentials never sleep in a sandbox: every grant a thread's sandbox may
// hold is taken back before it is put to sleep (by the reaper or a member's
// stop), and the hub forgets them only once the sandbox said it carried the
// take-backs out; its marks are forgotten as it is welcomed again, and a
// sandbox let go leaves nothing behind.

/// An Antigravity lease out on `link`, as a turn there would have left it.
fn lease_out(grants: &pill_hub::grants::Grants, link: &NodeId, now: pill_proto::Millis) {
    use pill_hub::grant_broker::{Lease, LeaseRequest, LeaseSource};
    let request = LeaseRequest { session: format!("node:{link}"), source: LeaseSource::Env, ..LeaseRequest::default() };
    let lease = Lease {
        account_id: "ag-1".into(),
        account_label: None,
        plan_tier: None,
        access_token: "ya29.a-leased-token".into(),
        token_type: None,
        expires_at: None,
        expires_at_ms: Some(now + 4 * 3_600_000),
        token_uri: None,
        scopes: None,
        project_id: None,
    };
    grants.lease_taken(link, &request, Ok(lease), now).expect("the lease is out");
}

/// Claude Code put on an API provider that is not there: each of its turns
/// is refused.
fn on_a_provider_gone() -> pill_proto::Routing {
    let mut routing = pill_proto::Routing::default();
    routing.harnesses.insert("claude-code".into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::Api, provider: Some("Gone".into()) });
    routing
}

/// A refused Claude Code turn on `link`: what it takes back, if anything.
async fn refused_turn(grants: &pill_hub::grants::Grants, link: &NodeId, now: pill_proto::Millis) -> Option<pill_proto::wire::HarnessGrant> {
    let (auth, back) = grants.for_turn(None, link, "claude-code", &on_a_provider_gone(), &[], pill_hub::grants::TurnOf::default(), now).await;
    assert!(auth.is_err(), "refused: {auth:?}");
    back
}

/// Every account harness, as a sandbox going to sleep is told to take each
/// back.
const ACCOUNT_HARNESSES: [&str; 6] = ["antigravity", "claude-code", "codex", "codex-security", "muse", "opencode"];

/// A grant taken back, as the sandbox carried it out: whether its provider
/// had been told to stop it by then, and whether the hub was done.
#[derive(Debug)]
struct TakenBack {
    grant: pill_proto::wire::HarnessGrant,
    stopped_by_then: bool,
    done_by_then: bool,
}

/// What a sandbox answering as `pill-node` does saw and did.
#[derive(Debug, Default)]
struct Answered {
    taken: Vec<TakenBack>,
    /// The orders sent after the take-backs it answered.
    barriers: usize,
    /// Their ids.
    barrier_ids: Vec<String>,
    /// It read the hub's close.
    closed: bool,
}

/// A sandbox's side of its link, as `pill-node` has it: a reader that hands
/// every frame to a line of orders, and answers the hub's close as soon as
/// it reads it, whatever is still on that line; and that line, which takes
/// `apply` to carry out each take-back and, where it `answer`s, answers
/// settings only once every frame before them is carried out. `done` says
/// the hub is through with what it was doing.
fn answer_as_pill_node(conn: Conn, here: &Path, apply: Duration, answer: bool, done: Arc<std::sync::atomic::AtomicBool>) -> tokio::task::JoinHandle<Answered> {
    let stops = here.join("stops");
    let before = lines(&stops).len();
    let (mut sink, mut stream) = conn.socket.split();
    let (orders, mut line) = mpsc::unbounded_channel::<HubFrame>();
    let reader = tokio::spawn(async move {
        let mut closed = false;
        // Reading on past the close sends its answer, as `pill-node`'s next read does.
        while let Some(Ok(message)) = stream.next().await {
            match message {
                Message::Text(text) => {
                    if let Ok(frame) = serde_json::from_str::<HubFrame>(&text) {
                        let _ = orders.send(frame);
                    }
                }
                Message::Close(_) => closed = true,
                _ => {}
            }
        }
        closed
    });
    tokio::spawn(async move {
        let mut answered = Answered::default();
        while let Some(frame) = line.recv().await {
            match frame {
                HubFrame::Grant(grant) => {
                    tokio::time::sleep(apply).await;
                    let stopped_by_then = lines(&stops).len() > before;
                    answered.taken.push(TakenBack { grant, stopped_by_then, done_by_then: done.load(std::sync::atomic::Ordering::Acquire) });
                }
                HubFrame::Settings(settings) if answer => {
                    answered.barriers += 1;
                    answered.barrier_ids.push(settings.id.clone());
                    let applied = NodeFrame::Applied(Applied { id: settings.id, ok: true, error: None, stopped: false, rotated: false });
                    let _ = sink.send(Message::Text(serde_json::to_string(&applied).unwrap())).await;
                }
                _ => {}
            }
        }
        answered.closed = reader.await.unwrap_or(false);
        answered
    })
}

/// `act` (putting a sandbox to sleep), done while `conn` answers as
/// `pill-node` does ([`answer_as_pill_node`]): what it came to, and what
/// the sandbox saw.
async fn while_answering<T>(here: &Path, conn: Conn, apply: Duration, answer: bool, act: impl std::future::Future<Output = T>) -> (T, Answered) {
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sandbox = answer_as_pill_node(conn, here, apply, answer, done.clone());
    let out = act.await;
    done.store(true, std::sync::atomic::Ordering::Release);
    let answered = tokio::time::timeout(WITHIN, sandbox).await.expect("the link ended").expect("the sandbox ran");
    (out, answered)
}

/// The harnesses a sandbox was told to take back, in order.
fn harnesses_of(answered: &Answered) -> Vec<&str> {
    answered.taken.iter().map(|t| t.grant.harness.as_str()).collect()
}

/// A sandbox put to sleep is told to take back every grant it may hold
/// (the lease out on it, and every other account harness), and is stopped
/// only once it carried every one out and answered the order sent after
/// them: its node answers the hub's close at once, whatever is still on
/// its line of orders, so that answer alone is never waited for. Then
/// nothing stays out at the hub.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reap_revokes_grants_before_sleep() {
    use pill_hub::clock::Clock as _;
    let mut s = setup("sandbox-reap-revokes", true).await;
    let thread = thread_in(&mut s, "Granted, then asleep");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = s.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = s.hub.nodes.grants().expect("the hub has its grants");
    lease_out(&grants, &link, s.clock.now());
    assert_eq!(grants.held_of_node_for_tests(&link).0, vec!["antigravity".to_owned()]);

    s.clock.advance(120_000);
    let links = s.hub.sandbox_links.clone();
    let (slept, seen) = while_answering(&s.here, conn, Duration::from_millis(300), true, links.reap_now()).await;
    assert_eq!(slept, 1);
    assert_eq!(harnesses_of(&seen), ACCOUNT_HARNESSES, "{seen:?}");
    for back in &seen.taken {
        assert!(back.grant.revoked && back.grant.files.is_empty(), "{back:?}");
        assert!(!back.stopped_by_then, "{} was carried out before the provider was told to stop it", back.grant.harness);
        assert!(!back.done_by_then, "the reaper waited for {} to be carried out", back.grant.harness);
    }
    let leased = &seen.taken[0].grant;
    assert!(leased.version > 0 && !leased.account.is_empty(), "the lease out, one version past it: {leased:?}");
    assert!(seen.taken[1..].iter().all(|t| t.grant.version == 0 && t.grant.account.is_empty()), "the rest, of any account");
    assert_eq!(seen.barriers, 1, "the order after the take-backs was answered");
    assert!(seen.closed, "then its link was closed");
    assert_eq!(lines(&s.here.join("stops")).len(), 1, "then stopped");
    assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping);
    let (out, taken_back, _) = grants.held_of_node_for_tests(&link);
    assert!(out.is_empty(), "nothing stays out: {out:?}");
    assert_eq!(taken_back, ACCOUNT_HARNESSES);
}

/// A member's stop (not for good) takes back every grant a thread's
/// sandbox may hold first, as the reaper does: stopped only once the
/// sandbox carried them out, and then asleep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_stop_revokes_grants_before_stopping() {
    use pill_hub::clock::Clock as _;
    let mut s = setup("sandbox-stop-revokes", true).await;
    let thread = thread_in(&mut s, "Granted, then stopped");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let sandbox = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = s.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = s.hub.nodes.grants().expect("the hub has its grants");
    lease_out(&grants, &link, s.clock.now());

    let (member, provider) = (&mut s.member, s.provider.id.clone());
    let stop = async { tokio::task::block_in_place(|| member.done("sandbox.stop", json!({ "provider": provider, "sandbox": sandbox }))) };
    let (_, seen) = while_answering(&s.here, conn, Duration::from_millis(300), true, stop).await;
    assert_eq!(harnesses_of(&seen), ACCOUNT_HARNESSES, "{seen:?}");
    assert!(seen.taken.iter().all(|t| !t.stopped_by_then && !t.done_by_then), "every take-back carried out before the stop: {seen:?}");
    assert_eq!(seen.barriers, 1);
    assert_eq!(lines(&s.here.join("stops")), vec![sandbox.clone()], "then stopped, once");
    assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping);
    assert!(grants.held_of_node_for_tests(&link).0.is_empty(), "nothing stays out");
}

/// A member's stop puts the thread's sandbox to sleep before it takes its
/// grants back, in one step with any use of it: while the sandbox carries
/// the take-backs out, no turn is handed to it (one would be granted on it
/// again, and sleep there). One its provider could not stop runs on, as it
/// was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_stop_hands_no_turn_to_the_sandbox_while_it_takes_grants_back() {
    use pill_hub::clock::Clock as _;
    let mut s = setup("sandbox-stop-no-turn", true).await;
    let thread = thread_in(&mut s, "Stopped, no turn meanwhile");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let sandbox = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = s.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = s.hub.nodes.grants().expect("the hub has its grants");
    lease_out(&grants, &link, s.clock.now());
    let links = s.hub.sandbox_links.clone();
    let provider = s.provider.clone();
    assert_eq!(links.use_live(&thread, std::slice::from_ref(&provider), &EnsureOpts::default()), Some(link.clone()), "handed a turn while it runs");

    // Each take-back takes a while: the stop is looked at meanwhile.
    let stops = s.here.join("stops");
    let looked = async {
        wait_for("the binding to leave running", || links.binding(&thread).is_some_and(|b| b.state != BindingState::Running)).await;
        let stopped = !lines(&stops).is_empty();
        let handed = links.use_live(&thread, std::slice::from_ref(&provider), &EnsureOpts::default());
        (stopped, handed)
    };
    let both = async { tokio::join!(links.stop_sandbox(&provider, &sandbox), looked) };
    let ((said, (stopped, handed)), seen) = while_answering(&s.here, conn, Duration::from_millis(300), true, both).await;
    assert!(said.is_some_and(|said| said.is_ok()));
    assert!(!stopped, "asleep before its provider was told to stop it");
    assert_eq!(handed, None, "no turn handed to it while it takes its grants back");
    assert_eq!(harnesses_of(&seen), ACCOUNT_HARNESSES, "{seen:?}");
    assert_eq!(seen.barriers, 1);
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Sleeping);
    assert!(grants.held_of_node_for_tests(&link).0.is_empty(), "nothing stays out");

    // Woken by its next turn; its provider then cannot stop it: it runs on.
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went again.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    std::fs::write(s.here.join("stop-fails"), "").unwrap();
    let (said, _) = while_answering(&s.here, conn, Duration::ZERO, true, links.stop_sandbox(&provider, &sandbox)).await;
    assert!(said.is_some_and(|said| said.is_err()), "its provider could not stop it");
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Running, "running, as it was");
}

/// A sandbox is welcomed with the hub's settings under an id of that
/// connection's own, never one it noted done before: the order sent as a
/// barrier before it slept carried the settings of then, and settings
/// changed back since to ones it took before would otherwise be passed
/// over as done, leaving it on the barrier's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_wake_sends_the_settings_under_an_id_of_its_own() {
    let mut s = setup("sandbox-settings-per-wake", true).await;
    let thread = thread_in(&mut s, "Welcomed twice");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let settings_of = |f: &HubFrame| if let HubFrame::Settings(x) = f { Some(x.clone()) } else { None };
    let first = conn.until("the welcome's settings", settings_of).await;
    conn.send(&NodeFrame::Applied(Applied { id: first.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);

    s.clock.advance(120_000);
    let links = s.hub.sandbox_links.clone();
    let (slept, seen) = while_answering(&s.here, conn, Duration::ZERO, true, links.reap_now()).await;
    assert_eq!((slept, seen.barriers), (1, 1), "{seen:?}");

    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    let second = conn.until("the welcome's settings", settings_of).await;
    let content = |id: &str| id.split('~').next().unwrap_or_default().to_owned();
    assert!(first.id.starts_with("settings:") && second.id.starts_with("settings:"), "{} {}", first.id, second.id);
    assert_eq!(content(&first.id), content(&second.id), "the same settings");
    assert_ne!(first.id, second.id, "under an id of each connection's own");
    assert!(!seen.barrier_ids.contains(&second.id), "never the barrier's");
}

/// Take-backs the sandbox never said it carried out (it never answered the
/// order after them, or its link was down) leave what is out as it was, for
/// a turn after it wakes to take back; it is stopped all the same, never
/// left running.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unconfirmed_take_backs_keep_grants_out_and_still_stop_the_sandbox() {
    use pill_hub::clock::Clock as _;
    let mut s = setup("sandbox-unconfirmed", true).await;
    let grants = s.hub.nodes.grants().expect("the hub has its grants");
    let links = s.hub.sandbox_links.clone();

    // Connected, never answering.
    let thread = thread_in(&mut s, "Never answers");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = links.binding(&thread).unwrap().link;
    lease_out(&grants, &link, s.clock.now());
    s.clock.advance(120_000);
    let (slept, seen) = while_answering(&s.here, conn, Duration::ZERO, false, links.reap_now()).await;
    assert_eq!(slept, 1, "stopped all the same");
    assert_eq!(harnesses_of(&seen), ACCOUNT_HARNESSES, "sent: {seen:?}");
    assert_eq!(seen.barriers, 0);
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Sleeping);
    let (out, taken_back, _) = grants.held_of_node_for_tests(&link);
    assert_eq!((out, taken_back), (vec!["antigravity".to_owned()], Vec::new()), "kept out, never marked taken back");

    // Its link down when it goes to sleep.
    let other = thread_in(&mut s, "Link down");
    s.member.done("thread.send", json!({ "thread": other, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&other, "Went.").await;
    s.member.at_rest(other.as_str(), last - 1, WITHIN);
    let down = links.binding(&other).unwrap().link;
    lease_out(&grants, &down, s.clock.now());
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&other).is_none()).await;
    s.clock.advance(120_000);
    assert_eq!(links.reap_now().await, 1, "stopped all the same");
    assert_eq!(lines(&s.here.join("stops")).len(), 2);
    assert_eq!(links.binding(&other).unwrap().state, BindingState::Sleeping);
    assert_eq!(grants.held_of_node_for_tests(&down).0, vec!["antigravity".to_owned()], "kept out");
}

/// What a sandbox was told was taken back before it slept is forgotten as
/// it is welcomed again: a refused turn after it wakes takes back once more,
/// where while it slept the same refusal sent nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wake_clears_taken_back_via_node_welcomed() {
    use pill_hub::clock::Clock as _;
    let mut s = setup("sandbox-wake-welcomed", true).await;
    let thread = thread_in(&mut s, "Asleep, then woken");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = s.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = s.hub.nodes.grants().expect("the hub has its grants");
    lease_out(&grants, &link, s.clock.now());
    // A refused turn takes back once per welcome.
    assert!(refused_turn(&grants, &link, s.clock.now()).await.is_some_and(|g| g.revoked));
    assert!(refused_turn(&grants, &link, s.clock.now()).await.is_none(), "told once");

    s.clock.advance(120_000);
    let links = s.hub.sandbox_links.clone();
    let (slept, seen) = while_answering(&s.here, conn, Duration::ZERO, true, links.reap_now()).await;
    assert_eq!((slept, seen.barriers), (1, 1), "{seen:?}");
    assert_eq!(grants.held_of_node_for_tests(&link).1, ACCOUNT_HARNESSES);
    // Asleep: a refused turn sends nothing more.
    assert!(refused_turn(&grants, &link, s.clock.now()).await.is_none());

    // Woken by its next turn, on the same link: welcomed again, every mark forgotten.
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().link, link, "the same link, woken");
    wait_for("the marks to be forgotten", || grants.held_of_node_for_tests(&link).1.is_empty()).await;
    let (_, last) = conn.run_turn(&thread, "Went again.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(grants.held_of_node_for_tests(&link).1.is_empty());
    // A refused turn now takes back again, once.
    assert!(refused_turn(&grants, &link, s.clock.now()).await.is_some_and(|g| g.revoked && g.harness == "claude-code"));
    assert!(refused_turn(&grants, &link, s.clock.now()).await.is_none());
}

/// A sandbox let go (its snapshot gone) or destroyed with its thread leaves
/// nothing of its link among the grants: nothing out, no marks, never
/// connected.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn expire_and_teardown_forget_sandbox_grants() {
    use pill_hub::clock::Clock as _;
    let mut s = setup("sandbox-forget-grants", true).await;
    let thread = thread_in(&mut s, "Let go, then destroyed");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let first = s.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = s.hub.nodes.grants().expect("the hub has its grants");
    s.clock.advance(120_000);
    let links = s.hub.sandbox_links.clone();
    let (slept, _) = while_answering(&s.here, conn, Duration::ZERO, true, links.reap_now()).await;
    assert_eq!(slept, 1);
    // Out again while it sleeps, and a refused turn marked.
    lease_out(&grants, &first, s.clock.now());
    let (out, taken_back, _) = grants.held_of_node_for_tests(&first);
    assert_eq!((out.len(), taken_back.len()), (1, ACCOUNT_HARNESSES.len()), "{out:?} {taken_back:?}");

    // Its snapshot gone: let go, and made again on a new link. (Its link
    // shows away already: it went down as it went to sleep.)
    std::fs::write(s.here.join("expire"), "").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    let second = s.hub.sandbox_links.binding(&thread).unwrap().link;
    assert_ne!(second, first, "made again on a new link");
    assert_eq!(grants.held_of_node_for_tests(&first), (Vec::new(), Vec::new(), false), "nothing of the sandbox let go");
    let (_, last) = conn.run_turn(&thread, "Went again.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);

    // Destroyed with its thread, its link still up: nothing of it either.
    lease_out(&grants, &second, s.clock.now());
    assert!(refused_turn(&grants, &second, s.clock.now()).await.is_some());
    let (out, taken_back, _) = grants.held_of_node_for_tests(&second);
    assert_eq!((out.len(), taken_back.len()), (1, 1), "{out:?} {taken_back:?}");
    s.member.done("thread.archive", json!({ "thread": thread }));
    wait_for("the binding to go", || s.hub.sandbox_links.binding(&thread).is_none()).await;
    let (out, taken_back, _) = grants.held_of_node_for_tests(&second);
    assert!(out.is_empty() && taken_back.is_empty(), "{out:?} {taken_back:?}");
    wait_for("the link to show away", || !grants.held_of_node_for_tests(&second).2).await;
    drop(conn);
}

/// A sandbox torn down before it was ever made (its binding still being
/// made, no sandbox named) leaves nothing of its link among the grants.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn teardown_of_a_sandbox_never_made_forgets_its_grants() {
    use pill_hub::clock::Clock as _;
    use pill_hub::sandbox_links::{Binding, DEFAULT_INBOUND};
    let mut s = setup("sandbox-never-made", true).await;
    let thread = thread_in(&mut s, "Never made");
    let now = s.clock.now();
    let b = Binding {
        thread: thread.clone(),
        provider: s.provider.id.clone(),
        sandbox_id: String::new(),
        link: IdGen::new().id(1),
        state: BindingState::Creating,
        isolated: true,
        closed: false,
        fresh: false,
        workspace: String::new(),
        inbound: DEFAULT_INBOUND.into(),
        last_active_at: now,
        created_at: now,
        secret_key: format!("sandbox_thread:{thread}"),
    };
    let links = s.hub.sandbox_links.clone();
    links.put_binding_for_tests(&b).unwrap();
    let grants = s.hub.nodes.grants().expect("the hub has its grants");
    lease_out(&grants, &b.link, now);
    assert!(refused_turn(&grants, &b.link, now).await.is_some());
    assert!(links.teardown(&thread, None).await, "it had one");
    assert!(links.binding(&thread).is_none());
    assert_eq!(grants.held_of_node_for_tests(&b.link), (Vec::new(), Vec::new(), false));
    assert!(lines(&s.here.join("destroyed")).is_empty(), "nothing was made, so nothing destroyed");
}

/// A folder on the member's Mac, where a thread on the Mac works.
const MAC_REPO: &str = "/Volumes/External/pill";

/// A thread that a thread working in a folder on the Mac starts in a cloud
/// sandbox, naming no folder, is made there in the sandbox's workspace (a
/// folder of its own when none is seeded), never in its starter's folder
/// on the Mac, and never as a worktree of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_a_machine_thread_starts_in_a_sandbox_is_never_made_in_the_machines_folder() {
    let mut s = setup("sandbox-starter-folder", true).await;
    let starter = s.member.created("thread.create", json!({ "title": "On the Mac", "harness": "a-harness", "folder": MAC_REPO }));
    let mut as_starter = connect_thread(&s.hub, &ThreadId::parse(&starter).unwrap(), pill_hub::Clock::now(s.clock.as_ref()));
    let child = as_starter.created("thread.create", json!({ "title": "In the sandbox", "harness": "a-harness", "target": format!("sandbox:{}", s.provider.id) }));
    let (row, _) = s.member.thread(&child);
    assert!(row["folder"].is_null(), "the Mac's folder is not the sandbox's: {row}");
    let child = ThreadId::parse(&child).unwrap();
    s.member.done("thread.send", json!({ "thread": child, "text": "Build it" }));
    let mut conn = s.sandboxd.next().await;
    let create = conn.until("the thread's making", |f| if let HubFrame::CreateThread(c) = f { Some(c.clone()) } else { None }).await;
    assert_eq!(create.thread, child);
    assert_ne!(create.folder.as_deref(), Some(MAC_REPO), "{create:?}");
    assert_eq!(create.folder, s.hub.sandbox_links.workspace_of(&child), "the sandbox's workspace, or a folder of its own: {create:?}");
    assert!(!create.worktree, "never a worktree of a folder it was not given: {create:?}");
}

/// A thread its sandbox could not make fails its turn with why, even from a
/// sandbox's node that says only that it has no such thread to the turn
/// sent right behind. A machine's folder named for it is never sent into
/// the sandbox (Thread Mobility Slice 2): it is made in the sandbox's
/// workspace.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_whose_thread_its_sandbox_could_not_make_fails_with_why() {
    let mut s = setup("sandbox-unmade-thread", true).await;
    let thread = s.member.created("thread.create", json!({ "title": "Made nowhere", "harness": "a-harness", "folder": MAC_REPO }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let mut conn = s.sandboxd.next().await;
    let create = conn.until("the thread's making", |f| if let HubFrame::CreateThread(c) = f { Some(c.clone()) } else { None }).await;
    assert_ne!(create.folder.as_deref(), Some(MAC_REPO), "a machine's folder never goes into the sandbox: {create:?}");
    assert!(!create.worktree, "{create:?}");
    let unmade = "the thread's workspace could not be made".to_owned();
    conn.send(&NodeFrame::Applied(Applied { id: create.id.clone(), ok: false, error: Some(unmade.clone()), stopped: false, rotated: false })).await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some(format!("this node has no thread {thread}")), stopped: false, rotated: false })).await;
    let mut row = serde_json::Value::Null;
    let until = tokio::time::Instant::now() + WITHIN;
    while row["last_turn"]["how"] != "failed" {
        assert!(tokio::time::Instant::now() < until, "the turn never failed: {row}");
        tokio::time::sleep(Duration::from_millis(50)).await;
        row = s.member.thread(thread.as_str()).0;
    }
    let reason = row["last_turn"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains(&unmade) && !reason.contains("has no thread"), "{row}");
}

/// The releases `real-execs` noted put in (`finish 0`).
fn puts_in(here: &Path) -> usize {
    lines(&here.join("real-execs")).iter().filter(|r| r.as_str() == "finish 0").count()
}

fn serving(here: &Path, sandbox: &str) -> String {
    std::fs::read_to_string(here.join("boxes").join(sandbox).join("serving")).unwrap_or_default().trim().to_owned()
}

/// A running sandbox whose server is of an older release than the hub's
/// (one systemd started before the hub was upgraded), reached again with
/// no turn open: its hello is refused before its welcome (`SANDBOX_STALE`),
/// the hub's release's is put in its place, its server started anew and
/// welcomed at the hub's release; the older one is never handed a turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_server_older_than_the_hub_is_upgraded_in_place_before_its_next_turn() {
    let mut m = setup_many_with("sandbox-stale-server", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Upgraded between turns", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let sandbox = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION);
    let put = puts_in(&here);

    // Its server is now a release behind, and its link drops between turns.
    std::fs::write(here.join("boxes").join(&sandbox).join("serving"), "0.0.1").unwrap();
    drop(conn);
    let links = m.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    m.member.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox, upgraded in place");
    assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION, "welcomed only once its server is the hub's release");
    let (_, next_last) = conn.run_turn(&thread, "Ran second.").await;
    m.member.at_rest(thread.as_str(), next_last - 1, WITHIN);
    assert_eq!(puts_in(&here), put + 1, "the hub's put in once");
    assert!(m.provs[0].sandboxd.conns.try_recv().is_err(), "the older server was never welcomed, so never handed a turn");
    let said = links.node_versions();
    assert_eq!(said["mismatched"], 0, "{said}");
    assert_eq!(said["links"][0]["matches"], true, "{said}");
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");
}

/// A running sandbox whose server is of an older release, where the hub has
/// no `pill-node` of its own release to put in: it is never served a turn,
/// and says why, naming how a dev hub is given one; its sandbox is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_sandbox_server_that_cannot_be_upgraded_serves_no_turn() {
    let mut m = setup_many_with("sandbox-stale-unsendable", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    // The image's own is the hub's release; the hub has none to send.
    node_program(&here.join("old/pill-node"), pill_hub::config::VERSION);
    assert!(!node_to_send(&m).exists());
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Cannot be upgraded", &format!("sandbox:{}", provider.id));
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let sandbox = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);

    // Its server, and its image's pill-node, now a release behind.
    std::fs::write(here.join("boxes").join(&sandbox).join("serving"), "0.0.1").unwrap();
    node_program(&here.join("old/pill-node"), "0.0.1");
    drop(conn);
    let links = m.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("older release than the hub's") && why.contains("PILL_HUB_SANDBOX_NODE_BIN"), "{why}");
    assert!(links.live(&thread).is_none(), "never welcomed");
    assert!(tokio::time::timeout(Duration::from_millis(500), m.provs[0].sandboxd.conns.recv()).await.is_err(), "no link welcomed, so no turn served");
    assert_eq!(links.binding(&thread).map(|b| b.sandbox_id), Some(sandbox.clone()), "its sandbox and files kept");
    assert!(lines(&here.join("destroyed")).is_empty());
}

/// A running sandbox whose server is of an older release, where the hub's
/// `pill-node` could not get through to it (its provider's plugin failing
/// on the way, `network`, on every part, through each try again): it is
/// never served a turn, and says the plugin's own error, never that its
/// release is older nor how a dev hub is given one; its sandbox is kept,
/// and once the way is clear it is upgraded in place.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_sandbox_whose_upgrade_fails_on_the_way_says_the_transports_error_and_is_kept() {
    let mut m = setup_many_with("sandbox-stale-unsent", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Upgrade cut on the way", &format!("sandbox:{}", provider.id));
    m.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let sandbox = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Ran first.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let put = puts_in(&here);

    // Its server now a release behind, and every part sent fails on the way.
    std::fs::write(here.join("boxes").join(&sandbox).join("serving"), "0.0.1").unwrap();
    std::fs::write(here.join("stage-fails"), "").unwrap();
    drop(conn);
    let links = m.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&thread).is_none()).await;
    let why = links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("network") && why.contains("connect timeout 350ms"), "the plugin's own error: {why}");
    assert!(!why.contains("older release than the hub's") && !why.contains("PILL_HUB_SANDBOX_NODE_BIN") && !why.contains("exited 1"), "{why}");
    let failed = lines(&here.join("real-execs")).iter().filter(|r| r.as_str() == "stage-failed 1").count();
    assert!(failed >= 3 && failed % 3 == 0, "a part tried three times in all for each push, then said: {failed}");
    assert!(links.live(&thread).is_none(), "never welcomed");
    assert!(tokio::time::timeout(Duration::from_millis(500), m.provs[0].sandboxd.conns.recv()).await.is_err(), "no link welcomed, so no turn served");
    assert_eq!(links.binding(&thread).map(|b| b.sandbox_id), Some(sandbox.clone()), "its sandbox and files kept");
    assert!(lines(&here.join("destroyed")).is_empty());
    assert_eq!(serving(&here, &sandbox), "0.0.1");

    // The way clear: upgraded in place, the same sandbox.
    std::fs::remove_file(here.join("stage-fails")).unwrap();
    let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox, upgraded in place");
    assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION);
    assert_eq!(puts_in(&here), put + 1);
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");
}

/// A fresh sandbox whose image's `pill-node` is of an older release (its
/// bootstrap exits 2), where the hub's could not get through to it (every
/// part sent fails on the way, `network`): it says the plugin's own code
/// and words, never that its release is older, nor how a dev hub is given
/// one, nor "exited 1".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_image_whose_upgrade_fails_on_the_way_says_the_transports_error() {
    let mut m = setup_many_with("sandbox-older-image-unsent", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&here.join("old/pill-node"), "0.0.1");
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    std::fs::write(here.join("stage-fails"), "").unwrap();
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Older image, cut on the way", &format!("sandbox:{}", provider.id));
    let why = m.hub.sandbox_links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    let runs = lines(&here.join("real-execs"));
    assert!(runs.iter().any(|r| r == "bootstrap 2"), "its bootstrap found the older one: {runs:?}");
    assert!(runs.iter().filter(|r| r.as_str() == "stage-failed 1").count() >= 3, "tried again: {runs:?}");
    assert!(why.contains("network") && why.contains("connect timeout 350ms"), "the plugin's own code and words: {why}");
    assert!(!why.contains("older release than the hub's") && !why.contains("PILL_HUB_SANDBOX_NODE_BIN") && !why.contains("exited 1"), "{why}");
    assert_eq!(puts_in(&here), 0, "never put in");
}

/// A bootstrap its provider's plugin failed (its JSON error on stdout, its
/// stderr empty, exit 1) says the plugin's own code and words, never a
/// blank or "it exited 1".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bootstrap_its_plugin_failed_says_the_plugins_own_error() {
    let mut m = setup_many_with("sandbox-bootstrap-plugin-error", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    std::fs::write(here.join("bootstrap-fails"), "").unwrap();
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Bootstrap refused by the plugin", &format!("sandbox:{}", provider.id));
    let why = m.hub.sandbox_links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.unwrap_err();
    assert!(lines(&here.join("real-execs")).iter().any(|r| r == "bootstrap-failed 1"));
    assert!(why.contains("could not be started") && why.contains("sandbox_stopping: the sandbox is stopping"), "the plugin's own code and words: {why}");
    assert!(!why.contains("exited 1") && !why.trim_end().ends_with(':'), "never blank, never its exit alone: {why}");
}

/// Many sandboxes at one provider whose servers are of an older release,
/// reached again at once: every one is served at once, those no push has a
/// turn for on their older release, and each of those is upgraded in place
/// at its next turn, once one has. Never more pushes of `pill-node` into
/// that provider's sandboxes run at once than its bound.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stale_sandboxes_woken_at_once_at_one_provider_are_upgraded_within_its_push_bound() {
    const SANDBOXES: usize = 4;
    const BOUND: usize = 2;
    let mut m = setup_many_with("sandbox-stale-bounded", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let links = m.hub.sandbox_links.clone();
    links.sandboxes().push_limiter().set_limit(BOUND);
    let provider = m.provs[0].provider.clone();
    let mut made = Vec::new();
    for at in 0..SANDBOXES {
        let thread = thread_at(&mut m, &format!("Stale {at}"), &format!("sandbox:{}", provider.id));
        let (_, conn) = ensure_at(&mut m, &thread, &[0], EnsureOpts::default(), 0).await;
        assert_eq!(serving(&here, &conn.sandbox), pill_hub::config::VERSION);
        made.push((thread, conn));
    }
    let put = puts_in(&here);

    // Every server now a release behind, every link dropped.
    let mut sandboxes = Vec::new();
    for (thread, conn) in made.drain(..) {
        std::fs::write(here.join("boxes").join(&conn.sandbox).join("serving"), "0.0.1").unwrap();
        node_program(&here.join("boxes").join(&conn.sandbox).join("pill/bin/pill-node"), "0.0.1");
        sandboxes.push((thread, conn.sandbox.clone()));
        drop(conn);
    }
    for (thread, _) in &sandboxes {
        wait_for("the dropped link to be seen", || links.live(thread).is_none()).await;
    }
    let _ = std::fs::remove_file(here.join("pushes-at-once"));
    std::fs::write(here.join("push-wait"), "0.5").unwrap();

    // All reached again at once.
    let upgrades: Vec<_> = sandboxes
        .iter()
        .map(|(thread, _)| {
            let (links, thread, provider) = (links.clone(), thread.clone(), provider.clone());
            tokio::spawn(async move { links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await })
        })
        .collect();
    // Kept open: each link is live until its sandbox is upgraded.
    let mut conns = Vec::new();
    for _ in 0..SANDBOXES {
        conns.push(m.provs[0].sandboxd.next().await);
    }
    for upgrade in upgrades {
        upgrade.await.unwrap().unwrap_or_else(|why| panic!("not served: {why}"));
    }
    let mut welcomed: Vec<String> = conns.iter().map(|conn| conn.sandbox.clone()).collect();
    welcomed.sort();
    let mut wanted: Vec<String> = sandboxes.iter().map(|(_, sandbox)| sandbox.clone()).collect();
    wanted.sort();
    assert_eq!(welcomed, wanted, "every one reached again, in place");
    let upgraded = puts_in(&here) - put;
    assert!((BOUND..=SANDBOXES).contains(&upgraded), "a push for each turn there was: {upgraded}");

    // Their next turns, a push's turn free for each: those left are upgraded.
    for (thread, sandbox) in &sandboxes {
        if serving(&here, sandbox) != pill_hub::config::VERSION {
            let (_, conn) = ensure_at(&mut m, thread, &[0], EnsureOpts::default(), 0).await;
            assert_eq!(&conn.sandbox, sandbox, "in place");
            conns.push(conn);
        }
        assert_eq!(serving(&here, sandbox), pill_hub::config::VERSION, "{sandbox} upgraded");
    }
    assert_eq!(puts_in(&here), put + SANDBOXES, "each put in once");
    let at_once: Vec<usize> = lines(&here.join("pushes-at-once")).iter().map(|n| n.trim().parse().unwrap()).collect();
    assert_eq!(at_once.len(), SANDBOXES * 3, "a probe, a part and its putting in place each: {at_once:?}");
    let most = at_once.iter().copied().max().unwrap_or_default();
    assert!((1..=BOUND).contains(&most), "never more than {BOUND} pushes at once into one provider's sandboxes: {at_once:?}");
    assert_eq!(links.sandboxes().push_limiter().available(&provider.id), BOUND, "every permit back");
    assert_eq!(lines(&here.join("created-args")).len(), SANDBOXES, "never made again");
}

/// P1 regression: a hub restarted at N while a turn is open in a sandbox
/// whose server is N-1 never cuts that turn for an upgrade. The open turn's
/// sandbox is reached again and welcomed as it is (said mismatched), the
/// turn goes on and ends there; the next turn finds no turn open on it, so
/// it is upgraded in place to N first and runs there (said matched).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_open_on_an_older_sandbox_server_when_the_hub_restarts_ends_uncut_and_the_next_turn_upgrades() {
    let mut m = setup_many_with("sandbox-restart-older", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Long work over an upgrade", &at);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let sandbox = conn.sandbox.clone();
    let put = puts_in(&here);

    // The hub is upgraded under the open turn: its sandbox's server is now
    // a release behind the hub's.
    std::fs::write(here.join("boxes").join(&sandbox).join("serving"), "0.0.1").unwrap();
    let mut m = m.restart().await;
    drop(conn);
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox, reached again");
    assert_eq!(serving(&here, &sandbox), "0.0.1", "its server untouched under the open turn");
    // Its release is noted as the hub hears the welcome answered, which may
    // come just after the stand-in hands the link over.
    let links = m.hub.sandbox_links.clone();
    wait_for("the older link to be noted", || links.node_versions()["mismatched"] == 1).await;
    let said = links.node_versions();
    assert_eq!(said["mismatched"], 1, "{said}");
    assert_eq!(said["links"][0]["matches"], false, "{said}");
    assert_eq!(said["links"][0]["version"], "0.0.1", "{said}");
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(puts_in(&here), put, "nothing put in under the open turn");
    let view = m.hub.transcripts.view(&thread).unwrap();
    assert!(!view.turn_open && view.last_seq >= last, "the turn ended uncut: {view:?}");

    // The next turn: upgraded in place before it starts, then runs at N.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Next" }));
    conn.closed().await;
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox, "upgraded in place, never made again");
    assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION);
    let (_, next_last) = conn.run_turn(&thread, "Ran next.").await;
    m.member.at_rest(thread.as_str(), next_last - 1, WITHIN);
    assert_eq!(puts_in(&here), put + 1, "the hub's put in once, between the turns");
    let said = m.hub.sandbox_links.node_versions();
    assert_eq!(said["mismatched"], 0, "{said}");
    assert_eq!(said["links"][0]["matches"], true, "{said}");
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");
}

/// Lets a helper of `thread` run over `conn`'s link and opens its turn
/// there (piece 1). The helper.
async fn helper_with_open_turn(conn: &mut Conn, hub: &Hub, thread: &ThreadId) -> ThreadId {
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
    wait_for("the helper's turn to be open", || hub.transcripts.view(&helper).is_some_and(|v| v.turn_open && v.last_seq >= 1)).await;
    helper
}

/// R1: a link kept on an older sandbox server for an open turn stays as it
/// is while a helper's turn is open over it, even once the thread's own
/// turn has ended: the thread's next turn is handed that link (upgrading
/// would restart the server under the helper and cut its turn). Once the
/// helper's turn ends too, the link is no longer handed out, and it is
/// upgraded in place to the hub's release before any turn runs on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_open_turn_keeps_an_older_sandbox_servers_link_until_it_ends() {
    let mut m = setup_many_with("sandbox-older-helper", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Thread with a helper over an upgrade", &format!("sandbox:{}", provider.id));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let helper = helper_with_open_turn(&mut conn, &m.hub, &thread).await;
    let sandbox = conn.sandbox.clone();
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    let put = puts_in(&here);

    // Its server is now a release behind, and its link drops under the
    // open turns: dialled again, and kept as it is for them.
    std::fs::write(here.join("boxes").join(&sandbox).join("serving"), "0.0.1").unwrap();
    drop(conn);
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox);
    let links = m.hub.sandbox_links.clone();
    wait_for("the older link to be kept", || links.node_versions()["mismatched"] == 1).await;

    // The thread's turn ends; the helper's is still open over the link.
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(m.hub.transcripts.view(&helper).is_some_and(|v| v.turn_open), "the helper's turn is still open");
    let at = std::slice::from_ref(&provider);
    assert_eq!(links.use_live(&thread, at, &EnsureOpts::default()), Some(link.clone()), "handed as it is while the helper's turn is open");
    assert_eq!(links.ensure_ready(&thread, at, EnsureOpts::default()).await.as_ref(), Ok(&link), "not upgraded under the helper");
    assert_eq!(serving(&here, &sandbox), "0.0.1", "its server untouched under the helper's turn");
    assert_eq!(puts_in(&here), put, "nothing put in under the helper's turn");

    // The helper's turn ends: no turn open on the link, so it is no longer
    // handed out, and the next reach upgrades it in place to N. (The hub
    // may begin the thread's next turn itself as its helper ends, and that
    // turn's wake upgrades it first: either way it is upgraded once, and
    // in place.)
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
    wait_for("the helper's turn to end", || m.hub.transcripts.view(&helper).is_some_and(|v| !v.turn_open && v.last_seq >= 2)).await;
    if links.use_live(&thread, at, &EnsureOpts::default()).is_some() {
        assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION, "an older server's link is not handed a turn with none open on it");
    }
    let reached = links.ensure_ready(&thread, at, EnsureOpts::default()).await;
    assert!(reached.is_ok(), "{reached:?}");
    assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION, "upgraded in place");
    wait_for("the upgraded link to be noted", || links.node_versions()["mismatched"] == 0 && links.node_versions()["links"][0]["matches"] == true).await;
    assert_eq!(puts_in(&here), put + 1, "the hub's put in once, after the helper's turn");
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");
}

/// A link kept on an older sandbox server for an open turn, with a job of
/// its thread open in it (queued, then running), stays as it is once the
/// turn ends: a reach never restarts the server under the job (the hard
/// pin on `upgrade_live`). Once the job ends, the next reach upgrades it in
/// place to the hub's release, once, the same sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_job_keeps_an_older_sandbox_servers_link_until_it_ends() {
    use pill_proto::wire::{JobOut, JobOutKind};
    let mut m = setup_many_with("sandbox-older-job", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Thread with a job over an upgrade", &format!("sandbox:{}", provider.id));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let sandbox = conn.sandbox.clone();
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    let put = puts_in(&here);

    // Its server is now a release behind, and its link drops under the open
    // turn: dialled again, and kept as it is for it.
    std::fs::write(here.join("boxes").join(&sandbox).join("serving"), "0.0.1").unwrap();
    drop(conn);
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox);
    let links = m.hub.sandbox_links.clone();
    wait_for("the older link to be kept", || links.node_versions()["mismatched"] == 1).await;

    // A job of its thread is told to it, and runs; then the turn ends.
    let job = job_on(&mut m.member, &mut conn, &thread).await;
    let b = links.binding(&thread).unwrap();
    assert!(links.link_has_active_local_job(&b).await, "queued");
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let at = std::slice::from_ref(&provider);
    assert_eq!(links.ensure_ready(&thread, at, EnsureOpts::default()).await.as_ref(), Ok(&link), "not upgraded under its queued job");
    conn.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    job_until(&m.hub, &job, pill_proto::JobState::Running).await;
    assert_eq!(links.ensure_ready(&thread, at, EnsureOpts::default()).await.as_ref(), Ok(&link), "nor under its running job");
    assert_eq!(links.use_live(&thread, at, &EnsureOpts::default()), Some(link.clone()), "handed as it is to a turn that waits");
    assert_eq!(serving(&here, &sandbox), "0.0.1", "its server untouched under the job");
    assert_eq!(puts_in(&here), put, "nothing put in under the job");
    assert!(links.live(&thread).is_some(), "its link never closed under the job");

    // The job ends: the next reach upgrades it in place to N, once.
    conn.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    job_until(&m.hub, &job, pill_proto::JobState::Done).await;
    assert!(!links.link_has_active_local_job(&b).await, "ended");
    let reached = links.ensure_ready(&thread, at, EnsureOpts::default()).await;
    assert!(reached.is_ok(), "{reached:?}");
    assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION, "upgraded in place once the job ended");
    wait_for("the upgraded link to be noted", || links.node_versions()["mismatched"] == 0 && links.node_versions()["links"][0]["matches"] == true).await;
    assert_eq!(puts_in(&here), put + 1, "the hub's put in once, after the job");
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");
}

/// R2 + HC-R2 FU-2 R3: a hub restarted while a thread is running in a
/// sandbox whose turn was handed but not yet begun there (its start not
/// heard: `running && !open`), its server now older than the hub's,
/// reaches it again as it is (recovering): its older server is welcomed,
/// never refused and cut for an upgrade. Once that reach is done its
/// recovering mark is let go, and the older server is still kept as it is
/// for the turn handed on it: neither a wake nor the turn handed again
/// upgrades it in place (BOOTSTRAP's restart would cut the turn, had its
/// node begun it). The node's start comes after the welcome, and the turn
/// runs and ends there. The next turn, a brand-new one never handed on
/// it, upgrades it in place first, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_thread_with_a_handed_turn_not_begun_is_recovered_on_an_older_server_and_upgraded_only_after_it() {
    let mut m = setup_many_with("sandbox-restart-running-not-open", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Handed, not begun", &format!("sandbox:{}", provider.id));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    // Handed and taken, never begun: no piece of it yet.
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    wait_for("the thread to run", || state_of(&mut m.member, &thread) == "running").await;
    assert!(!m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open), "no turn open on it yet");
    let sandbox = conn.sandbox.clone();
    let put = puts_in(&here);

    // The hub is upgraded under it: its server is now a release behind.
    std::fs::write(here.join("boxes").join(&sandbox).join("serving"), "0.0.1").unwrap();
    let mut m = m.restart().await;
    drop(conn);
    let mut again = m.provs[0].sandboxd.next().await;
    assert_eq!(again.sandbox, sandbox, "the same sandbox, reached again");
    // Welcomed as it is while recovering: had the hub refused it for its
    // release, it would have put its own in first and welcomed only that.
    assert_eq!(again.version, "0.0.1", "the older server is welcomed while recovering, never refused");

    // The reach done, its mark is let go: the older link is still kept as
    // it is for the turn handed on it, whatever wakes it.
    let links = m.hub.sandbox_links.clone();
    wait_for("the recovering mark to be let go", || !links.is_recovering(&thread)).await;
    let at = std::slice::from_ref(&provider);
    let link = links.binding(&thread).expect("its binding").link;
    let reached = links.ensure_ready(&thread, at, EnsureOpts::default()).await;
    assert_eq!(reached.as_ref(), Ok(&link), "kept as it is for the turn handed on it");
    assert_eq!(links.use_live(&thread, at, &EnsureOpts::default()), Some(link.clone()), "handed as it is for that turn");
    assert_eq!(serving(&here, &sandbox), "0.0.1", "its server untouched under the turn handed on it");
    assert_eq!(puts_in(&here), put, "nothing put in under the turn handed on it");

    // Its node's start comes after the welcome: the turn runs there, and
    // ends uncut.
    let seq = again.have.iter().find(|a| a.thread == thread).map(|a| a.seq).unwrap_or(0) + 1;
    again.send(&NodeFrame::Entry(mark_piece(&thread, seq, started()))).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let last = end_turn(&mut again, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(serving(&here, &sandbox), "0.0.1", "never restarted under the turn");
    assert_eq!(puts_in(&here), put, "nothing put in under the turn");

    // The next turn, never handed on it: upgraded in place before it
    // starts, then runs at the hub's release.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Next" }));
    again.closed().await;
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox, "upgraded in place, never made again");
    assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION, "upgraded in place");
    let (_, next_last) = conn.run_turn(&thread, "Ran next.").await;
    m.member.at_rest(thread.as_str(), next_last - 1, WITHIN);
    assert_eq!(puts_in(&here), put + 1, "the hub's put in once, after the handed turn");
    wait_for("the upgraded link to be noted", || links.node_versions()["links"][0]["version"] == pill_hub::config::VERSION).await;
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");
}

/// HC-R2 FU-2 R3 (Review 1 M2): an older server held for a turn handed
/// to it and not begun (after a restart) lets the hold go as soon as the
/// member stops that turn before it begins: the record's end of it voids
/// the hold (`void_upgrade_holds`), so the next turn, a brand-new one, is
/// never handed the older server as if it were the held one. It is
/// upgraded in place first, once, and runs there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handed_turn_stopped_before_it_begins_lets_its_older_servers_hold_go_and_the_next_turn_upgrades() {
    let mut m = setup_many_with("sandbox-held-then-stopped", &[("Mock Cloud", CLOUD)], sends_node).await;
    let here = m.provs[0].here.clone();
    real_exec(&here);
    node_program(&node_to_send(&m), pill_hub::config::VERSION);
    let provider = m.provs[0].provider.clone();
    let thread = thread_at(&mut m, "Handed, then stopped", &format!("sandbox:{}", provider.id));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    wait_for("the thread to run", || state_of(&mut m.member, &thread) == "running").await;
    let sandbox = conn.sandbox.clone();
    let put = puts_in(&here);

    // The hub is upgraded under it; its server is a release behind, and is
    // held for the turn handed on it.
    std::fs::write(here.join("boxes").join(&sandbox).join("serving"), "0.0.1").unwrap();
    let mut m = m.restart().await;
    drop(conn);
    let mut again = m.provs[0].sandboxd.next().await;
    assert_eq!((again.sandbox.as_str(), again.version.as_str()), (sandbox.as_str(), "0.0.1"));
    let links = m.hub.sandbox_links.clone();
    wait_for("the recovering mark to be let go", || !links.is_recovering(&thread)).await;
    let at = std::slice::from_ref(&provider);
    let link = links.binding(&thread).expect("its binding").link;
    assert_eq!(links.ensure_ready(&thread, at, EnsureOpts::default()).await.as_ref(), Ok(&link), "held for the turn handed on it");
    assert!(links.upgrade_hold_kept_for_tests(&thread), "held");

    // The member stops it before it begins; its node says so, as
    // `pill-node` does for a turn it never began.
    m.member.done("thread.interrupt", json!({ "thread": thread }));
    let stop = again.until("the stop", |f| if let HubFrame::Interrupt(o) = f { (o.thread == thread).then(|| o.id.clone()) } else { None }).await;
    again.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: None, stopped: true, rotated: false })).await;
    again.send(&NodeFrame::Applied(Applied { id: stop, ok: true, error: None, stopped: false, rotated: false })).await;
    wait_for("the turn to end", || state_of(&mut m.member, &thread) != "running").await;
    wait_for("the hold let go", || !links.upgrade_hold_kept_for_tests(&thread)).await;
    assert_eq!(serving(&here, &sandbox), "0.0.1", "never restarted under the handed turn");
    assert_eq!(puts_in(&here), put, "nothing put in under the handed turn");

    // The next turn, brand new: upgraded in place first, once, and runs.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Next" }));
    again.closed().await;
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox, "upgraded in place, never made again");
    assert_eq!(serving(&here, &sandbox), pill_hub::config::VERSION, "upgraded before the brand-new turn");
    let (next, next_last) = conn.run_turn(&thread, "Ran next.").await;
    assert_eq!(next.message.text, "Next");
    m.member.at_rest(thread.as_str(), next_last - 1, WITHIN);
    assert_eq!(puts_in(&here), put + 1, "the hub's put in once");
    assert_eq!(lines(&here.join("created-args")).len(), 1, "never made again");
}

/// Where a thread runs, as the hub places it (`targets::placing`).
async fn placed_at(hub: &Hub, thread: &str) -> Option<pill_proto::targets::ExecTarget> {
    let id = thread.to_owned();
    hub.record
        .read(move |s| {
            let row = s.find::<pill_proto::Thread>(&id)?.expect("the thread");
            Ok(pill_hub::targets::placing(s, &row)?.map(|p| p.target))
        })
        .await
        .unwrap()
}

/// A role's target places its threads (`Role::target`): in a project whose
/// threads run in any sandbox (`sandbox:auto`), a role that names none runs
/// in a cloud sandbox, and one the member pinned to a machine runs on that
/// machine; a thread's own target still wins. Set as an agent would through
/// the hub (`role_create` and `role_update` take `target`, `clear` empties
/// it, a thread's change is asked of the member) and read back by
/// `record_rows`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_roles_target_places_its_threads_before_the_projects() {
    let mut m = setup_many("sandbox-role-target", &[("Mock Cloud", CLOUD)]).await;
    let mac = m.member.created("node.pair", json!({ "name": "MacBook Pro", "public_key": format!("sha256:{}", "7c".repeat(32)) }));
    let project = m.member.created("project.create", json!({ "name": "Launch" }));
    m.member.done("project.set_target", json!({ "project": project, "target": "sandbox:auto" }));
    let on_mac = format!("node:{mac}");
    let operator = m.member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Operator", "target": on_mac }));
    let roles = m.member.get("read", json!({ "name": "record.rows", "args": { "collection": "roles" } }));
    let rows = roles["rows"].as_array().unwrap_or_else(|| panic!("{roles}"));
    let workhorse = rows.iter().find(|r| r["project_role"] == "workhorse" && r["scope"]["project"] == project.as_str()).unwrap_or_else(|| panic!("{roles}"))["id"].as_str().unwrap().to_owned();
    let row = rows.iter().find(|r| r["id"] == operator.as_str()).unwrap();
    assert_eq!(row["target"], on_mac.as_str(), "record_rows shows a role's target: {row}");
    assert!(rows.iter().find(|r| r["id"] == workhorse.as_str()).unwrap().get("target").is_none(), "none named, none shown");

    // The project's Hive starts its threads in its roles (a member names none): it runs in a sandbox itself, and
    // still starts the role the member pinned to the machine there.
    let hive = m.member.created("thread.create", json!({ "title": "Plan the launch", "harness": "a-harness", "project": project }));
    assert_eq!(placed_at(&m.hub, &hive).await, Some(pill_proto::targets::ExecTarget::SandboxAuto));
    let mut by_hive = as_thread_of(&m.hub, &hive);
    let mut in_role = |title: &str, role: &str| {
        let made = by_hive.cmd("thread.create", json!({ "title": title, "harness": "a-harness", "project": project, "role": role })).unwrap_or_else(|refused| panic!("{refused}"));
        made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("made: {made}")).to_owned()
    };
    let build = in_role("Build the site", &workhorse);
    let drive = in_role("Drive the browser", &operator);
    assert_eq!(placed_at(&m.hub, &build).await, Some(pill_proto::targets::ExecTarget::SandboxAuto));
    assert_eq!(placed_at(&m.hub, &drive).await, Some(on_mac.parse().unwrap()));

    // The workhorse's turn makes its cloud sandbox; no other is made.
    m.member.done("thread.send", json!({ "thread": build, "text": "Build it" }));
    let build_id = ThreadId::parse(&build).unwrap();
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&build_id, "Built.").await;
    m.member.at_rest(&build, last - 1, WITHIN);
    assert_eq!(m.hub.sandbox_links.binding(&build_id).unwrap().provider, m.provs[0].provider.id);
    assert_eq!(lines(&m.provs[0].here.join("created-args")).len(), 1);

    // A thread's own target wins over its role's.
    let cloud = format!("sandbox:{}", m.provs[0].provider.id);
    m.member.done("thread.set_target", json!({ "thread": drive, "target": cloud }));
    assert_eq!(placed_at(&m.hub, &drive).await, Some(cloud.parse().unwrap()));
    m.member.done("thread.set_target", json!({ "thread": drive, "target": null }));

    // A thread asks to move the workhorse onto the machine: asked of the
    // member, not applied, until his yes.
    let sent = by_hive.cmd("role.update", json!({ "role": workhorse, "target": on_mac })).unwrap_or_else(|refused| panic!("{refused}"));
    let ask = &sent["output"]["ask"];
    let (ask_id, part) = (ask["id"].as_str().unwrap_or_else(|| panic!("asked: {sent}")).to_owned(), ask["parts"][0]["id"].as_str().unwrap().to_owned());
    assert_eq!(placed_at(&m.hub, &build).await, Some(pill_proto::targets::ExecTarget::SandboxAuto), "not before the member says yes");
    m.member.done("ask.answer", json!({ "ask": ask_id, "part": part, "value": { "kind": "yes" } }));
    // The workhorse already lives in its cloud sandbox: its role moved to the
    // machine never pulls it out (only its own target does), and it follows
    // the first sandbox it inherits, its project's; a new thread in that role
    // starts on the machine.
    assert_eq!(placed_at(&m.hub, &build).await, Some(pill_proto::targets::ExecTarget::SandboxAuto));
    let made = by_hive.cmd("thread.create", json!({ "title": "Build the docs", "harness": "a-harness", "project": project, "role": workhorse })).unwrap_or_else(|refused| panic!("{refused}"));
    let docs = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("made: {made}")).to_owned();
    assert_eq!(placed_at(&m.hub, &docs).await, Some(on_mac.parse().unwrap()));
    // Emptied by the member: the project's again.
    m.member.done("role.update", json!({ "role": workhorse, "clear": ["target"] }));
    assert_eq!(placed_at(&m.hub, &build).await, Some(pill_proto::targets::ExecTarget::SandboxAuto));
    assert_eq!(placed_at(&m.hub, &docs).await, Some(pill_proto::targets::ExecTarget::SandboxAuto), "a thread that never ran inherits the project's again");
    // Both at once is refused.
    let refused = m.member.cmd("role.update", json!({ "role": operator, "target": on_mac, "clear": ["target"] })).unwrap_err();
    assert!(refused.to_string().contains("both set and emptied"), "{refused}");
}

fn as_thread_of(hub: &Hub, thread: &str) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), now_ms())
}

/// Runs the turn a stand-in node holds for `thread`: applied, started, a
/// line, ended at piece `from + 2`; waits until the thread is at rest.
async fn turn_on_node(node: &mut common::StandIn, member: &mut Client, thread: &ThreadId, from: u64) {
    let turn = node.until("the thread's turn", |f| match f {
        HubFrame::StartTurn(t) if &t.thread == thread => Some(t.clone()),
        _ => None,
    })
    .await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, from, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, from + 1, 1, false, "Done."))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, from + 2, ended(TurnOutcome::Completed)))).await;
    member.at_rest(thread.as_str(), from + 1, WITHIN);
}

/// What Maya, a contact, writes on her line.
async fn maya_says(hub: &Hub, id: &str, text: &str) {
    use pill_proto::command::*;
    let from = pill_proto::ChannelAddress { kind: "phone".into(), address: "+15550111".into() };
    hub.record.hub(id, Command::HubChannelReceived(ChannelReceived::text("imessage", from, text, 1))).await.unwrap();
}

/// The key the Mac of [`a_contact_on_the_mac`] dials with.
const MACS_KEY: &str = "the-key-the-mac-was-given";

/// A hub whose one isolated target is a sandbox provider, and Maya, trusted
/// and set to run on a Mac: her, her conversation, its first turn wanted
/// there and not taken yet.
async fn a_contact_on_the_mac(name: &str) -> (Setup, common::StandIn, NodeId, pill_proto::ContactId, ThreadId) {
    use pill_proto::command::*;
    use pill_proto::*;
    let cloud = Mock { isolated: true, closed_inbound: Some("boat-only"), inbound_modes: None, script: None };
    // A contact's conversation names no role: it runs on the hub's harness.
    let mut m = setup_many_with(name, &[("Mock Cloud", cloud)], |config| config.harness = Some("a-harness".into())).await;
    let p = m.provs.remove(0);
    let mut s = Setup { _scratch: m._scratch, here: p.here, hub: m.hub, clock: m.clock, member: m.member, sandboxd: p.sandboxd, provider: p.provider, gateway: m.gateway };
    let phone = |address: &str| ChannelAddress { kind: "phone".into(), address: address.into() };
    let mac: NodeId = IdGen::new().id(1);
    s.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(MACS_KEY) }));
    let (node, _) = common::StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), mac.as_str(), MACS_KEY).await;
    let plugin = PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    s.hub.record.hub("plugin", Command::HubPluginBuiltIn(plugin)).await.unwrap();
    s.member.done("channel.add", json!({ "name": "imessage", "plugin": "dev.pill.sendblue", "assistant": true, "member_address": phone("+15550100") }));
    maya_says(&s.hub, "maya-1", "hi it's Maya").await;
    let request = s.hub.record.read(|store| Ok(store.all::<AssistantRequest>()?.remove(0).id)).await.unwrap();
    s.member.done("assistant.contact.approve", json!({ "request": request, "access": { "tier": "trusted" }, "runs_at": format!("node:{mac}"), "name": "Maya" }));
    let (maya, hers) = s
        .hub
        .record
        .read(|store| {
            let maya = store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").expect("Maya").id;
            let hers = store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == maya)).expect("her conversation").id;
            Ok((maya, hers))
        })
        .await
        .unwrap();
    (s, node, mac, maya, hers)
}

/// A trusted contact at work on a machine, cut down to read only where the
/// one isolated target there is is a sandbox provider: its turn on the
/// machine is stopped and its harness there ended, and its conversation goes
/// on in an isolated sandbox of its own, given what was said so far. Never
/// stranded on the machine it lived on, nor run there again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_downgraded_contact_is_stopped_on_the_machine_and_goes_on_in_a_sandbox() {
    use pill_proto::*;
    let (mut s, mut node, mac, maya, hers) = a_contact_on_the_mac("sandbox-contact-downgrade").await;
    // One turn over on the Mac, and one under way there.
    turn_on_node(&mut node, &mut s.member, &hers, 1).await;
    maya_says(&s.hub, "maya-2", "and the invoices?").await;
    let turn = node.until("her second turn", |f| match f {
        HubFrame::StartTurn(t) if t.thread == hers => Some(t.clone()),
        _ => None,
    });
    let turn = turn.await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&hers, 4, started()))).await;
    let row = |hub: &Hub| {
        let (record, id) = (hub.record.clone(), hers.clone());
        async move { record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().unwrap() }
    };
    let before = row(&s.hub).await;
    assert!(before.node.as_ref() == Some(&mac) && !before.turn_isolated, "the premise: at work on the Mac");

    s.member.done("assistant.contact.set_tier", json!({ "contact": maya, "access": { "tier": "read_only" } }));
    let provider = s.provider.id.clone();
    assert_eq!(row(&s.hub).await.runs_at, Some(RunsAt::Sandbox(provider.clone())), "the one isolated target there is");
    let mut stopped = false;
    node.until("its harness on the Mac ended, its turn stopped first", |f| match f {
        HubFrame::Interrupt(order) if order.thread == hers => {
            stopped = true;
            None
        }
        HubFrame::EndThread(order) if order.thread == hers => Some(()),
        _ => None,
    })
    .await;
    assert!(stopped);
    // Written before her stopped turn is over on the Mac: kept out of it,
    // and what her next turn is for.
    maya_says(&s.hub, "maya-3", "still there?").await;
    node.send(&NodeFrame::Entry(mark_piece(&hers, 5, ended(TurnOutcome::Interrupted)))).await;
    let dialled = tokio::time::timeout(Duration::from_secs(20), s.sandboxd.conns.recv()).await;
    let Ok(Some(mut conn)) = dialled else {
        let at = row(&s.hub).await;
        let entry = s.hub.record.read(|store| store.all::<QueueEntry>()).await.unwrap();
        panic!("her sandbox was never dialled: made {:?}; bound {:?}; queue {entry:?}; row {at:#?}", lines(&s.here.join("created-args")), s.hub.sandbox_links.binding(&hers));
    };
    let created = lines(&s.here.join("created-args"));
    assert!(created.len() == 1 && created[0].contains("--isolated"), "{created:?}");
    let made = conn
        .until("her turn in the sandbox", |f| match f {
            HubFrame::StartTurn(t) if t.thread == hers => Some(t.clone()),
            _ => None,
        })
        .await;
    assert!(made.message.text.contains("still there?"), "{:?}", made.message.text);
    let now = row(&s.hub).await;
    assert!(now.node.is_none() && now.turn_in_sandbox && now.turn_isolated, "off the Mac, and known to be isolated: {now:?}");
    assert_eq!(now.turn_sandbox_provider, Some(provider));
}

/// Cut down while the machine she ran on is away, and answered in a sandbox
/// before it is back: her harness may be up there still, with what it left
/// running, and it is ended as soon as the machine is back, though her
/// conversation runs isolated, and elsewhere, by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_harness_on_a_machine_away_is_ended_once_it_is_back() {
    let (mut s, mut node, mac, maya, hers) = a_contact_on_the_mac("sandbox-contact-mac-away").await;
    turn_on_node(&mut node, &mut s.member, &hers, 1).await;
    node.close().await;
    wait_for("the Mac, away", || !s.hub.nodes.outbox().connected(&mac)).await;
    s.member.done("assistant.contact.set_tier", json!({ "contact": maya, "access": { "tier": "read_only" } }));
    maya_says(&s.hub, "maya-2", "still there?").await;
    let dialled = tokio::time::timeout(WITHIN, s.sandboxd.conns.recv()).await;
    let mut conn = dialled.expect("her sandbox is dialled").expect("a connection");
    let turn = conn
        .until("her turn in the sandbox", |f| match f {
            HubFrame::StartTurn(t) if t.thread == hers => Some(t.clone()),
            _ => None,
        })
        .await;
    assert!(turn.message.text.contains("still there?"), "{:?}", turn.message.text);
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let begun = pill_proto::wire::TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: Some(turn.turn_id().expect("the hub names it")) };
    conn.send(&NodeFrame::Entry(mark_piece(&hers, 4, begun))).await;
    let row = || {
        let id = hers.clone();
        s.hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str()))
    };
    for _ in 0..200 {
        if row().await.unwrap().unwrap().session_isolated {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let now = row().await.unwrap().unwrap();
    assert!(now.node.is_none() && now.session_isolated, "the premise: nothing of the thread says the Mac now: {now:?}");

    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), mac.as_str(), MACS_KEY).await;
    node.until("the end of her harness on the Mac", |f| match f {
        HubFrame::EndThread(order) if order.thread == hers => Some(()),
        _ => None,
    })
    .await;
}

/// A thread that already lives on a machine keeps running there when its
/// project, its role or where new runs start moves to a cloud sandbox it
/// cannot run in: never stranded with "it stays there". A new thread in the
/// same project starts in the sandbox; a target of the thread's own takes
/// it off its machine and back, its conversation carried (Thread Mobility).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_on_a_machine_keeps_running_there_when_what_it_inherits_moves_to_a_sandbox() {
    let mut m = setup_many("sandbox-node-bound", &[("Mock Cloud", CLOUD)]).await;
    let provider = m.provs[0].provider.id.clone();
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    let project = m.member.created("project.create", json!({ "name": "Launch" }));
    let talk = m.member.created("thread.create", json!({ "title": "Plan the launch", "harness": "a-harness", "project": project, "folder": MAC_REPO }));
    let talk_id = ThreadId::parse(&talk).unwrap();

    // Its first turn runs on the Mac, where it then lives.
    m.member.done("thread.send", json!({ "thread": talk, "text": "First" }));
    turn_on_node(&mut node, &mut m.member, &talk_id, 1).await;
    assert_eq!(m.member.thread(&talk).0["node"], mac.as_str());
    let on_mac = Some(pill_proto::targets::ExecTarget::Node { node: mac.clone() });

    // The project moves to any sandbox: the thread stays on the Mac, and
    // its next turn runs there.
    m.member.done("project.set_target", json!({ "project": project, "target": "sandbox:auto" }));
    assert_eq!(placed_at(&m.hub, &talk).await, on_mac);
    m.member.done("thread.send", json!({ "thread": talk, "text": "Second" }));
    turn_on_node(&mut node, &mut m.member, &talk_id, 4).await;
    assert_eq!(m.member.thread(&talk).0["node"], mac.as_str());

    // A new thread there starts in a cloud sandbox.
    let fresh = m.member.created("thread.create", json!({ "title": "Build the site", "harness": "a-harness", "project": project }));
    let fresh_id = ThreadId::parse(&fresh).unwrap();
    assert_eq!(placed_at(&m.hub, &fresh).await, Some(pill_proto::targets::ExecTarget::SandboxAuto));
    m.member.done("thread.send", json!({ "thread": fresh, "text": "Build it" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&fresh_id, "Built.").await;
    m.member.at_rest(&fresh, last - 1, WITHIN);
    assert_eq!(m.hub.sandbox_links.binding(&fresh_id).unwrap().provider, provider);

    // Where new runs start, and the thread's role, the same.
    m.member.done("project.set_target", json!({ "project": project, "target": null }));
    m.member.done("workspace.set_target", json!({ "target": format!("sandbox:{provider}") }));
    assert_eq!(placed_at(&m.hub, &talk).await, on_mac);
    m.member.done("workspace.set_target", json!({ "target": null }));
    let role = m.member.thread(&talk).0["role"].as_str().expect("the discussion's Hive role").to_owned();
    m.member.done("role.update", json!({ "role": role, "target": format!("sandbox:{provider}") }));
    assert_eq!(placed_at(&m.hub, &talk).await, on_mac);
    m.member.done("thread.send", json!({ "thread": talk, "text": "Third" }));
    turn_on_node(&mut node, &mut m.member, &talk_id, 7).await;

    // Review 1 P2-1: its own target set while it is idle, then cleared (or
    // set back) before its next turn, moves nothing. It still lives on the
    // Mac, its inherited sandbox never strands it, and its next turn runs
    // there.
    for back in [serde_json::Value::Null, json!(format!("node:{mac}"))] {
        m.member.done("thread.set_target", json!({ "thread": talk, "target": format!("sandbox:{provider}") }));
        m.member.done("thread.set_target", json!({ "thread": talk, "target": back }));
        assert_eq!(m.member.thread(&talk).0["node"], mac.as_str(), "{back}");
    }
    m.member.done("thread.set_target", json!({ "thread": talk, "target": null }));
    assert_eq!(placed_at(&m.hub, &talk).await, on_mac);
    m.member.done("thread.send", json!({ "thread": talk, "text": "Third and a half" }));
    turn_on_node(&mut node, &mut m.member, &talk_id, 10).await;
    assert_eq!(m.member.thread(&talk).0["node"], mac.as_str());

    // Thread Mobility Slice 2: its own target moves it off the Mac into a
    // cloud sandbox of its own. Made there in the sandbox's workspace (never
    // the Mac's folder), given its tools, and its harness started afresh
    // with the conversation so far.
    m.member.done("thread.set_target", json!({ "thread": talk, "target": format!("sandbox:{provider}") }));
    m.member.done("thread.send", json!({ "thread": talk, "text": "Fourth" }));
    let mut boxed = m.provs[0].sandboxd.next().await;
    let (mut made, mut tooled) = (None, false);
    let turn = boxed
        .until("its first turn in the sandbox", |f| match f {
            HubFrame::CreateThread(c) if c.thread == talk_id => {
                made = Some(c.clone());
                None
            }
            HubFrame::Tools(t) if t.thread == talk_id => {
                tooled = true;
                None
            }
            HubFrame::StartTurn(t) if t.thread == talk_id => Some(t.clone()),
            _ => None,
        })
        .await;
    let made = made.expect("made in the sandbox");
    assert_ne!(made.folder.as_deref(), Some(MAC_REPO), "the Mac's folder never goes into the sandbox: {made:?}");
    assert_eq!(made.folder, m.hub.sandbox_links.workspace_of(&talk_id), "{made:?}");
    assert!(!made.worktree && made.moved, "{made:?}");
    assert!(tooled, "its tools are sent where it moved");
    let fork = turn.fork.clone().expect("the conversation so far is carried");
    assert!(fork.earlier.contains("Done."), "{fork:?}");
    assert!(turn.opening.is_some(), "opened whole where it moved");
    boxed.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    boxed.send(&NodeFrame::Entry(mark_piece(&talk_id, 13, started()))).await;
    boxed.send(&NodeFrame::Entry(text_piece(&talk_id, 14, 1, false, "Built in the sandbox."))).await;
    // Mid-turn, it moves itself back to the Mac and says what it goes on
    // with there: queued, never steered into this turn.
    let mut as_talk = as_thread_of(&m.hub, &talk);
    as_talk.done("thread.set_target", json!({ "thread": talk, "target": format!("node:{mac}"), "continue_with": "Now finish it on the Mac." }));
    boxed.send(&NodeFrame::Entry(mark_piece(&talk_id, 15, ended(TurnOutcome::Completed)))).await;
    assert!(m.member.thread(&talk).0["node"].is_null(), "in its sandbox it lives on no machine");

    // Its turn over, the next runs on the Mac at once with those words: made
    // there again, its tools sent again, and started afresh with all of it.
    let (mut remade, mut retooled) = (None, false);
    let back = node
        .until("its turn back on the Mac", |f| match f {
            HubFrame::CreateThread(c) if c.thread == talk_id => {
                remade = Some(c.clone());
                None
            }
            HubFrame::Tools(t) if t.thread == talk_id => {
                retooled = true;
                None
            }
            HubFrame::StartTurn(t) if t.thread == talk_id => Some(t.clone()),
            _ => None,
        })
        .await;
    assert_eq!(back.message.text, "Now finish it on the Mac.");
    assert!(remade.is_some_and(|c| c.moved), "made again where it came back to");
    assert!(retooled, "its tools sent again on the Mac");
    let fork = back.fork.clone().expect("carried back");
    assert!(fork.earlier.contains("Built in the sandbox."), "{fork:?}");
    node.applied(&back.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&talk_id, 16, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&talk_id, 17, 1, false, "Finished."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&talk_id, 18, ended(TurnOutcome::Completed)))).await;
    m.member.at_rest(&talk, 17, WITHIN);
    assert_eq!(m.member.thread(&talk).0["node"], mac.as_str(), "it lives on the Mac again");

    // `itm_01MA9CEQ2942NBFV1D2X0SEEN9` P2-N1: back on the Mac, the sandbox
    // binding it kept from before (its link away now) never makes an ask
    // it raises a sandbox's: what it names is read on the Mac and kept with
    // the ask, never refused as its sandbox being away.
    let link = m.hub.sandbox_links.binding(&talk_id).expect("its sandbox binding, kept").link;
    drop(boxed);
    wait_for("its sandbox's link away", || !m.hub.nodes.outbox().connected(&link)).await;
    assert!(m.hub.sandbox_links.thread_link(&talk_id).is_some(), "still bound to its sandbox, asleep");
    let raising = {
        let socket = m.hub.config.socket.clone();
        let token = m.hub.tokens.for_thread(&talk_id, now_ms()).unwrap();
        tokio::task::spawn_blocking(move || {
            let mut client = Client::connect(&socket, json!({ "kind": "thread", "token": token }));
            wait_token_good(&mut client);
            client.cmd(
                "ask.raise",
                json!({
                    "title": "The launch plan's chart",
                    "context": "The launch plan needs its chart checked before Friday; each answer says whether it ships.",
                    "blocks": [{ "kind": "media", "src": "plan.svg" }],
                    "parts": [{ "kind": "choice", "question": "Ship it?", "options": [{ "id": "y", "label": "Ship", "consequence": "Ships." }, { "id": "n", "label": "Redo", "consequence": "Waits." }] }],
                }),
            )
        })
    };
    let order = node.until("the ask's file, read on the Mac", file_read_of).await;
    assert_eq!(order.thread.as_ref(), Some(&talk_id));
    node.send(&piece_for(&order, MARK_SVG, None)).await;
    raising.await.unwrap().expect("raised from the Mac, never refused as a sandbox's");
    let rows = m.member.get("rows", json!({ "kind": "ask" }));
    let src = rows.as_array().cloned().unwrap_or_default().into_iter().map(|r| r["row"].clone()).find(|a| a["title"] == "The launch plan's chart").expect("the ask")["blocks"][0]["src"].as_str().unwrap_or_default().to_owned();
    assert!(src.starts_with("pill-att://att_"), "kept with the ask: {src}");
}

/// `itm_01MA5HFVG9PPPAM863DTWAGBP4`, the mirror of the test above: a
/// thread that already lives in a cloud sandbox of its own keeps running
/// there when its project moves to a machine, never pulled onto the Mac
/// (and then trapped there once the project moves back). A new thread in
/// the same project starts on the Mac; the project moved back to any
/// sandbox, the thread follows it. Only a target of its own moves it onto
/// the Mac, made there with its tools and its conversation carried.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_cloud_sandbox_keeps_running_there_when_what_it_inherits_moves_to_a_machine() {
    let mut m = setup_many("sandbox-sandbox-bound", &[("Mock Cloud", CLOUD)]).await;
    let provider = m.provs[0].provider.id.clone();
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    let project = m.member.created("project.create", json!({ "name": "Launch" }));
    m.member.done("project.set_target", json!({ "project": project, "target": "sandbox:auto" }));
    let talk = m.member.created("thread.create", json!({ "title": "Build the site", "harness": "a-harness", "project": project }));
    let talk_id = ThreadId::parse(&talk).unwrap();
    let in_its_sandbox = Some(pill_proto::targets::ExecTarget::Sandbox { provider: provider.clone() });

    // Its first turn runs in a cloud sandbox of its own, where it then
    // lives: on no machine, its provider kept once the turn is over.
    m.member.done("thread.send", json!({ "thread": talk, "text": "First" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&talk_id, "Built.").await;
    m.member.at_rest(&talk, last - 1, WITHIN);
    let (row, _) = m.member.thread(&talk);
    assert!(row["node"].is_null(), "{row}");
    assert_eq!(row["sandbox_provider"], provider.as_str(), "{row}");

    // The project moves to the Mac: the thread stays in its sandbox, and
    // its next turn runs there.
    m.member.done("project.set_target", json!({ "project": project, "target": format!("node:{mac}") }));
    assert_eq!(placed_at(&m.hub, &talk).await, in_its_sandbox);
    m.member.done("thread.send", json!({ "thread": talk, "text": "Second" }));
    let (turn, last) = conn.run_turn(&talk_id, "Added.").await;
    m.member.at_rest(&talk, last - 1, WITHIN);
    assert!(turn.fork.is_none(), "its own session goes on in the same sandbox");
    let (row, _) = m.member.thread(&talk);
    assert!(row["node"].is_null(), "never pulled onto the Mac: {row}");
    assert_eq!(row["sandbox_provider"], provider.as_str());
    assert_eq!(m.hub.sandbox_links.binding(&talk_id).unwrap().provider, provider);

    // A new thread there starts on the Mac.
    let fresh = m.member.created("thread.create", json!({ "title": "Plan the launch", "harness": "a-harness", "project": project, "folder": MAC_REPO }));
    let fresh_id = ThreadId::parse(&fresh).unwrap();
    assert_eq!(placed_at(&m.hub, &fresh).await, Some(pill_proto::targets::ExecTarget::Node { node: mac.clone() }));
    m.member.done("thread.send", json!({ "thread": fresh, "text": "Plan it" }));
    turn_on_node(&mut node, &mut m.member, &fresh_id, 1).await;
    assert_eq!(m.member.thread(&fresh).0["node"], mac.as_str());

    // Its project cleared, or where new runs start on the Mac: still its
    // sandbox.
    m.member.done("project.set_target", json!({ "project": project, "target": null }));
    assert_eq!(placed_at(&m.hub, &talk).await, in_its_sandbox);
    m.member.done("workspace.set_target", json!({ "target": format!("node:{mac}") }));
    assert_eq!(placed_at(&m.hub, &talk).await, in_its_sandbox);
    m.member.done("workspace.set_target", json!({ "target": null }));

    // The project moved back to any sandbox: followed, never trapped on the
    // Mac; its next turn runs in its sandbox again.
    m.member.done("project.set_target", json!({ "project": project, "target": "sandbox:auto" }));
    assert_eq!(placed_at(&m.hub, &talk).await, Some(pill_proto::targets::ExecTarget::SandboxAuto));
    m.member.done("thread.send", json!({ "thread": talk, "text": "Third" }));
    let (_, last) = conn.run_turn(&talk_id, "Added more.").await;
    m.member.at_rest(&talk, last - 1, WITHIN);
    assert!(m.member.thread(&talk).0["node"].is_null());

    // Its own target set while it is idle, then cleared before its next
    // turn, moves nothing: it still lives in its sandbox.
    m.member.done("project.set_target", json!({ "project": project, "target": format!("node:{mac}") }));
    m.member.done("thread.set_target", json!({ "thread": talk, "target": format!("node:{mac}") }));
    m.member.done("thread.set_target", json!({ "thread": talk, "target": null }));
    let (row, _) = m.member.thread(&talk);
    assert!(row["node"].is_null(), "{row}");
    assert_eq!(row["sandbox_provider"], provider.as_str());
    assert_eq!(placed_at(&m.hub, &talk).await, in_its_sandbox);

    // Thread Mobility Slice 2: its own target moves it onto the Mac, made
    // there, given its tools and its conversation so far. It lives on the
    // Mac then, in no sandbox.
    m.member.done("thread.set_target", json!({ "thread": talk, "target": format!("node:{mac}") }));
    m.member.done("thread.send", json!({ "thread": talk, "text": "Fourth" }));
    let (mut made, mut tooled) = (None, false);
    let turn = node
        .until("its turn on the Mac", |f| match f {
            HubFrame::CreateThread(c) if c.thread == talk_id => {
                made = Some(c.clone());
                None
            }
            HubFrame::Tools(t) if t.thread == talk_id => {
                tooled = true;
                None
            }
            HubFrame::StartTurn(t) if t.thread == talk_id => Some(t.clone()),
            _ => None,
        })
        .await;
    assert!(made.is_some_and(|c| c.moved), "made on the Mac it moved to");
    assert!(tooled, "its tools are sent where it moved");
    let fork = turn.fork.clone().expect("the conversation so far is carried");
    assert!(fork.earlier.contains("Added more."), "{fork:?}");
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&talk_id, last + 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&talk_id, last + 2, 1, false, "On the Mac."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&talk_id, last + 3, ended(TurnOutcome::Completed)))).await;
    m.member.at_rest(&talk, last + 2, WITHIN);
    let (row, _) = m.member.thread(&talk);
    assert_eq!(row["node"], mac.as_str(), "it lives on the Mac now: {row}");
    assert!(row["sandbox_provider"].is_null(), "and in no sandbox: {row}");
}

/// #27609 / #27628: a thread its machine lost (its store gone, or a move
/// the hub took for made there) is refused its turn with "this node has no
/// thread". It is made there again on a new turn of the same message, given
/// its tools, its whole opening and its conversation so far, though nothing
/// says it moved, and where it ran is noted once that turn is taken. Refused
/// so again for the same message, the turn fails as a refused one does,
/// never in a loop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_its_machine_lost_is_made_there_again_with_its_conversation_once() {
    let mut m = setup_many("lost-thread-remade", &[("Mock Cloud", CLOUD)]).await;
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    let talk = m.member.created("thread.create", json!({ "title": "Lost and found", "harness": "a-harness" }));
    let talk_id = ThreadId::parse(&talk).unwrap();
    m.member.done("thread.send", json!({ "thread": talk, "text": "First" }));
    turn_on_node(&mut node, &mut m.member, &talk_id, 1).await;
    let lost = format!("this node has no thread {talk}");
    let refuse = |id: &str| NodeFrame::Applied(Applied { id: id.to_owned(), ok: false, error: Some(lost.clone()), stopped: false, rotated: false });
    let turn_of = |f: &HubFrame| match f {
        HubFrame::StartTurn(t) if t.thread == talk_id => Some(t.clone()),
        _ => None,
    };

    // (a) The Mac lost it: refused, then made again with all of it.
    m.member.done("thread.send", json!({ "thread": talk, "text": "Second" }));
    let first = node.until("its turn", turn_of).await;
    node.send(&refuse(&first.id)).await;
    let (mut remade, mut tooled) = (None, false);
    let again = node
        .until("its turn again", |f| match f {
            HubFrame::CreateThread(c) if c.thread == talk_id => {
                remade = Some(c.clone());
                None
            }
            HubFrame::Tools(t) if t.thread == talk_id => {
                tooled = true;
                None
            }
            HubFrame::StartTurn(t) if t.thread == talk_id => Some(t.clone()),
            _ => None,
        })
        .await;
    assert!(remade.is_some(), "made there again");
    assert!(tooled, "its tools sent again");
    assert_ne!(again.id, first.id, "a new turn, never the refused frame again");
    assert_eq!(again.message.text, "Second");
    assert!(again.opening.is_some(), "opened whole");
    let fork = again.fork.clone().expect("its conversation carried");
    assert!(fork.earlier.contains("Done."), "{fork:?}");
    node.applied(&again.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&talk_id, 4, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&talk_id, 5, 1, false, "Found."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&talk_id, 6, ended(TurnOutcome::Completed)))).await;
    m.member.at_rest(&talk, 5, WITHIN);
    assert_eq!(m.hub.transcripts.view(&talk_id).unwrap().last_host, Some(pill_hub::transcripts::Host::Node(mac.clone())), "where it ran, noted once taken");

    // (b) Refused so again for the same message: made again once, then the
    // turn fails, and nothing more is sent for it.
    m.member.done("thread.send", json!({ "thread": talk, "text": "Third" }));
    let first = node.until("its turn", turn_of).await;
    node.send(&refuse(&first.id)).await;
    let again = node.until("its turn again", turn_of).await;
    assert_ne!(again.id, first.id);
    node.send(&refuse(&again.id)).await;
    let mut row = serde_json::Value::Null;
    let until = tokio::time::Instant::now() + WITHIN;
    while row["last_turn"]["how"] != "failed" {
        assert!(tokio::time::Instant::now() < until, "the turn never failed: {row}");
        tokio::time::sleep(Duration::from_millis(50)).await;
        row = m.member.thread(&talk).0;
    }
    assert!(row["last_turn"]["reason"].as_str().unwrap_or_default().contains("has no thread"), "{row}");
    let quiet = tokio::time::Instant::now() + Duration::from_secs(1);
    while tokio::time::Instant::now() < quiet {
        match node.next(Duration::from_millis(200)).await {
            Ok(frame) => assert!(turn_of(&frame).is_none(), "never handed again: {frame:?}"),
            Err(_) => continue,
        }
    }
}

/// Whether `targets` (a `places.targets` answer) offers `target`, and its
/// reason when it cannot take a run now. None: not offered at all.
fn offered_as(targets: &serde_json::Value, target: &str) -> Option<(bool, Option<String>)> {
    targets["groups"]
        .as_array()
        .unwrap_or_else(|| panic!("{targets}"))
        .iter()
        .flat_map(|g| g["targets"].as_array().unwrap().iter())
        .find(|t| t["target"] == target)
        .map(|t| (t["available"].as_bool().unwrap_or(false), t["reason"].as_str().map(str::to_owned)))
}

/// One-off placement (Slice 1): `places.targets` offers the owner's thread
/// that lives on a machine every target its project reaches for its
/// project (never "it stays there"), holds it to its machine as itself, and
/// refuses another project's;
/// a sandbox provider whose reach leaves the project out is not offered,
/// and `sandbox:auto` passes over it when it makes the thread's sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn places_targets_offer_a_machine_thread_every_reachable_target_and_auto_skips_an_unreached_provider() {
    let mut m = setup_many("sandbox-places-reach", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let (lab_sandbox, cloud) = (m.provs[0].provider.id.clone(), m.provs[1].provider.id.clone());
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    let project = m.member.created("project.create", json!({ "name": "Launch" }));
    let other = m.member.created("project.create", json!({ "name": "Other" }));
    let talk = m.member.created("thread.create", json!({ "title": "Plan the launch", "harness": "a-harness", "project": project }));
    let talk_id = ThreadId::parse(&talk).unwrap();
    m.member.done("thread.send", json!({ "thread": talk, "text": "First" }));
    turn_on_node(&mut node, &mut m.member, &talk_id, 1).await;
    assert_eq!(m.member.thread(&talk).0["node"], mac.as_str());

    let (on_mac, in_lab, in_cloud) = (format!("node:{mac}"), format!("sandbox:{lab_sandbox}"), format!("sandbox:{cloud}"));
    let mut as_talk = as_thread_of(&m.hub, &talk);
    // For its project (one-off work): every target, none held to the Mac.
    let seen = as_talk.get("read", json!({ "name": "places.targets", "args": { "project": project } }));
    for t in [&on_mac, &in_lab, &in_cloud, &"sandbox:auto".to_owned()] {
        let (_, reason) = offered_as(&seen, t).unwrap_or_else(|| panic!("{t} offered: {seen}"));
        assert!(!reason.as_deref().unwrap_or_default().contains("stays there"), "{t}: {seen}");
    }
    // As itself: it moves to any of them with what it carries (Thread
    // Mobility), never held to the Mac.
    let itself = as_talk.get("read", json!({ "name": "places.targets", "args": {} }));
    for t in [&in_lab, &in_cloud] {
        let (_, reason) = offered_as(&itself, t).unwrap_or_else(|| panic!("{t} offered: {itself}"));
        assert!(!reason.as_deref().unwrap_or_default().contains("stays there"), "{t}: {itself}");
    }
    let refused = as_talk.try_get("read", json!({ "name": "places.targets", "args": { "project": other } })).unwrap_err();
    assert!(refused.to_string().contains("its own project only"), "{refused}");

    // Lab Sandbox serves the other project alone.
    let only_other = json!({ "projects": { "kind": "only", "projects": [other] }, "threads": { "kind": "none" } });
    m.member.done("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": lab_sandbox }, "reach": only_other }));
    let seen = as_talk.get("read", json!({ "name": "places.targets", "args": { "project": project } }));
    assert_eq!(offered_as(&seen, &in_lab), None, "{seen}");
    assert!(offered_as(&seen, &in_cloud).is_some(), "{seen}");
    assert_eq!(offered_as(&seen, "sandbox:auto"), None, "one provider left reaches it: {seen}");
    let for_other = m.member.get("read", json!({ "name": "places.targets", "args": { "project": other } }));
    assert!(offered_as(&for_other, &in_lab).is_some(), "{for_other}");
    let refused = m.member.cmd("project.set_target", json!({ "project": project, "target": in_lab })).unwrap_err();
    assert!(refused.to_string().contains("does not reach"), "{refused}");

    // In any sandbox: Lab Sandbox, first in order, is passed over.
    m.member.done("project.set_target", json!({ "project": project, "target": "sandbox:auto" }));
    let fresh = m.member.created("thread.create", json!({ "title": "Build the site", "harness": "a-harness", "project": project }));
    let fresh_id = ThreadId::parse(&fresh).unwrap();
    m.member.done("thread.send", json!({ "thread": fresh, "text": "Build it" }));
    let mut conn = m.provs[1].sandboxd.next().await;
    let (_, last) = conn.run_turn(&fresh_id, "Built.").await;
    m.member.at_rest(&fresh, last - 1, WITHIN);
    assert_eq!(m.hub.sandbox_links.binding(&fresh_id).unwrap().provider, cloud);
    assert!(lines(&m.provs[0].here.join("created-args")).is_empty(), "Lab Sandbox never made one");

    // Having run in its own sandbox, it moves onto the Mac with what it
    // carries (Thread Mobility): its own view offers the Mac, as its
    // project's does for one-off work, and the move is taken.
    let mut as_fresh = as_thread_of(&m.hub, &fresh);
    let itself = as_fresh.get("read", json!({ "name": "places.targets", "args": {} }));
    let (_, reason) = offered_as(&itself, &on_mac).unwrap_or_else(|| panic!("{itself}"));
    assert!(!reason.as_deref().unwrap_or_default().contains("stays in a sandbox"), "{itself}");
    let for_project = as_fresh.get("read", json!({ "name": "places.targets", "args": { "project": project } }));
    assert!(offered_as(&for_project, &on_mac).is_some(), "{for_project}");
    as_fresh.done("thread.set_target", json!({ "thread": fresh, "target": on_mac }));
}

/// A sandbox provider with no reach of its own (every one from before
/// reach) serves a sealed compartment's work as before: offered there, and
/// its thread runs in its sandbox. An explicit reach that does not name the
/// compartment hides it there; one that names it shows it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_project_keeps_a_default_reach_provider_and_an_explicit_reach_holds() {
    let mut m = setup_many("sandbox-sealed-reach", &[("Mock Cloud", CLOUD)]).await;
    let cloud = m.provs[0].provider.id.clone();
    let in_cloud = format!("sandbox:{cloud}");
    let compartment = m.member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    let vault = m.member.created("project.create", json!({ "name": "Vault" }));
    m.member.done("project.set_compartment", json!({ "project": vault, "compartment": compartment }));
    let seen = m.member.get("read", json!({ "name": "places.targets", "args": { "project": vault } }));
    assert!(offered_as(&seen, &in_cloud).is_some(), "{seen}");
    m.member.done("project.set_target", json!({ "project": vault, "target": in_cloud }));
    let thread = m.member.created("thread.create", json!({ "title": "In the vault", "harness": "a-harness", "project": vault }));
    let thread_id = ThreadId::parse(&thread).unwrap();
    m.member.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread_id, "Built.").await;
    m.member.at_rest(&thread, last - 1, WITHIN);
    assert_eq!(m.hub.sandbox_links.binding(&thread_id).unwrap().provider, cloud);

    // An explicit reach of every open project leaves the sealed one out.
    m.member.done("project.set_target", json!({ "project": vault, "target": null }));
    m.member.done("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": cloud }, "reach": {}, "force": true }));
    let seen = m.member.get("read", json!({ "name": "places.targets", "args": { "project": vault } }));
    assert_eq!(offered_as(&seen, &in_cloud), None, "{seen}");
    // Naming the compartment shows it again.
    m.member.done("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": cloud }, "reach": { "projects": { "kind": "compartments", "compartments": [compartment] } } }));
    let seen = m.member.get("read", json!({ "name": "places.targets", "args": { "project": vault } }));
    assert!(offered_as(&seen, &in_cloud).is_some(), "{seen}");
}

/// Whether the hub sent a machine anything that would place `thread` there:
/// the thread made, its turn, or a stop for it.
fn places_it(frame: &HubFrame, thread: &ThreadId) -> bool {
    matches!(frame, HubFrame::StartTurn(_) | HubFrame::CreateThread(_) | HubFrame::Interrupt(_)) && serde_json::to_string(frame).unwrap().contains(thread.as_str())
}

/// `itm_01M9VMF4PEZ00313PVP0WKJMDA`: a sealed thread let into a cloud
/// sandbox of its own (at no place, on no node) whose target is cleared
/// after the record let it in, while its sandbox is still being made, is
/// never sent to a machine of the workspace: with no target the places
/// would send its turn to any connected node, where nothing reaches its
/// sealed work. The runner reads where it may run as `hub.turn_started`
/// judges it, so the turn fails at once saying why, its message still
/// queued, and nothing of it is noted for the Mac or sent there. Its
/// sandbox target set again, its next turn runs in its sandbox: no machine
/// was ever pinned to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_sandbox_turn_whose_target_is_cleared_before_it_is_sent_never_runs_on_a_machine() {
    let mut m = setup_many_with("sandbox-target-clear-race", &[("Mock Cloud", CLOUD)], |config| {
        config.sandbox_wake_ms = 6_000;
        config.no_node_ms = 1_000;
    })
    .await;
    // Its sandbox takes a while to make: the target is cleared meanwhile.
    std::fs::write(m.provs[0].here.join("create-wait"), "1.5").unwrap();
    let provider = m.provs[0].provider.id.clone();
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;

    let vault = m.member.created("compartment.create", json!({ "name": "Client A", "sealed": true }));
    let project = m.member.created("project.create", json!({ "name": "Client A work" }));
    m.member.done("project.set_compartment", json!({ "project": project, "compartment": vault }));
    let thread = m.member.created("thread.create", json!({ "title": "Sealed work", "harness": "a-harness", "project": project }));
    let thread_id = ThreadId::parse(&thread).unwrap();
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{provider}") }));

    // Let in to run in its sandbox, at no place; then its target cleared.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let row = |hub: &Hub| {
        let (records, id) = (hub.record.clone(), thread_id.clone());
        async move { records.read(move |s| s.find::<pill_proto::Thread>(id.as_str())).await.unwrap().expect("the thread") }
    };
    let until = tokio::time::Instant::now() + WITHIN;
    loop {
        let now = row(&m.hub).await;
        if now.state == pill_proto::ThreadState::Running {
            assert_eq!((now.place.clone(), now.node.clone()), (None, None), "the premise: let in at no place, on no node");
            break;
        }
        assert!(tokio::time::Instant::now() < until, "the turn was never let in: {now:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    m.member.done("thread.set_target", json!({ "thread": thread, "target": null }));
    assert_eq!(row(&m.hub).await.state, pill_proto::ThreadState::Running, "the premise: still running once its target is cleared");

    // Until its turn ends, the Mac is never sent the thread or its turn.
    let until = tokio::time::Instant::now() + WITHIN;
    while row(&m.hub).await.state == pill_proto::ThreadState::Running {
        assert!(tokio::time::Instant::now() < until, "the turn was left running");
        match node.next(Duration::from_millis(100)).await {
            Ok(frame) => assert!(!places_it(&frame, &thread_id), "a sealed turn at no place was sent to a machine of the workspace: {frame:?}"),
            Err(why) if why.starts_with("no frame") => {}
            Err(why) => panic!("the Mac's line broke: {why}"),
        }
    }
    let view = m.hub.transcripts.view(&thread_id).unwrap_or_default();
    assert_eq!(view.node, None, "never placed on a machine: {view:?}");
    let error = view.error.clone().unwrap_or_default();
    assert!(error.contains(pill_record::NO_PLACE_SEALED), "it failed saying why: {error:?}");
    let ended = row(&m.hub).await;
    assert_eq!(ended.node, None, "the record never names a node for it");
    assert!(ended.queued.iter().any(|q| q.text == "Go"), "its message is still queued: {:?}", ended.queued);

    // The refused message let go, its sandbox target set again and a word
    // more: the turn runs in its sandbox, and the Mac still hears nothing
    // of it.
    let go = ended.queued.iter().find(|q| q.text == "Go").map(|q| q.id.clone()).unwrap();
    m.member.done("thread.queued_cancel", json!({ "thread": thread, "message": go }));
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{provider}") }));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread_id, "Ran in its sandbox.").await;
    m.member.at_rest(&thread, last - 1, WITHIN);
    let view = m.hub.transcripts.view(&thread_id).unwrap_or_default();
    assert_eq!(view.node, None, "no machine was pinned to it: {view:?}");
    assert!(view.link.is_some(), "it ran over its sandbox's link: {view:?}");
    assert_eq!(m.hub.sandbox_links.binding(&thread_id).unwrap().provider, provider);
    while let Ok(frame) = node.next(Duration::from_millis(300)).await {
        assert!(!places_it(&frame, &thread_id), "the Mac was sent the thread after all: {frame:?}");
    }
    assert_eq!(row(&m.hub).await.node, None, "the record never names a node for it");
}

/// itm_01M9XBNJKDJERC7D0XDQNBXXND (seen live on
/// `thr_01M9WV9A6HK1QTXSX8YVKJYJKE`): a thread whose transcript says it
/// lives on the Mac, with no target of its own, inherits a cloud sandbox
/// it cannot run in ("it stays there"). Its turn fails at once, never
/// holding its room for `no_node_ms` as if the Mac were only away. A
/// change of what it runs on (a model added or changed, the workspace's
/// default model, the routing) or another machine coming online is no
/// reason to try it again: it stays refused, never woken to fail over and
/// over. Its own target set to the Mac lets go of it at once: the message
/// it was refused runs there.
///
/// Its premise is the live incident's: the record names no machine for it
/// while its transcript names the Mac. Once `itm_01MABF6TE3SQZPWHXZFTTJ5833`
/// reads both alike, an inherited "it stays there" is reachable only by a
/// contact's pin: re-base this on one then (Review 1 M5). A refusal for a
/// revoked machine it lives on, or a target removed or out of reach, never
/// reaches the runner: the record holds the first in its queue and moves
/// the rest on (a `ThreadTargetSet`, which lets it go).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lasting_placement_refusal_fails_at_once_ignores_unrelated_changes_and_wakes_on_its_own_target() {
    let mut m = setup_many_with("placement-refusal", &[("Mock Cloud", CLOUD)], |config| {
        // Far longer than this test waits: a refusal that holds its room
        // as for a node away never fails in time.
        config.no_node_ms = 120_000;
    })
    .await;
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    // A second machine, paired and online before anything is refused.
    let other: NodeId = IdGen::new().id(2);
    let other_key = "the-key-the-laptop-was-given";
    m.member.done("node.pair", json!({ "id": other, "name": "Second Laptop", "public_key": pill_hub::keys::digest(other_key) }));
    let (laptop, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), other.as_str(), other_key).await;
    m.member.done("workspace.set_target", json!({ "target": "sandbox:auto" }));
    let thread = m.member.created("thread.create", json!({ "title": "Stranded", "harness": "a-harness", "folder": MAC_REPO }));
    let thread_id = ThreadId::parse(&thread).unwrap();
    // The record names no machine for it, while what the hub keeps of its
    // conversation says the Mac: what it inherits, a sandbox, can never
    // take it while it stays there.
    m.hub.transcripts.set(&thread_id, Meta::Node(mac.clone()));
    let row = |hub: &Hub| {
        let (records, id) = (hub.record.clone(), thread_id.clone());
        async move { records.read(move |s| s.find::<pill_proto::Thread>(id.as_str())).await.unwrap().expect("the thread") }
    };
    assert_eq!(row(&m.hub).await.node, None, "the premise: the record names no machine for it");

    m.member.done("thread.send", json!({ "thread": thread, "text": "Hello" }));
    let until = tokio::time::Instant::now() + WITHIN;
    let failed = loop {
        let now = row(&m.hub).await;
        if let Some(last) = now.last_turn.clone().filter(|_| now.state != pill_proto::ThreadState::Running) {
            break last;
        }
        assert!(tokio::time::Instant::now() < until, "a lasting refusal held its room as for a node away: {now:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(failed.how, pill_proto::HowEnded::Failed, "{failed:?}");
    assert!(failed.reason.as_deref().unwrap_or_default().contains("stays there"), "it says why: {failed:?}");
    let refused = row(&m.hub).await;
    let hello = refused.queued.iter().find(|q| q.text == "Hello").map(|q| q.id.clone()).expect("its message is still queued");

    // What it runs on changes, never where: no turn again, nothing sent.
    m.member.done("model.add", json!({ "name": "a-model", "names": { "harnesses": [{ "harness": "a-harness", "name": "a-model" }] } }));
    m.member.done("model.update", json!({ "model": "a-model", "accounts": [] }));
    m.member.done("workspace.set_default_model", json!({ "model": "a-model", "harness": "a-harness" }));
    let routing = m.member.cmd("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    assert!(routing.is_ok(), "the routing set: {routing:?}");
    // Another machine coming back online lets go of what waits for a
    // machine, never of this (Review 1 P2-3).
    drop(laptop);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (mut laptop, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), other.as_str(), other_key).await;
    let quiet = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < quiet {
        let now = row(&m.hub).await;
        assert_ne!(now.state, pill_proto::ThreadState::Running, "an unrelated change tried a lasting refusal again: {now:?}");
        assert_eq!(now.last_turn.as_ref().map(|t| t.turn.clone()), Some(failed.turn.clone()), "no turn again: {now:?}");
        match node.next(Duration::from_millis(100)).await {
            Ok(frame) => assert!(!places_it(&frame, &thread_id), "the Mac was sent it: {frame:?}"),
            Err(why) if why.starts_with("no frame") => {}
            Err(why) => panic!("the Mac's line broke: {why}"),
        }
        if let Ok(frame) = laptop.next(Duration::from_millis(20)).await {
            assert!(!places_it(&frame, &thread_id), "the laptop was sent it: {frame:?}");
        }
    }

    // Its own target set to the Mac: the refused message runs there now.
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{mac}") }));
    let turn = tokio::time::timeout(
        WITHIN,
        node.until("the refused message's turn", |f| match f {
            HubFrame::StartTurn(t) if t.thread == thread_id => Some(t.clone()),
            _ => None,
        }),
    )
    .await
    .expect("its own target set woke the refused message");
    assert!(turn.message.id == hello || turn.message.text == "Hello", "the refused message is the one sent: {:?}", turn.message.text);
    node.applied(&turn.id).await;
}

/// Whether `thread`'s turn is let in (running, or waiting for somewhere to
/// run).
async fn is_running(hub: &Hub, thread: &ThreadId) -> bool {
    let id = thread.clone();
    hub.record.read(move |s| s.find::<pill_proto::Thread>(id.as_str())).await.unwrap().expect("the thread").state == pill_proto::ThreadState::Running
}

/// `thread`'s turn let in and waiting for an away machine: `node` (another
/// machine, connected) hears nothing of it meanwhile.
async fn waits_for_away(hub: &Hub, node: &mut common::StandIn, thread: &ThreadId) {
    let until = tokio::time::Instant::now() + WITHIN;
    while !is_running(hub, thread).await {
        assert!(tokio::time::Instant::now() < until, "its turn was never let in");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    while let Ok(frame) = node.next(Duration::from_millis(500)).await {
        assert!(!places_it(&frame, thread), "sent where its target never named: {frame:?}");
    }
    assert!(is_running(hub, thread).await, "still waiting for the away machine");
}

/// Review 1 P2-2 / P2-3 (itm_01M9XBNJKDJERC7D0XDQNBXXND): a turn waiting
/// for the machine its target names, away, is placed again at once when
/// where it may run changes, never left to wait out `no_node_ms` and fail
/// with the old reason: its own target set to a machine that is there, or
/// its role's target moved there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_an_away_machine_is_placed_again_at_once_when_its_target_or_its_roles_moves() {
    let mut m = setup_many_with("placement-wait-moves", &[("Mock Cloud", CLOUD)], |config| {
        config.no_node_ms = 120_000;
    })
    .await;
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    let away: NodeId = IdGen::new().id(2);
    m.member.done("node.pair", json!({ "id": away, "name": "Second Laptop", "public_key": pill_hub::keys::digest("never-connected") }));
    // Its own target.
    let own = m.member.created("thread.create", json!({ "title": "Own target", "harness": "a-harness", "folder": MAC_REPO, "target": format!("node:{away}") }));
    let own_id = ThreadId::parse(&own).unwrap();
    m.member.done("thread.send", json!({ "thread": own, "text": "First" }));
    waits_for_away(&m.hub, &mut node, &own_id).await;
    m.member.done("thread.set_target", json!({ "thread": own, "target": format!("node:{mac}") }));
    turn_on_node(&mut node, &mut m.member, &own_id, 1).await;

    // Its role's target.
    let project = m.member.created("project.create", json!({ "name": "Launch" }));
    let talk = m.member.created("thread.create", json!({ "title": "Role target", "harness": "a-harness", "project": project, "folder": MAC_REPO }));
    let talk_id = ThreadId::parse(&talk).unwrap();
    let role = m.member.thread(&talk).0["role"].as_str().expect("the discussion's Hive role").to_owned();
    m.member.done("role.update", json!({ "role": role, "target": format!("node:{away}") }));
    m.member.done("thread.send", json!({ "thread": talk, "text": "Second" }));
    waits_for_away(&m.hub, &mut node, &talk_id).await;
    m.member.done("role.update", json!({ "role": role, "target": format!("node:{mac}") }));
    tokio::time::timeout(WITHIN, turn_on_node(&mut node, &mut m.member, &talk_id, 1)).await.expect("its role's target moved: placed again at once");
}

// ------------------------------------------------ integrations from a sandbox

/// The record's row of `thread`, once the hub has said where its running
/// turn is placed: its provider, kept for the turn.
async fn turn_placed(hub: &Hub, thread: &ThreadId) -> pill_proto::Thread {
    let until = tokio::time::Instant::now() + WITHIN;
    loop {
        let t = thread.clone();
        let row = hub.record.read(move |s| s.find::<pill_proto::Thread>(t.as_str())).await.unwrap().unwrap();
        if row.turn_in_sandbox && row.turn_sandbox_provider.is_some() {
            return row;
        }
        assert!(tokio::time::Instant::now() < until, "waited for {thread}'s turn to be placed: {row:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A tool call sent over `conn` for `thread`, and its result.
async fn tool_call(conn: &mut Conn, thread: &ThreadId, call: &str, name: &str, arguments: serde_json::Value) -> pill_proto::wire::ToolResult {
    conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.into(), thread: thread.clone(), tool: name.into(), arguments, at: now_ms() })).await;
    let call = call.to_owned();
    conn.until("the call's result", move |f| match f {
        HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
        _ => None,
    })
    .await
}

/// `itm_01M9ZV1EBDWD7MAG3KZ6GH5F7A`: a thread in a cloud sandbox chosen by
/// `sandbox:auto`, by a chain, or by a `sandbox:auto` target it inherits
/// from its project names no one provider, yet runs where the hub placed
/// its turn: the record keeps that provider for the turn, so the thread's
/// integrations are listed, run on the machine that keeps them (held there
/// as a call from elsewhere, confined to the manifest's hosts), and a
/// machine's own tool is still never reached. Once the turn ends, where it
/// runs is not known again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_auto_chained_or_inherited_thread_uses_integrations_from_its_sandbox() {
    use pill_proto::integrations_exec::{
        IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunOutput, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE,
    };
    let mut m = setup_many("sandbox-integrations", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let (lab, cloud) = (m.provs[0].provider.id.clone(), m.provs[1].provider.id.clone());
    // The studio keeps GitHub (on for other machines and sandboxes) and
    // Docker (its own, which its owner turned off for them: `#26009`).
    let studio_id = NodeId::parse("nod_01JD0000000000000000000071").unwrap();
    let key = "the-key-of-the-studio";
    m.member.done("node.pair", json!({ "id": studio_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut studio = match common::StandIn::hello_full(&format!("ws://{}", m.hub.node_address()), studio_id.as_str(), key, None, false, &features).await {
        common::Greeted::Welcomed(stand, _) => stand,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let github = m.member.created("integration.connect", json!({ "integration_id": "github", "default_node": studio_id }));
    let signed = m.member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    common::signed_in(&m.hub, &signed).await;
    m.member.done("integration.update", json!({ "connection": github, "proxy_allowed": true }));
    let docker = m.member.created("integration.connect", json!({ "integration_id": "docker", "default_node": studio_id }));
    m.member.done("integration.update", json!({ "connection": docker, "proxy_allowed": false }));
    let (atlas, _) = m.member.project_with("Atlas", json!({ "harness": "a-harness" }));
    m.member.done("project.set_target", json!({ "project": atlas, "target": "sandbox:auto" }));
    for place in [json!({ "kind": "home" }), json!({ "kind": "project", "project": atlas })] {
        for integration in ["github", "docker"] {
            m.member.done("integration.set_access", json!({ "place": place, "integration_id": integration, "all_profiles": true, "max_capability_tier": "standard" }));
        }
    }

    let auto = thread_at(&mut m, "Auto", "sandbox:auto");
    let chained = thread_at(&mut m, "Chained", &format!("sandbox:{cloud},{lab}"));
    let inherited = ThreadId::parse(&m.member.created("thread.create", json!({ "title": "Inherited", "harness": "a-harness", "project": atlas }))).unwrap();
    for (n, (thread, at, provider)) in [(&auto, 0, &lab), (&chained, 1, &cloud), (&inherited, 0, &lab)].into_iter().enumerate() {
        let what = ["sandbox:auto", "a chain", "an inherited sandbox:auto"][n];
        m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
        let mut conn = m.provs[at].sandboxd.next().await;
        let seq = start_turn(&mut conn, thread).await;
        let row = turn_placed(&m.hub, thread).await;
        assert_eq!((row.node.clone(), row.turn_sandbox_provider.clone()), (None, Some(provider.clone())), "{what}: placed at its provider, no node");
        let runtime = m.hub.record.read({
            let row = row.clone();
            move |s| pill_record::runtime_of(s, &row)
        });
        assert_eq!(runtime.await.unwrap(), Some(pill_proto::EffectiveRuntime::Sandbox { provider: provider.clone() }), "{what}");

        // Listed: GitHub usable as its profile; Docker, the studio's own and turned off for others, never offered here.
        // Query each by id so the test does not depend on alphabetical index < CATALOG_MOST.
        for (id, want) in [("github", Some("work")), ("docker", None)] {
            let listed = tool_call(&mut conn, thread, &format!("catalog-{n}-{id}"), "integration_catalog", json!({ "query": id })).await;
            assert_eq!(listed.error, None, "{what}/{id}: {listed:?}");
            let listed: serde_json::Value = serde_json::from_str(&listed.content).unwrap();
            let entry = listed["integrations"].as_array().unwrap().iter().find(|i| i["id"] == id).cloned().unwrap();
            match want {
                Some(profile) => assert_eq!(entry["usable"][0]["profile"], json!(profile), "{what}: {listed}"),
                None => assert_eq!(entry["usable"], json!([]), "{what}: {listed}"),
            }
        }

        // Run on the studio, held there as a call from elsewhere, confined.
        let call = format!("exec-{n}");
        conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: "integration_exec".into(), arguments: json!({ "integration": "github", "args": ["pr", "list"] }), at: now_ms() })).await;
        let order = studio.until("the studio's order", |f| if let HubFrame::Integration(order) = f { Some(order.clone()) } else { None }).await;
        let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{what}: {:?}", order.op) };
        assert!(run.proxied, "{what}: a sandbox is never the studio");
        assert!(!run.allowed_hosts.is_empty() && run.allowed_hosts.iter().all(|h| h.contains("github") || h == "*.blob.core.windows.net"), "{what}: the manifest's hosts alone: {:?}", run.allowed_hosts);
        let ran = IntegrationRunOutput { exit_code: Some(0), stdout: "#7 Add the proxy\n".into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 12, live_view_url: None };
        studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
        let result = conn.until("the run's result", |f| match f {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        });
        let result = result.await;
        assert_eq!(result.error, None, "{what}: {result:?}");
        assert!(result.content.contains("#7 Add the proxy"), "{what}: {}", result.content);

        // A machine's own tool its owner turned off is never run from a sandbox: the owner is asked (`#26009`).
        let asked = tool_call(&mut conn, thread, &format!("docker-{n}"), "integration_exec", json!({ "integration": "docker", "args": ["ps"] })).await;
        assert_eq!(asked.error, None, "{what}: {asked:?}");
        let asked: serde_json::Value = serde_json::from_str(&asked.content).unwrap();
        assert_eq!((asked["asked"].as_bool(), asked["proxy_allowed"].as_bool()), (Some(true), Some(false)), "{what}: {asked}");

        // The turn ends: where it runs is not known again.
        let last = end_turn(&mut conn, thread, seq).await;
        m.member.at_rest(thread.as_str(), last - 1, WITHIN);
        let t = thread.clone();
        let row = m.hub.record.read(move |s| s.find::<pill_proto::Thread>(t.as_str())).await.unwrap().unwrap();
        assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.clone()), (false, None), "{what}: gone with the turn");
        assert_eq!(m.hub.record.read(move |s| pill_record::runtime_of(s, &row)).await.unwrap(), None, "{what}");
    }
}

/// `itm_01MASXFBS1JGNK8KA2775M10T2`: a thread in a cloud sandbox subscribes in
/// a turn, which then ends: it waits between turns, when the record knows no
/// sandbox of it, and an event still wakes it there. So for `sandbox:auto`, a
/// chain, and a target inherited from its project.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_wakes_an_idle_sandbox_thread_that_subscribed_to_it() {
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_SANDBOX_FEATURE};
    use pill_proto::wire::{RoutineWatchEventFrame, CAP_ROUTINE_SCRIPTS, WIRE_FEATURES};
    let mut m = setup_many_with("sandbox-subscriptions", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)], |config| config.features_override = Some("integration_subscriptions".into())).await;
    let (lab, cloud) = (m.provs[0].provider.id.clone(), m.provs[1].provider.id.clone());
    let studio_id = NodeId::parse("nod_01JD0000000000000000000073").unwrap();
    let key = "the-key-of-the-listening-studio";
    m.member.done("node.pair", json!({ "id": studio_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let features: Vec<&str> = WIRE_FEATURES.iter().copied().chain([CAP_ROUTINE_SCRIPTS, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE]).collect();
    let mut studio = match common::StandIn::hello_full(&format!("ws://{}", m.hub.node_address()), studio_id.as_str(), key, None, false, &features).await {
        common::Greeted::Welcomed(stand, _) => stand,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let github = m.member.created("integration.connect", json!({ "integration_id": "github", "default_node": studio_id }));
    let signed = m.member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "standard" }));
    common::signed_in(&m.hub, &signed).await;
    m.member.done("integration.update", json!({ "connection": github, "proxy_allowed": true }));
    let (atlas, _) = m.member.project_with("Atlas", json!({ "harness": "a-harness" }));
    m.member.done("project.set_target", json!({ "project": atlas, "target": "sandbox:auto" }));
    for place in [json!({ "kind": "home" }), json!({ "kind": "project", "project": atlas })] {
        m.member.done("integration.set_access", json!({ "place": place, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    }

    let auto = thread_at(&mut m, "Auto", "sandbox:auto");
    let chained = thread_at(&mut m, "Chained", &format!("sandbox:{cloud},{lab}"));
    let inherited = ThreadId::parse(&m.member.created("thread.create", json!({ "title": "Inherited", "harness": "a-harness", "project": atlas }))).unwrap();
    for (n, (thread, at)) in [(&auto, 0), (&chained, 1), (&inherited, 0)].into_iter().enumerate() {
        let what = ["sandbox:auto", "a chain", "an inherited sandbox:auto"][n];
        m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
        let mut conn = m.provs[at].sandboxd.next().await;
        let seq = start_turn(&mut conn, thread).await;
        turn_placed(&m.hub, thread).await;
        let author = format!("author-{n}");
        let ask = json!({ "integration": "github", "trigger": "prs.opened", "filter": { "clauses": [{ "field": "author.login", "op": "eq", "value": author }] }, "debounce_ms": 0, "max_events": 1 });
        let made = tool_call(&mut conn, thread, &format!("subscribe-{n}"), "integration_subscribe", ask).await;
        assert_eq!(made.error, None, "{what}: {made:?}");
        let spec = studio.until("its trigger", |f| if let HubFrame::RoutineWatchSync(sync) = f { sync.watches.first().cloned() } else { None }).await;

        // Its turn ends: it runs nowhere the record knows, and still listens.
        let last = end_turn(&mut conn, thread, seq).await;
        m.member.at_rest(thread.as_str(), last - 1, WITHIN);
        let t = thread.clone();
        let runtime = m.hub.record.read(move |s| pill_record::runtime_of(s, &s.find::<pill_proto::Thread>(t.as_str())?.unwrap())).await.unwrap();
        assert_eq!(runtime, None, "{what}: the premise, no sandbox between turns");

        let run = spec.integration.as_ref().expect("an integration's trigger");
        let event = json!({ "id": format!("pr-{n}"), "author": { "login": author }, "title": "A change", "state": "open" });
        let line = pill_proto::normalize_trigger_event(&run.integration_id, &run.profile_id, &run.trigger_id, None, Some("id"), event, now_ms()).line_keeping(&run.keep_fields);
        studio.send(&NodeFrame::RoutineWatchEvent(RoutineWatchEventFrame { routine: spec.routine.clone(), fingerprint: spec.fingerprint.clone(), instance: 1, seq: 1, at: now_ms(), payloads: vec![line], dropped: 0 })).await;

        // Woken in its sandbox by the event, and the subscription is over.
        let turn = tokio::time::timeout(WITHIN, conn.until("the turn the event wakes", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None })).await.unwrap_or_else(|_| panic!("{what}: never woken"));
        assert_eq!(&turn.thread, thread, "{what}");
        assert!(turn.message.text.contains("[Integration ") && turn.message.text.contains(&format!("pr-{n}")), "{what}: {}", turn.message.text);
        conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
        studio.until("its trigger let go", |f| matches!(f, HubFrame::RoutineWatchSync(sync) if sync.watches.is_empty()).then_some(())).await;
        // Ended, so its dropped link is not dialled again: the next thread's
        // is the next one its provider's server takes.
        conn.send(&NodeFrame::Entry(mark_piece(thread, last + 1, started()))).await;
        let last = end_turn(&mut conn, thread, last + 1).await;
        m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    }
}

/// `itm_01MA53FY56QECJ2N21F0CFV210`: a thread at no folder in a cloud
/// sandbox of its own is told, as its turn starts, where it works there:
/// the workspace the hub recorded for that sandbox, whatever its provider
/// made it at (never a folder the hub assumes), so a job may bring files
/// back into it unasked. Gone once the turn ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_threads_turn_is_told_the_workspace_recorded_for_its_sandbox() {
    let mut m = setup_many("sandbox-turn-workspace", &[("Mock Cloud", CLOUD)]).await;
    // A provider of its own kind: its workspace is neither `/workspace`
    // nor `$HOME/workspace`.
    std::fs::write(m.provs[0].here.join("workspace-at"), "/srv/custom-sbx/workspace\n").unwrap();
    let provider = m.provs[0].provider.id.clone();
    let thread = thread_at(&mut m, "Builds", &format!("sandbox:{provider}"));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    let row = turn_placed(&m.hub, &thread).await;
    assert_eq!(m.hub.sandbox_links.workspace_of(&thread).as_deref(), Some("/srv/custom-sbx/workspace"), "recorded as its provider made it");
    assert_eq!((row.folder.clone(), row.turn_sandbox_workspace.clone()), (None, Some("/srv/custom-sbx/workspace".to_owned())), "{row:?}");

    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let t = thread.clone();
    let row = m.hub.record.read(move |s| s.find::<pill_proto::Thread>(t.as_str())).await.unwrap().unwrap();
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_workspace.clone()), (false, None), "gone with the turn: {row:?}");
    // Still recorded for the sandbox: a pull delivered after the turn lands there.
    assert_eq!(m.hub.sandbox_links.workspace_at(&thread, &row_link(&m.hub, &thread)).as_deref(), Some("/srv/custom-sbx/workspace"));
    // Never for a node that is not that sandbox's link.
    let elsewhere = NodeId::parse("nod_01JD0000000000000000000099").unwrap();
    assert_eq!(m.hub.sandbox_links.workspace_at(&thread, &elsewhere), None);
}

/// `#57852` Minor 3 and 4: a built-in held back since it was connected
/// still runs, so `integration_catalog` lists it while its connection is
/// on, with the profiles the thread may name, `usable_only` or not
/// (`#60819`); never where a new connection is offered. One held back and not connected is said to
/// be off for now: never sent to `integration_suggest`, which offers none
/// of them, nor asked of the owner, who could not connect it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_built_in_held_back_is_listed_where_it_is_used_and_never_suggested_where_it_is_not_connected() {
    use pill_hub::integrations::{is_withheld_built_in, Catalog, HIDDEN_BUILT_IN_INTEGRATIONS, STAGED_BUILT_IN_INTEGRATIONS};
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE};
    let shipped = Catalog::load_embedded();
    // The hidden ones, then those staged: a stable hub told to leave the
    // hosting CLIs and Calendar & Contacts out says none of their features,
    // so it holds them back alike.
    let held = HIDDEN_BUILT_IN_INTEGRATIONS.iter().copied().chain(STAGED_BUILT_IN_INTEGRATIONS.iter().map(|(id, _)| *id));
    let programs: Vec<&str> = held.filter(|id| shipped.get(id).is_some_and(|e| e.manifest.runtime.mode == pill_plugin::integration::RuntimeMode::Cli)).collect();
    let [kept, .., unconnected] = programs[..] else { panic!("two held back that are programs: {programs:?}") };

    let mut m = setup_many_with("sandbox-held-back", &[("Mock Cloud", CLOUD)], |config| config.features_override = Some("-integration_dev_clis_native_login,-integration_vdirsyncer".into())).await;
    let studio_id = NodeId::parse("nod_01JD0000000000000000000073").unwrap();
    let key = "the-key-of-the-held-back-studio";
    m.member.done("node.pair", json!({ "id": studio_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let _studio = match common::StandIn::hello_full(&format!("ws://{}", m.hub.node_address()), studio_id.as_str(), key, None, false, &features).await {
        common::Greeted::Welcomed(stand, _) => stand,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    common::connected_before(&m.hub, kept, studio_id.as_str()).await;
    let signed = m.member.created("integration.profile_add", json!({ "integration_id": kept, "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    common::signed_in(&m.hub, &signed).await;
    m.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": kept, "all_profiles": true, "max_capability_tier": "standard" }));

    let thread = thread_at(&mut m, "Held back", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let _ = start_turn(&mut conn, &thread).await;
    turn_placed(&m.hub, &thread).await;

    // Those held back in a listing, each with the profiles it may use.
    async fn held_back(conn: &mut Conn, thread: &ThreadId, call: &str, args: serde_json::Value) -> Vec<(String, Vec<String>)> {
        let answer = tool_call(conn, thread, call, "integration_catalog", args).await;
        assert_eq!(answer.error, None, "{answer:?}");
        let answer: serde_json::Value = serde_json::from_str(&answer.content).unwrap();
        let listed = answer["integrations"].as_array().or_else(|| answer["entries"].as_array()).unwrap_or_else(|| panic!("{answer}"));
        let profiles = |i: &serde_json::Value| i["usable"].as_array().map(|u| u.iter().map(|p| p["profile"].as_str().unwrap().to_owned()).collect()).unwrap_or_default();
        listed.iter().filter(|i| is_withheld_built_in(i["id"].as_str().unwrap(), |_| false)).map(|i| (i["id"].as_str().unwrap().to_owned(), profiles(i))).collect()
    }
    let words = kept.replace('-', " ");
    let default = [json!({ "query": words }), json!({ "query": words, "usable_only": false }), json!({}), json!({ "usable_only": false })];
    let usable = [json!({ "query": words, "usable_only": true }), json!({ "usable_only": true })];

    // Used here: in every listing, and no other held back in any.
    let used = vec![(kept.to_owned(), vec!["work".to_owned()])];
    for (n, args) in default.iter().chain(&usable).enumerate() {
        assert_eq!(held_back(&mut conn, &thread, &format!("used-{n}"), args.clone()).await, used, "{args}");
    }
    let query = json!({ "query": unconnected.replace('-', " ") });
    assert!(!held_back(&mut conn, &thread, "unconnected", query).await.iter().any(|(id, _)| id == unconnected), "one not connected is not listed");
    // Never where a new connection is offered.
    assert_eq!(held_back(&mut conn, &thread, "setup", json!({ "setup": true })).await, vec![]);
    let suggested = tool_call(&mut conn, &thread, "suggest", "integration_suggest", json!({ "task": format!("use {words}") })).await;
    assert_eq!(suggested.error, None, "{suggested:?}");
    let suggested: serde_json::Value = serde_json::from_str(&suggested.content).unwrap();
    assert!(!suggested["suggestions"].as_array().unwrap().iter().any(|i| is_withheld_built_in(i["id"].as_str().unwrap(), |_| false)), "{suggested}");

    let wrong = tool_call(&mut conn, &thread, "wrong-profile", "integration_exec", json!({ "integration": kept, "profile": "nope", "args": ["--version"] })).await;
    let wrong = wrong.error.expect("no such profile");
    assert!(wrong.contains("`integration_catalog` lists those it may"), "{wrong}");

    for (tool, args) in [("integration_exec", json!({ "integration": unconnected, "args": ["--version"] })), ("integration_request_access", json!({ "integration": unconnected, "reason": "Read the open issues" }))] {
        let why = tool_call(&mut conn, &thread, tool, tool, args).await.error.unwrap_or_else(|| panic!("{tool} is refused"));
        assert!(why.contains(&format!("{unconnected} is not connected, and cannot be now")) && !why.contains("suggest"), "{tool}: {why}");
    }
    // Any other not connected is still one to suggest.
    let github = tool_call(&mut conn, &thread, "github", "integration_exec", json!({ "integration": "github", "args": ["pr", "list"] })).await.error.expect("GitHub is not connected");
    assert!(github.contains("`integration_suggest`"), "{github}");

    // Signed out, it is still said (it waits for its owner), but is none it
    // may use now; turned off, it is as one not connected.
    let checked = |state| pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(signed.parse().unwrap(), state, None));
    m.hub.record.hub("held-back-signed-out", checked(pill_proto::ProfileAuthState::Expired)).await.expect("signed out");
    for (n, args) in default.iter().enumerate() {
        assert_eq!(held_back(&mut conn, &thread, &format!("signed-out-{n}"), args.clone()).await, vec![(kept.to_owned(), vec![])], "{args}");
    }
    for (n, args) in usable.iter().enumerate() {
        assert_eq!(held_back(&mut conn, &thread, &format!("signed-out-usable-{n}"), args.clone()).await, vec![], "{args}");
    }
    m.hub.record.hub("held-back-signed-in", checked(pill_proto::ProfileAuthState::Ok)).await.expect("signed in");
    assert_eq!(held_back(&mut conn, &thread, "used-again", json!({})).await, used, "usable again, so only its switch leaves it out below");
    let connection = m.hub.record.read(|s| Ok(s.all::<pill_proto::IntegrationConnectionRow>()?.into_iter().map(|c| c.id).next())).await.unwrap().expect("its connection");
    m.member.done("integration.update", json!({ "connection": connection, "enabled": false }));
    for (n, args) in default.iter().chain(&usable).enumerate() {
        assert_eq!(held_back(&mut conn, &thread, &format!("off-{n}"), args.clone()).await, vec![], "{args}");
    }
}

/// The link of the sandbox `thread` runs in.
fn row_link(hub: &Hub, thread: &ThreadId) -> NodeId {
    hub.sandbox_links.binding(thread).expect("its sandbox's binding").link
}

/// `#19755` P2-1: a turn its node begins by itself on a `sandbox:auto`
/// thread's link (a helper's first run, begun by its parent's agent, and a
/// harness waking itself once its turn is over) never went through the
/// hub's dispatch, so the record never heard where it ran: no provider, no
/// integrations. The hub tells the record as it lets each in, so each is
/// placed at the link's provider, its runtime is that sandbox, and its
/// integrations are listed as for a turn the hub sends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turns_a_sandbox_link_begins_itself_are_placed_at_its_provider_and_reach_integrations() {
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE};
    let mut m = setup_many("sandbox-begun-integrations", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    let lab = m.provs[0].provider.id.clone();
    let studio_id = NodeId::parse("nod_01JD0000000000000000000072").unwrap();
    let key = "the-key-of-the-begun-studio";
    m.member.done("node.pair", json!({ "id": studio_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let _studio = match common::StandIn::hello_full(&format!("ws://{}", m.hub.node_address()), studio_id.as_str(), key, None, false, &features).await {
        common::Greeted::Welcomed(stand, _) => stand,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let github = m.member.created("integration.connect", json!({ "integration_id": "github", "default_node": studio_id }));
    let signed = m.member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    common::signed_in(&m.hub, &signed).await;
    m.member.done("integration.update", json!({ "connection": github, "proxy_allowed": true }));
    m.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));

    let parent = thread_at(&mut m, "Auto with a helper", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": parent, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &parent).await;
    turn_placed(&m.hub, &parent).await;

    // Where it runs, and what it reaches from there.
    async fn reaches_github(m: &Many, conn: &mut Conn, thread: &ThreadId, provider: &pill_proto::SandboxProviderId, what: &str) {
        let row = turn_placed(&m.hub, thread).await;
        assert_eq!((row.node.clone(), row.turn_sandbox_provider.clone()), (None, Some(provider.clone())), "{what}: placed at its link's provider, no node");
        let runtime = m.hub.record.read(move |s| pill_record::runtime_of(s, &row)).await.unwrap();
        assert_eq!(runtime, Some(pill_proto::EffectiveRuntime::Sandbox { provider: provider.clone() }), "{what}");
        // Asked over the link with no `StartTurn` of the hub's before its
        // answer: the turn is the link's own, never one the hub sent.
        let call = format!("catalog-{what}");
        conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: "integration_catalog".into(), arguments: json!({ "query": "github" }), at: now_ms() })).await;
        let listed = conn
            .until("the catalog", |f| match f {
                HubFrame::StartTurn(t) if &t.thread == thread => Some(Err(t.id.clone())),
                HubFrame::ToolResult(r) if r.call == call => Some(Ok(r.clone())),
                _ => None,
            })
            .await
            .unwrap_or_else(|turn| panic!("{what}: the hub sent a turn ({turn}) for what the link began itself"));
        assert_eq!(listed.error, None, "{what}: {listed:?}");
        let listed: serde_json::Value = serde_json::from_str(&listed.content).unwrap();
        let github = listed["integrations"].as_array().unwrap().iter().find(|i| i["id"] == "github").cloned().unwrap();
        assert_eq!(github["usable"][0]["profile"], json!("work"), "{what}: {listed}");
    }

    // (a) A helper the sandbox's agent starts: its first run is begun over
    // the parent's link, never sent by the hub.
    let helper: ThreadId = IdGen::new().id(now_ms());
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(asked)).await;
    let granted = conn
        .until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if g.helper == helper || g.thread == helper => Some(Ok(g.clone())),
            HubFrame::HelperRefused(r) if r.helper == helper => Some(Err(r.reason.clone())),
            _ => None,
        })
        .await;
    assert!(granted.is_ok(), "refused: {granted:?}");
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
    reaches_github(&m, &mut conn, &helper, &lab, "a sandbox:auto parent's helper").await;
    let last = end_turn(&mut conn, &helper, 1).await;
    m.member.at_rest(helper.as_str(), last - 1, WITHIN);

    // The parent's turn ends: where it ran is not known again.
    let last = end_turn(&mut conn, &parent, seq).await;
    m.member.at_rest(parent.as_str(), last - 1, WITHIN);
    let t = parent.clone();
    let row = m.hub.record.read(move |s| s.find::<pill_proto::Thread>(t.as_str())).await.unwrap().unwrap();
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.clone()), (false, None), "gone with the turn");

    // (b) Its harness wakes itself (background work done): a turn the
    // record never started, begun on the link.
    conn.send(&NodeFrame::Entry(mark_piece(&parent, last + 1, started()))).await;
    reaches_github(&m, &mut conn, &parent, &lab, "a self-woken sandbox:auto turn").await;
    let last = end_turn(&mut conn, &parent, last + 1).await;
    m.member.at_rest(parent.as_str(), last - 1, WITHIN);
    assert_eq!(m.hub.nodes.foreign_link_frames(), 0);
}

/// `itm_01MA7THJ7WHEV3QWP0ZVEGP8C1`: a turn a sandbox's link begins itself
/// (a harness waking itself once its turn is over, a helper its parent's
/// agent starts over that link) is told, as a turn the hub sends is, where
/// it works there: the workspace recorded for that sandbox, whatever its
/// provider made it at. So a job of that turn brings files back into it
/// unasked, as one of a turn the hub sent does, and a pull anywhere else is
/// still asked. Gone once the turn ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turns_a_sandbox_link_begins_itself_keep_sandbox_workspace_for_unasked_pull() {
    use std::os::unix::fs::PermissionsExt;
    let mut m = setup_many("sandbox-begun-workspace", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    // A provider of its own kind: its workspace is neither `/workspace`
    // nor `$HOME/workspace`.
    const WS: &str = "/srv/custom-sbx/workspace";
    std::fs::write(m.provs[0].here.join("workspace-at"), format!("{WS}\n")).unwrap();
    let lab = m.provs[0].provider.id.clone();
    // Heavy jobs go to a provider of their own, one that runs nothing: only
    // whether a job is asked is read here.
    let jobs_dir = m.provs[0].here.parent().unwrap().join("jobs-plugin");
    std::fs::create_dir_all(&jobs_dir).unwrap();
    let jobs = jobs_dir.join("pill-sandbox-jobs");
    std::fs::write(&jobs, "#!/bin/sh\ncase \"$1\" in describe) echo '{\"api\":1,\"name\":\"Jobs\",\"fields\":{}}' ;; *) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;; esac\n").unwrap();
    std::fs::set_permissions(&jobs, std::fs::Permissions::from_mode(0o755)).unwrap();
    m.member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": jobs.display().to_string(), "name": "Jobs", "fields": {}, "use_for_heavy_jobs": true }));

    let parent = thread_at(&mut m, "Builds", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": parent, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &parent).await;
    let row = placed_at_provider(&m.hub, &parent, &lab, "the turn the hub sent").await;
    assert_eq!((row.folder.clone(), row.turn_sandbox_workspace.as_deref()), (None, Some(WS)), "the turn the hub sent: {row:?}");
    let last = end_turn(&mut conn, &parent, seq).await;
    m.member.at_rest(parent.as_str(), last - 1, WITHIN);
    let t = parent.clone();
    let row = m.hub.record.read(move |s| s.find::<pill_proto::Thread>(t.as_str())).await.unwrap().unwrap();
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_workspace.clone()), (false, None), "gone with the turn: {row:?}");

    // (a) Its harness wakes itself (background work done): a turn the
    // record never started, begun on the link, told the same workspace.
    conn.send(&NodeFrame::Entry(mark_piece(&parent, last + 1, started()))).await;
    let row = placed_at_provider(&m.hub, &parent, &lab, "a self-woken turn").await;
    assert_eq!(row.turn_sandbox_workspace.as_deref(), Some(WS), "a self-woken turn: {row:?}");

    // A job of that turn brings files back into the workspace unasked; to
    // anywhere else, it is still asked.
    let mut as_parent = connect_thread(&m.hub, &parent, pill_hub::Clock::now(m.clock.as_ref()));
    let ran = as_parent.done("job.start", json!({ "thread": parent, "command": "make out", "sandbox": { "upload": false, "pull": { "paths": ["out"], "to": format!("{WS}/out") } } }));
    assert!(ran["output"]["ask"].is_null(), "a pull into the workspace is asked: {ran}");
    assert!(ran["output"]["row"]["id"].as_str().is_some_and(|id| id.starts_with("job_")), "a pull into the workspace made no job: {ran}");
    let asked = as_parent.done("job.start", json!({ "thread": parent, "command": "make out", "sandbox": { "upload": false, "pull": { "paths": ["out"], "to": "/tmp/out" } } }));
    assert!(asked["output"]["ask"]["id"].as_str().is_some(), "a pull out of the workspace is not asked: {asked}");
    // The live symptom: a folder in
    // the workspace sent up, its files brought back with no `to` (so into
    // that folder, `JobSandbox::pull_to`), runs unasked.
    let ran = as_parent.done("job.start", json!({ "thread": parent, "command": "make out", "sandbox": { "folder": format!("{WS}/pill"), "pull": { "paths": ["out"] } } }));
    assert!(ran["output"]["ask"].is_null(), "a pull back into a folder of the workspace sent up is asked: {ran}");
    assert!(ran["output"]["row"]["id"].as_str().is_some_and(|id| id.starts_with("job_")), "a pull back into a folder of the workspace sent up made no job: {ran}");

    // (b) A helper the sandbox's agent starts: its first run is begun over
    // the parent's link, and works in the parent's sandbox's workspace.
    let helper: ThreadId = IdGen::new().id(now_ms());
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(asked)).await;
    let granted = conn
        .until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if g.helper == helper || g.thread == helper => Some(Ok(g.clone())),
            HubFrame::HelperRefused(r) if r.helper == helper => Some(Err(r.reason.clone())),
            _ => None,
        })
        .await;
    assert!(granted.is_ok(), "refused: {granted:?}");
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
    let row = placed_at_provider(&m.hub, &helper, &lab, "the helper").await;
    assert_eq!((row.folder.clone(), row.turn_sandbox_workspace.as_deref()), (None, Some(WS)), "the helper: {row:?}");
    // And a job of the helper's brings files back into it unasked too.
    let mut as_helper = connect_thread(&m.hub, &helper, pill_hub::Clock::now(m.clock.as_ref()));
    let ran = as_helper.done("job.start", json!({ "thread": helper, "command": "make out", "sandbox": { "upload": false, "pull": { "paths": ["out"], "to": format!("{WS}/out") } } }));
    assert!(ran["output"]["ask"].is_null(), "the helper's pull into the workspace is asked: {ran}");
    assert!(ran["output"]["row"]["id"].as_str().is_some_and(|id| id.starts_with("job_")), "the helper's pull into the workspace made no job: {ran}");
    let helper_last = end_turn(&mut conn, &helper, 1).await;
    m.member.at_rest(helper.as_str(), helper_last - 1, WITHIN);

    // The self-woken turn ends: its workspace is gone with it.
    let last = end_turn(&mut conn, &parent, last + 1).await;
    m.member.at_rest(parent.as_str(), last - 1, WITHIN);
    let t = parent.clone();
    let row = m.hub.record.read(move |s| s.find::<pill_proto::Thread>(t.as_str())).await.unwrap().unwrap();
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_workspace.clone()), (false, None), "gone with the self-woken turn: {row:?}");
    assert_eq!(m.hub.nodes.foreign_link_frames(), 0);
}

/// The record's row of `thread` now.
async fn row_of(hub: &Hub, thread: &ThreadId) -> pill_proto::Thread {
    let t = thread.clone();
    hub.record.read(move |s| s.find::<pill_proto::Thread>(t.as_str())).await.unwrap().unwrap()
}

/// Waits until `thread`'s row is as `wanted`.
async fn row_until(hub: &Hub, thread: &ThreadId, what: &str, wanted: impl Fn(&pill_proto::Thread) -> bool) -> pill_proto::Thread {
    let until = tokio::time::Instant::now() + WITHIN;
    loop {
        let row = row_of(hub, thread).await;
        if wanted(&row) {
            return row;
        }
        assert!(tokio::time::Instant::now() < until, "waited for {what}: {row:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// How many times the hub said where a turn of `thread` runs
/// (`hub.turn_started`).
async fn placings(hub: &Hub, thread: &ThreadId) -> usize {
    use pill_record::RecordStore;
    let row = pill_proto::RowRef::new(pill_proto::RowKind::Thread, thread.to_string());
    hub.record.read(move |s| s.events_of(&row, pill_proto::EventKind::TurnRunning)).await.unwrap().len()
}

/// Changes `thread`'s row under the hub, as a damaged or older record may
/// hold it.
fn change_row(hub: &Hub, thread: &ThreadId, set: &str) {
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(raw.execute(&format!("UPDATE r_thread SET body = {set} WHERE id = ?1"), [thread.as_str()]).unwrap(), 1);
}

/// Its harness holds background work, or none, as its node says it.
fn background_frame(thread: &ThreadId, at: i64, state: pill_proto::wire::LiveState, holds: bool) -> NodeFrame {
    NodeFrame::State(pill_proto::wire::StateFrame { thread: thread.clone(), state, at, last_seq: 0, holds_work: holds, holds_background: holds })
}

/// `itm_01MAMQZYN887PR4Y2JNV4FZ1RP`: a turn the node began on a sandbox's
/// link (a peer's answer starting the next turn) is let in and placed in one
/// write: the record never shows it running nowhere, and is told nothing
/// more. Work it leaves in the sandbox runs there still between turns, so
/// what a subagent calls is known to come from there; the turn that work
/// wakes is placed from its first moment; and with the work over and the
/// turn ended, the thread runs nowhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_a_sandbox_began_and_the_work_it_leaves_there_are_never_nowhere() {
    use pill_proto::wire::LiveState;
    let mut m = setup_many("sandbox-begun-never-nowhere", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    std::fs::write(m.provs[0].here.join("workspace-at"), "/srv/custom-sbx/workspace\n").unwrap();
    let lab = m.provs[0].provider.id.clone();
    let thread = thread_at(&mut m, "Asks a peer", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    let first = turn_placed(&m.hub, &thread).await;
    let mut last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(!row_of(&m.hub, &thread).await.turn_in_sandbox, "the premise: idle, it runs nowhere");
    let told = placings(&m.hub, &thread).await;
    assert_eq!(told, 1, "the premise: the hub's own turn");

    // Begun by its node: the first row that runs is placed.
    conn.send(&NodeFrame::Entry(mark_piece(&thread, last + 1, started()))).await;
    let row = row_until(&m.hub, &thread, "the turn its node began", |row| row.state == pill_proto::ThreadState::Running).await;
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.as_ref()), (true, Some(&lab)), "placed as it was let in: {row:?}");
    assert_eq!(row.turn_sandbox_workspace.as_deref(), Some("/srv/custom-sbx/workspace"), "where it works there: {row:?}");
    assert_eq!(row.turn_sandbox_workspace, first.turn_sandbox_workspace, "in the workspace the hub's own turn had");
    placed_at_provider(&m.hub, &thread, &lab, "the turn its node began").await;

    // It leaves work running there, and ends.
    conn.send(&background_frame(&thread, 1, LiveState::Running, true)).await;
    row_until(&m.hub, &thread, "word of its work", |row| row.holds_work).await;
    last = end_turn(&mut conn, &thread, last + 1).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let row = placed_at_provider(&m.hub, &thread, &lab, "its work between turns").await;
    assert_ne!(row.state, pill_proto::ThreadState::Running, "the premise: between turns");

    // The work wakes it.
    conn.send(&NodeFrame::Entry(mark_piece(&thread, last + 1, started()))).await;
    let row = row_until(&m.hub, &thread, "the turn its work woke", |row| row.state == pill_proto::ThreadState::Running).await;
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.as_ref()), (true, Some(&lab)), "{row:?}");
    last = end_turn(&mut conn, &thread, last + 1).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(placings(&m.hub, &thread).await, told, "nothing told again of a turn placed as it was let in");

    // Its work over, its harness gone (a node that does not say what it holds
    // in the background, as this one, may hold some for as long as it is up):
    // nowhere.
    conn.send(&background_frame(&thread, 2, LiveState::Asleep, false)).await;
    let row = row_until(&m.hub, &thread, "its work over", |row| !row.holds_work).await;
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.clone()), (false, None), "{row:?}");
    assert_eq!(m.hub.nodes.foreign_link_frames(), 0);
}

/// The turn's end reaches the hub before word that it left work running
/// (Defect 4's race): the word says where, so the sandbox is known again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn word_of_work_left_in_a_sandbox_after_its_turn_ended_places_it_there() {
    let mut m = setup_many("sandbox-work-after-end", &[("Lab Sandbox", PRIVATE)]).await;
    std::fs::write(m.provs[0].here.join("workspace-at"), "/srv/custom-sbx/workspace\n").unwrap();
    let lab = m.provs[0].provider.id.clone();
    let thread = thread_at(&mut m, "Leaves work", "sandbox:auto");
    let _conn = holding_work_after_a_turn(&mut m, &thread).await;
    let row = placed_at_provider(&m.hub, &thread, &lab, "the work it left").await;
    assert_ne!(row.state, pill_proto::ThreadState::Running, "between turns: {row:?}");
    assert_eq!(row.turn_sandbox_workspace.as_deref(), Some("/srv/custom-sbx/workspace"), "and the workspace it works in: {row:?}");
}

/// The same word told before with no place (by a hub from before, which knew
/// none to say), and said again by its node as it comes back, the very
/// frame: told with where, it is a word of its own, never refused as the
/// first said otherwise.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn word_of_work_told_before_with_no_place_places_it_when_said_again() {
    let mut m = setup_many("sandbox-work-said-again", &[("Lab Sandbox", PRIVATE)]).await;
    let lab = m.provs[0].provider.id.clone();
    let thread = thread_at(&mut m, "Told before", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);

    let before = Command::HubThreadHoldsWork(pill_proto::command::ThreadHoldsWork { thread: thread.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None });
    m.hub.record.hub(format!("holds-work:{thread}:true:false:1"), before).await.unwrap();
    let row = row_of(&m.hub, &thread).await;
    assert!(row.holds_work && !row.turn_in_sandbox, "the premise: held, nowhere: {row:?}");

    conn.send(&held_work_frame(&thread, 1)).await;
    placed_at_provider(&m.hub, &thread, &lab, "the work said again").await;
    let raw = rusqlite::Connection::open(m.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let told: i64 = raw.query_row("SELECT count(*) FROM commands WHERE id LIKE ?1", [format!("holds-work:{thread}:true:false:1%")], |row| row.get(0)).unwrap();
    assert_eq!(told, 2, "the same frame, told once each way");
}

/// A `sandbox:auto` thread that ran a turn there, its next turn wanted with a
/// message waiting and let in by the record, which does not know where it
/// runs yet; and its node, meanwhile, beginning a turn of its own. With
/// `works_on`, the turn before left work running in the sandbox: the record
/// shows that turn's sandbox still, a stale workspace in it. The runner is
/// held, so it hears of both at once. The start's piece, and what lets the
/// runner go.
async fn wanted_as_its_node_begins(m: &mut Many, title: &str, works_on: bool) -> (ThreadId, Conn, u64, tokio::sync::oneshot::Sender<()>) {
    let thread = thread_at(m, title, "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    turn_placed(&m.hub, &thread).await;
    if works_on {
        leaves_work(&m.hub, &mut conn, &thread).await;
    }
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    m.hub.settle().await;

    let release = m.hub.pause_runner().await;
    m.member.done("thread.send", json!({ "thread": thread, "text": "And then" }));
    let want = pill_proto::command::Command::HubTurnWanted(pill_proto::command::TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false });
    m.hub.record.hub(format!("wanted-{thread}"), want).await.unwrap();
    conn.send(&NodeFrame::Entry(mark_piece(&thread, last + 1, started()))).await;
    wait_for("its start to be written", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.started_seq == last + 1)).await;
    let row = row_of(&m.hub, &thread).await;
    assert!(row.state == pill_proto::ThreadState::Running && row.turn_unsaid, "the premise: running, not placed: {row:?}");
    assert_eq!((row.holds_work, row.turn_in_sandbox, row.turn_sandbox_provider.is_some()), (works_on, works_on, works_on), "the premise: nowhere, or where the turn before left work: {row:?}");
    (thread, conn, last + 1, release)
}

/// The turn open in `thread` leaves work running in its sandbox as its node
/// says it, in a workspace the sandbox no longer has: only a turn placed
/// anew is said the one it has.
async fn leaves_work(hub: &Hub, conn: &mut Conn, thread: &ThreadId) {
    conn.send(&background_frame(thread, 1, pill_proto::wire::LiveState::Running, true)).await;
    row_until(hub, thread, "word of its work", |row| row.holds_work).await;
    hub.settle().await;
    change_row(hub, thread, &format!("json_set(body, '$.turn_sandbox_workspace', '{STALE_WORKSPACE}')"));
}

/// [`leaves_work`]'s.
const STALE_WORKSPACE: &str = "/srv/an-earlier/workspace";

/// The record runs the thread's turn, not placed yet, as the node begins one
/// itself (Defect 3): the start says where it runs, so what it calls is
/// known to come from its sandbox; and the message that waited is given to
/// the turn after. So too where the record shows the sandbox of the turn
/// before, for the work it left there: this turn is placed anew all the
/// same, once, and said to take nothing that waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_finds_its_running_turn_not_placed_and_places_it() {
    for (name, works_on) in [("sandbox-unplaced-start", false), ("sandbox-unplaced-start-works-on", true)] {
        let mut m = setup_many(name, &[("Lab Sandbox", PRIVATE)]).await;
        let lab = m.provs[0].provider.id.clone();
        let (thread, mut conn, seq, release) = wanted_as_its_node_begins(&mut m, "Began as it was wanted", works_on).await;
        let told = placings(&m.hub, &thread).await;
        let _ = release.send(());
        row_until(&m.hub, &thread, "the turn to be placed", |row| !row.turn_unsaid).await;
        let row = placed_at_provider(&m.hub, &thread, &lab, "the turn it found running").await;
        assert_eq!(row.state, pill_proto::ThreadState::Running, "it goes on: {row:?}");
        assert_eq!(row.turn_sandbox_workspace, m.hub.sandbox_links.workspace_of(&thread), "where this link's sandbox works: {row:?}");
        assert_ne!(row.turn_sandbox_workspace.as_deref(), Some(STALE_WORKSPACE));
        assert_eq!((row.turn_message.clone(), row.holds_work), (None, works_on), "{row:?}");
        assert!(row.queued.iter().any(|q| q.text == "And then"), "what waited waits on: {:?}", row.queued);
        assert_eq!(placings(&m.hub, &thread).await, told + 1, "placed once");
        end_turn(&mut conn, &thread, seq).await;
        let turn = conn.until("the turn after", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
        assert!(turn.message.text.contains("And then"), "{:?}", turn.message.text);
    }
}

/// The thread moved to a machine while the work its last turn left goes on
/// in its sandbox, and that machine begins its next turn before the hub
/// placed the one it wanted: the record shows the sandbox still, and is told
/// the machine, so nothing the turn calls is taken to come from the sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_on_the_machine_it_moved_to_leaves_the_sandbox_its_work_is_in() {
    let mut m = setup_many("sandbox-unplaced-moved", &[("Lab Sandbox", PRIVATE)]).await;
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    let thread = thread_at(&mut m, "Moves to the Mac", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    turn_placed(&m.hub, &thread).await;
    leaves_work(&m.hub, &mut conn, &thread).await;
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{mac}") }));
    m.hub.settle().await;

    let release = m.hub.pause_runner().await;
    let want = Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false });
    m.hub.record.hub(format!("wanted-{thread}"), want).await.unwrap();
    m.hub.transcripts.set(&thread, Meta::Link(None));
    m.hub.transcripts.set(&thread, Meta::Node(mac.clone()));
    node.send(&NodeFrame::Entry(mark_piece(&thread, last + 1, started()))).await;
    wait_for("its start to be written", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.started_seq == last + 1)).await;
    let row = row_of(&m.hub, &thread).await;
    assert!(row.state == pill_proto::ThreadState::Running && row.turn_unsaid && row.turn_in_sandbox && row.node.is_none(), "the premise: running, shown in the sandbox it left: {row:?}");
    assert_eq!(m.hub.transcripts.view(&thread).and_then(|v| v.runner()), Some(mac.clone()), "the premise: on the Mac");

    let _ = release.send(());
    let row = row_until(&m.hub, &thread, "the turn to be placed", |row| !row.turn_unsaid).await;
    assert_eq!((row.state, row.node.clone()), (pill_proto::ThreadState::Running, Some(mac)), "it goes on, on the Mac: {row:?}");
    assert!(row.holds_work && row.turn_node.is_none(), "its node began it: the hub placed it nowhere: {row:?}");
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.clone(), row.turn_sandbox_workspace.clone(), row.sandbox_provider.clone()), (false, None, None, None), "{row:?}");
    let runtime = m.hub.record.read(move |s| pill_record::runtime_of(s, &row)).await.unwrap();
    assert!(!matches!(runtime, Some(pill_proto::EffectiveRuntime::Sandbox { .. })), "{runtime:?}");
}

/// A thread set to run on a machine, whose sandbox then begins a turn by
/// itself: it runs and checks no View's action, by its row and, should that
/// say only the machine, by the link that runs it, its own or the one it helps
/// over. Once the machine runs it, its sandbox kept and connected still, it is
/// the machine's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_a_sandbox_begins_after_its_thread_moved_runs_no_views_action() {
    use pill_hub::sidebar_page_actions::CONTAINED_RUN;
    async fn refusals(hub: &Hub, thread: &ThreadId) -> Vec<String> {
        let page = "spg_01JD0000000000000000000001";
        let mut said = Vec::new();
        for (name, args) in [("sidebar_page.action_run", json!({ "page": page, "action": "prs" })), ("sidebar_page.action_preflight", json!({ "page": page }))] {
            let with = pill_hub::registry::ReadWith { now: 0, transcripts: None, past: None, places: None, way: Some(hub.way.as_ref()), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
            let actor = pill_proto::Actor::Thread { thread: thread.clone() };
            said.push(Box::pin(pill_hub::board::read(&hub.record, &with, &actor, name, args)).await.expect_err(name));
        }
        // That holds back a View's action alone: a cloud sandbox's thread
        // sets up an integration of the owner's as one on the machine does.
        let setup = pill_hub::integrations::setup_thread_owner(&hub.way, thread).await;
        assert!(matches!(setup, Ok(pill_proto::Actor::Member { .. })), "{setup:?}: {said:?}");
        said
    }
    let contained = |said: &[String]| said.iter().all(|why| why == CONTAINED_RUN);
    let past = |said: &[String]| said.iter().all(|why| why.contains("spg_01JD0000000000000000000001"));

    let mut m = setup_many("sandbox-begun-after-moved", &[("Lab Sandbox", PRIVATE)]).await;
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (_node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    let thread = thread_at(&mut m, "Wakes itself", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    turn_placed(&m.hub, &thread).await;
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{mac}") }));
    m.hub.settle().await;

    conn.send(&NodeFrame::Entry(mark_piece(&thread, last + 1, started()))).await;
    let row = row_until(&m.hub, &thread, "the turn its sandbox began", |row| row.state == pill_proto::ThreadState::Running).await;
    assert!(!row.turn_in_sandbox && row.turn_off_machines.is_some() && row.turn_off_machines == row.turn, "said to run on no machine: {row:?}");
    let kept = m.hub.record.read(move |s| s.thread_kept(&row)).await.unwrap();
    assert_eq!(kept, Some(pill_record::Kept::Sandbox));
    let said = refusals(&m.hub, &thread).await;
    assert!(contained(&said), "{said:?}");

    // Its row saying the machine alone: by the link that runs it.
    m.hub.settle().await;
    let bare = format!("json_set(json_remove(body, '$.turn_off_machines', '$.sandbox_provider', '$.turn_in_sandbox', '$.turn_sandbox_provider'), '$.node', '{mac}')");
    change_row(&m.hub, &thread, &bare);
    let kept = row_of(&m.hub, &thread).await;
    assert_eq!(m.hub.record.read(move |s| s.thread_kept(&kept)).await.unwrap(), None, "the premise: its row says the machine");
    let said = refusals(&m.hub, &thread).await;
    assert!(contained(&said), "its own link: {said:?}");

    // One that helps over that link, and before it does.
    let helper = thread_at(&mut m, "Helps", &format!("node:{mac}"));
    let said = refusals(&m.hub, &helper).await;
    assert!(past(&said), "the premise: on the machine: {said:?}");
    let link = m.hub.sandbox_links.live(&thread).expect("its link, connected");
    m.hub.sandbox_links.bind_helper(&helper, &link);
    m.hub.transcripts.set(&helper, Meta::Link(Some(link)));
    let said = refusals(&m.hub, &helper).await;
    assert!(contained(&said), "over another's link: {said:?}");

    // The machine runs it now: its sandbox's link, up still, says nothing.
    m.hub.transcripts.set(&thread, Meta::Node(mac));
    assert!(m.hub.sandbox_links.live(&thread).is_some(), "the premise: its sandbox is up");
    let said = refusals(&m.hub, &thread).await;
    assert!(past(&said), "{said:?}");
}

/// A machine asks to give a task to a helper a live sandbox link still runs:
/// refused before anything of it is written, so the helper stays held as left
/// in its sandbox (`Thread::turn_off_machines`), which only a run on a machine
/// ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_gives_no_task_to_a_helper_a_sandboxs_link_still_runs() {
    let mut m = setup_many("sandbox-helper-elsewhere", &[("Lab Sandbox", PRIVATE)]).await;
    let mac: NodeId = IdGen::new().id(1);
    let key = "the-key-the-mac-was-given";
    m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
    wait_for("the Mac, connected", || m.hub.nodes.outbox().connected(&mac)).await;
    let helper = thread_at(&mut m, "Helps", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": helper, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &helper).await;
    turn_placed(&m.hub, &helper).await;
    let last = end_turn(&mut conn, &helper, seq).await;
    m.member.at_rest(helper.as_str(), last - 1, WITHIN);

    // The thread it helps runs on the Mac.
    let parent = thread_at(&mut m, "Moved to the Mac", &format!("node:{mac}"));
    m.member.done("thread.send", json!({ "thread": parent, "text": "Go on" }));
    let turn = node.until("the parent's turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&parent, 1, started()))).await;
    wait_for("the parent's turn, open", || m.hub.transcripts.view(&parent).is_some_and(|v| v.turn_open)).await;
    change_row(&m.hub, &helper, &format!("json_set(body, '$.parent', json('{{\"thread\":\"{parent}\",\"as\":\"helper\"}}'))"));
    m.hub.settle().await;
    let link = m.hub.sandbox_links.live(&helper).expect("its link, connected");
    assert_eq!(m.hub.transcripts.view(&helper).and_then(|v| v.runner()), Some(link), "the premise: its sandbox runs it");
    let before = row_of(&m.hub, &helper).await;
    assert!(before.turn_off_machines.is_some() && before.turn.is_none(), "the premise: idle, left in its sandbox: {before:?}");

    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Helps".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    node.send(&NodeFrame::Helper(asked)).await;
    let refused = node.until("the refusal", |f| if let HubFrame::HelperRefused(r) = f { Some(r.clone()) } else { None }).await;
    assert_eq!((&refused.helper, refused.reason.as_str()), (&helper, "that thread lives on another machine"));
    m.hub.settle().await;
    let after = row_of(&m.hub, &helper).await;
    assert_eq!((after.rev, &after.turn_off_machines, after.state), (before.rev, &before.turn_off_machines, before.state), "nothing written: {after:?}");
}

/// A View a sandbox's turn publishes is checked before the record is told of
/// it (its file read here, held open): the thread placed on the machine
/// meanwhile, its action there waits for that machine's owner all the same,
/// and that machine is asked nothing of it. The same over the sandbox's link
/// and by the hub's socket.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_published_from_a_sandbox_approves_nothing_on_the_machine_its_thread_is_placed_on_meanwhile() {
    const PAGE: &str = "<!doctype html><html><head><style>.u-page{padding:16px;color:var(--u-text)}</style></head>\
<body><main class=\"u-page\"><h2>Release board</h2></main><script>pill.ready();</script></body></html>";
    for over_the_link in [true, false] {
        let mut m = setup_many(&format!("sandbox-view-moved-{over_the_link}"), &[("Lab Sandbox", PRIVATE)]).await;
        let mac: NodeId = IdGen::new().id(1);
        let key = "the-key-the-mac-was-given";
        m.member.done("node.pair", json!({ "id": mac, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
        let (mut node, _) = common::StandIn::welcomed(&format!("ws://{}", m.hub.node_address()), mac.as_str(), key).await;
        wait_for("the Mac, connected", || m.hub.nodes.outbox().connected(&mac)).await;
        let project = m.member.created("project.create", json!({ "name": "Site" }));
        let thread = ThreadId::parse(&m.member.created("thread.create", json!({ "project": project, "title": "Builds the board", "harness": "a-harness" }))).unwrap();
        m.member.done("thread.set_target", json!({ "thread": thread, "target": "sandbox:auto" }));
        m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
        let mut conn = m.provs[0].sandboxd.next().await;
        start_turn(&mut conn, &thread).await;
        let turn = turn_placed(&m.hub, &thread).await.turn.expect("its turn");

        let args = json!({ "slug": "board", "title": "Board", "path": "dist/index.html", "actions": [{ "name": "prs", "script": "#!/bin/sh\ncat\n", "target_node": mac }] });
        let by_socket = if over_the_link {
            conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-view".into(), thread: thread.clone(), tool: "sidebar_page_upsert".into(), arguments: args, at: now_ms() })).await;
            None
        } else {
            let socket = m.hub.config.socket.clone();
            let token = m.hub.tokens.for_thread(&thread, pill_hub::Clock::now(m.clock.as_ref())).unwrap();
            Some(tokio::task::spawn_blocking(move || {
                let mut client = Client::connect(&socket, json!({ "kind": "thread", "token": token }));
                wait_token_good(&mut client);
                client.cmd("sidebar_page.upsert", args)
            }))
        };
        let order = conn.until("the View's file, read in its sandbox", file_read_of).await;

        // Set to the Mac and said to run there while its file is read.
        m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{mac}") }));
        let start = pill_proto::command::TurnStart { thread: thread.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false };
        m.hub.record.hub(format!("on-the-mac-{thread}"), Command::HubTurnStarted(start)).await.unwrap();
        let by = pill_proto::Actor::Thread { thread: thread.clone() };
        let action = pill_proto::SidebarPageAction { name: "prs".into(), closure_sha256: format!("sha256:{}", "7".repeat(64)), target_node: Some(mac.clone()), ..Default::default() };
        assert!(m.hub.record.read(move |s| s.sidebar_page_publish_approves(&by, &action, false, &pill_proto::Shown::Unsaid)).await.unwrap(), "the premise: judged by where it is now, it would approve its own");

        conn.send(&piece_for(&order, PAGE.as_bytes(), None)).await;
        match by_socket {
            Some(sent) => drop(sent.await.unwrap().expect("published")),
            None => {
                let result = conn.until("the call's result", |f| if let HubFrame::ToolResult(r) = f { Some(r.clone()) } else { None }).await;
                assert_eq!((result.call.as_str(), result.error.as_deref()), ("c-view", None), "{result:?}");
            }
        }
        let page = m.hub.record.read(|s| s.all::<pill_proto::SidebarPage>()).await.unwrap().into_iter().find(|page| page.slug == "board").expect("published");
        assert_eq!(page.actions.iter().map(|action| (action.name.as_str(), action.target_node.as_ref())).collect::<Vec<_>>(), [("prs", Some(&mac))]);
        assert!(page.approved.is_empty(), "over its link {over_the_link}: {:?}", page.approved);
        let asked = tokio::time::timeout(Duration::from_millis(400), node.until("no check on the Mac", |f| serde_json::to_string(f).unwrap().contains("prs").then_some(()))).await;
        assert!(asked.is_err(), "over its link {over_the_link}: the Mac was asked of its action");
    }
}

/// The same, its work come to straddle a sealed wall meanwhile: the record
/// refuses it its sandbox, so its turn ends and is stopped on the link,
/// never left running where nothing may know of it. The sandbox the turn
/// before was let into lets this one in no more than no sandbox does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_whose_sandbox_is_refused_ends_its_turn_and_stops_it() {
    for (name, works_on) in [("sandbox-unplaced-refused", false), ("sandbox-unplaced-refused-works-on", true)] {
        refused_as_its_node_begins(name, works_on).await;
    }
}

async fn refused_as_its_node_begins(name: &str, works_on: bool) {
    let mut m = setup_many(name, &[("Lab Sandbox", PRIVATE)]).await;
    let vault = m.member.created("compartment.create", json!({ "name": "Client A", "sealed": true }));
    let sealed = m.member.created("project.create", json!({ "name": "Client A work" }));
    m.member.done("project.set_compartment", json!({ "project": sealed, "compartment": vault }));
    let open = m.member.created("project.create", json!({ "name": "Spring launch" }));
    let mut made = |title: &str, project: &str| ThreadId::parse(&m.member.created("thread.create", json!({ "title": title, "harness": "a-harness", "project": project }))).unwrap();
    let (root, middle) = (made("Sealed root", &sealed), made("Open middle", &open));

    let (thread, mut conn, _, release) = wanted_as_its_node_begins(&mut m, "Straddles as it begins", works_on).await;
    for (child, parent) in [(&middle, &root), (&thread, &middle)] {
        change_row(&m.hub, child, &format!("json_set(body, '$.parent', json('{}'))", json!({ "thread": parent, "as": "helper" })));
    }
    let _ = release.send(());
    let stopped = conn
        .until("its stop", |f| match f {
            HubFrame::Interrupt(order) if order.thread == thread => Some(Ok(())),
            HubFrame::StartTurn(t) if t.thread == thread => Some(Err(t.id.clone())),
            _ => None,
        })
        .await;
    assert_eq!(stopped, Ok(()), "stopped, and no turn sent there");
    let row = row_until(&m.hub, &thread, "its turn to end", |row| row.state != pill_proto::ThreadState::Running).await;
    // Only the work the turn before left is still there.
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.is_some()), (works_on, works_on), "{row:?}");
    let over = row.last_turn.expect("a turn, over");
    assert_eq!(over.how, pill_proto::HowEnded::Failed);
    assert!(over.reason.as_deref().is_some_and(|why| why.contains(pill_record::SANDBOX_STRADDLES)), "{over:?}");
}

/// A turn open in its sandbox that the record does not know the place of (a
/// hub from before kept none) is placed as a hub started again takes its
/// threads up, with no new start to say so. So is one the record shows in
/// the sandbox of the turn before, for the work that one left there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_places_an_open_turn_the_record_did_not() {
    for (name, works_on) in [("sandbox-unplaced-reconcile", false), ("sandbox-unplaced-reconcile-works-on", true)] {
        placed_as_the_hub_starts_again(name, works_on).await;
    }
}

async fn placed_as_the_hub_starts_again(name: &str, works_on: bool) {
    let mut m = setup_many(name, &[("Lab Sandbox", PRIVATE)]).await;
    let lab = m.provs[0].provider.id.clone();
    let thread = thread_at(&mut m, "Open across a restart", "sandbox:auto");
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    turn_placed(&m.hub, &thread).await;
    wait_for("the turn to be open", || m.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    m.hub.settle().await;
    let turn = row_of(&m.hub, &thread).await.turn.expect("a turn");
    // As a turn begun by its node was left by a hub that stopped before it
    // said where: placed nowhere, under no word of the hub's.
    let raw = rusqlite::Connection::open(m.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let forgot = raw.execute("DELETE FROM commands WHERE id LIKE ?1", [format!("turn-started:{thread}:{turn}:%")]).unwrap();
    assert!(forgot > 0, "the premise: the hub had said where");
    drop(raw);
    if works_on {
        change_row(&m.hub, &thread, &format!("json_set(body, '$.turn_unsaid', json('true'), '$.holds_work', json('true'), '$.turn_sandbox_workspace', '{STALE_WORKSPACE}')"));
    } else {
        change_row(&m.hub, &thread, "json_remove(body, '$.turn_in_sandbox', '$.turn_sandbox_provider', '$.turn_sandbox_workspace')");
    }
    let row = row_of(&m.hub, &thread).await;
    assert_eq!((row.turn_in_sandbox, row.turn_unsaid), (works_on, works_on), "the premise");

    let mut m = m.restart().await;
    drop(conn);
    let mut conn = m.provs[0].sandboxd.next().await;
    row_until(&m.hub, &thread, "the turn to be placed", |row| row.turn_in_sandbox && !row.turn_unsaid).await;
    let row = placed_at_provider(&m.hub, &thread, &lab, "the turn still open").await;
    assert_ne!(row.turn_sandbox_workspace.as_deref(), Some(STALE_WORKSPACE), "placed anew: {row:?}");
    assert_eq!((row.state, row.turn), (pill_proto::ThreadState::Running, Some(turn)), "the same turn goes on");
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
}

/// `itm_01MA7THJ7WHEV3QWP0ZVEGP8C1` Step 3 P1-1: a helper begun over the
/// link of a parent given a folder never takes the sandbox's whole
/// workspace. The parent works in its folder (told no workspace), so the
/// helper is told none either, and a pull of its into the workspace beyond
/// that folder is still asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_of_a_parent_given_a_folder_is_never_told_the_sandbox_workspace() {
    use std::os::unix::fs::PermissionsExt;
    let mut m = setup_many("sandbox-begun-folder-helper", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    const WS: &str = "/srv/custom-sbx/workspace";
    std::fs::write(m.provs[0].here.join("workspace-at"), format!("{WS}\n")).unwrap();
    let lab = m.provs[0].provider.id.clone();
    let jobs_dir = m.provs[0].here.parent().unwrap().join("jobs-plugin");
    std::fs::create_dir_all(&jobs_dir).unwrap();
    let jobs = jobs_dir.join("pill-sandbox-jobs");
    std::fs::write(&jobs, "#!/bin/sh\ncase \"$1\" in describe) echo '{\"api\":1,\"name\":\"Jobs\",\"fields\":{}}' ;; *) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;; esac\n").unwrap();
    std::fs::set_permissions(&jobs, std::fs::Permissions::from_mode(0o755)).unwrap();
    m.member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": jobs.display().to_string(), "name": "Jobs", "fields": {}, "use_for_heavy_jobs": true }));

    let parent = m.member.created("thread.create", json!({ "title": "Builds", "harness": "a-harness", "folder": format!("{WS}/sub") }));
    m.member.done("thread.set_target", json!({ "thread": parent, "target": "sandbox:auto" }));
    let parent = ThreadId::parse(&parent).unwrap();
    m.member.done("thread.send", json!({ "thread": parent, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &parent).await;
    let row = placed_at_provider(&m.hub, &parent, &lab, "the parent given a folder").await;
    assert_eq!(row.turn_sandbox_workspace, None, "a parent given a folder is told no workspace: {row:?}");
    let last = end_turn(&mut conn, &parent, seq).await;
    m.member.at_rest(parent.as_str(), last - 1, WITHIN);

    // Its harness wakes itself, so no member's word is carried down to a
    // helper (one would run its jobs as the member, unasked): told no
    // workspace either.
    let seq = last + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&parent, seq, started()))).await;
    let row = placed_at_provider(&m.hub, &parent, &lab, "the self-woken parent given a folder").await;
    assert_eq!(row.turn_sandbox_workspace, None, "a self-woken parent given a folder is told no workspace: {row:?}");

    // A helper its agent starts over its link, in that running turn.
    let helper: ThreadId = IdGen::new().id(now_ms());
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    conn.send(&NodeFrame::Helper(asked)).await;
    let granted = conn
        .until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if g.helper == helper || g.thread == helper => Some(Ok(g.clone())),
            HubFrame::HelperRefused(r) if r.helper == helper => Some(Err(r.reason.clone())),
            _ => None,
        })
        .await;
    assert!(granted.is_ok(), "refused: {granted:?}");
    conn.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
    let row = placed_at_provider(&m.hub, &helper, &lab, "the helper").await;
    assert_eq!(row.turn_sandbox_workspace, None, "the helper of a parent given a folder took the sandbox's workspace: {row:?}");

    // Its pull into the workspace, outside its parent's folder, is asked.
    let mut as_helper = connect_thread(&m.hub, &helper, pill_hub::Clock::now(m.clock.as_ref()));
    let asked = as_helper.done("job.start", json!({ "thread": helper, "command": "make out", "sandbox": { "upload": false, "pull": { "paths": ["out"], "to": format!("{WS}/other") } } }));
    assert!(asked["output"]["ask"]["id"].as_str().is_some(), "the helper's pull beyond its parent's folder is not asked: {asked}");

    let helper_last = end_turn(&mut conn, &helper, 1).await;
    m.member.at_rest(helper.as_str(), helper_last - 1, WITHIN);
    let last = end_turn(&mut conn, &parent, seq).await;
    m.member.at_rest(parent.as_str(), last - 1, WITHIN);
    assert_eq!(m.hub.nodes.foreign_link_frames(), 0);
}

/// The record's row of `thread` once its running turn is placed at
/// `provider` with no node, and where it runs said as that sandbox.
async fn placed_at_provider(hub: &Hub, thread: &ThreadId, provider: &pill_proto::SandboxProviderId, what: &str) -> pill_proto::Thread {
    let row = turn_placed(hub, thread).await;
    assert_eq!((row.node.clone(), row.turn_sandbox_provider.clone()), (None, Some(provider.clone())), "{what}: placed at its link's provider, no node");
    let read = row.clone();
    let runtime = hub.record.read(move |s| pill_record::runtime_of(s, &read)).await.unwrap();
    assert_eq!(runtime, Some(pill_proto::EffectiveRuntime::Sandbox { provider: provider.clone() }), "{what}");
    row
}

/// `#19755` P2-1, the other ways a helper over a sandbox's link is let
/// run: a later run its parent's agent gives a helper it made (only room
/// is asked for, with a new turn), and a run that found no room, waited in
/// the queue, and was let go once room appeared (`let_go`). Each is placed
/// at the parent's sandbox's provider as its first run is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn later_and_queued_helper_runs_over_a_sandbox_link_are_placed_at_its_provider() {
    let mut m = setup_many("sandbox-begun-helpers", &[("Lab Sandbox", PRIVATE)]).await;
    let lab = m.provs[0].provider.id.clone();
    // A project in any sandbox, whose role runs two at once; its lead
    // starts the parent in that role, as a member names no role.
    let (project, _) = m.member.project_with("Atlas", json!({ "harness": "a-harness" }));
    m.member.done("project.set_target", json!({ "project": project, "target": "sandbox:auto" }));
    let workers = m.member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Workers", "harness": "a-harness" }));
    m.member.done("role.update", json!({ "role": workers, "at_once": 2 }));
    let lead = ThreadId::parse(&m.member.created("thread.create", json!({ "title": "Lead", "project": project }))).unwrap();
    let parent: ThreadId = connect_thread(&m.hub, &lead, now_ms())
        .created("thread.create", json!({ "title": "Parent", "project": project, "role": workers, "harness": "a-harness" }))
        .parse()
        .unwrap();
    m.member.done("thread.send", json!({ "thread": parent, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn, &parent).await;
    placed_at_provider(&m.hub, &parent, &lab, "the parent").await;

    let ask = |thread: &ThreadId| pill_proto::wire::HelperFrame { thread: thread.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    async fn leave(conn: &mut Conn, helper: &ThreadId) -> Result<pill_proto::wire::HelperGrant, String> {
        conn.until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if &g.helper == helper => Some(Ok(g.clone())),
            HubFrame::HelperRefused(r) if &r.helper == helper => Some(Err(format!("refused: {}", r.reason))),
            HubFrame::HelperQueued(q) if &q.helper == helper => Some(Err(format!("queued: {}", q.reason))),
            _ => None,
        })
        .await
    }

    // Two helpers made and run once each, in turn.
    let (first, second): (ThreadId, ThreadId) = (IdGen::new().id(now_ms()), IdGen::new().id(now_ms() + 1));
    let mut first_turn = None;
    for helper in [&first, &second] {
        conn.send(&NodeFrame::Helper(ask(helper))).await;
        leave(&mut conn, helper).await.unwrap();
        conn.send(&NodeFrame::Entry(mark_piece(helper, 1, started()))).await;
        let row = placed_at_provider(&m.hub, helper, &lab, "a helper's first run").await;
        first_turn.get_or_insert(row.turn.clone());
        let last = end_turn(&mut conn, helper, 1).await;
        m.member.at_rest(helper.as_str(), last - 1, WITHIN);
    }

    // The first is given a second task: a new turn, placed there too. The
    // role is full now (the parent and it run).
    conn.send(&NodeFrame::Helper(ask(&first))).await;
    leave(&mut conn, &first).await.unwrap();
    conn.send(&NodeFrame::Entry(mark_piece(&first, 4, started()))).await;
    let row = placed_at_provider(&m.hub, &first, &lab, "a helper's later run").await;
    assert_ne!(Some(row.turn.clone()), first_turn, "a later run is a turn of its own");

    // The second, given a task, finds no room and waits in the queue; its
    // node holds the run. The first's run ends: the record starts the one
    // that waited, its node is given leave, and it is placed there too.
    conn.send(&NodeFrame::Helper(ask(&second))).await;
    let waits = leave(&mut conn, &second).await.unwrap_err();
    assert!(waits.starts_with("queued:"), "{waits}");
    let last = end_turn(&mut conn, &first, 4).await;
    m.member.at_rest(first.as_str(), last - 1, WITHIN);
    leave(&mut conn, &second).await.expect("leave once room appeared");
    conn.send(&NodeFrame::Entry(mark_piece(&second, 4, started()))).await;
    placed_at_provider(&m.hub, &second, &lab, "a helper let go from the queue").await;
    let last = end_turn(&mut conn, &second, 4).await;
    m.member.at_rest(second.as_str(), last - 1, WITHIN);
    assert_eq!(m.hub.nodes.foreign_link_frames(), 0);
}

/// How [`leave_over_a_sandbox_link`] goes for a helper that never ran.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Leave {
    /// It is given leave.
    Given,
    /// Its token cannot be made.
    NoToken,
    /// The record refuses it as it is placed: whom it helps cannot all be seen
    /// by then.
    Placing,
    /// The same, of one that has a token already.
    PlacingWithToken,
    /// The same, of one bound to a sandbox's link of before.
    PlacingBoundEarlier,
}

/// A helper that never ran, let go of the queue over its parent's sandbox link,
/// is noted as run there, and given a token, only once it has leave: refused by
/// the record as it is placed, or its token not made, its node is told why, its
/// turn is over, and it is bound to no link, made nowhere, and has no token, in
/// `keys.db` or out of it. A token it had already stays its own, and a link it
/// was bound to before is the one it is bound to after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_refused_as_it_is_let_go_over_a_sandbox_link_is_left_as_it_was() {
    for leave in [Leave::Placing, Leave::PlacingWithToken, Leave::PlacingBoundEarlier, Leave::NoToken, Leave::Given] {
        leave_over_a_sandbox_link(leave, true).await;
    }
}

/// So too one whose run the record starts at once, never queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_refused_leave_at_once_over_a_sandbox_link_is_left_as_it_was() {
    for leave in [Leave::Placing, Leave::PlacingWithToken, Leave::PlacingBoundEarlier, Leave::NoToken, Leave::Given] {
        leave_over_a_sandbox_link(leave, false).await;
    }
}

/// A helper that never ran, asked for over its parent's sandbox link, going as
/// `leave` says, let go of the queue or not (`queued`).
async fn leave_over_a_sandbox_link(leave: Leave, queued: bool) {
    let at = format!("{leave:?}-{queued}").to_lowercase();
    let refused = match leave {
        Leave::Given => None,
        Leave::NoToken => Some("could not make its token"),
        _ => Some("crosses a sealed compartment's wall"),
    };
    let mut m = setup_many(&format!("sandbox-leave-{at}"), &[("Lab Sandbox", PRIVATE)]).await;
    let lab = m.provs[0].provider.id.clone();
    // A role that runs two at once: the parent, and one helper of its.
    let (project, _) = m.member.project_with("Atlas", json!({ "harness": "a-harness" }));
    m.member.done("project.set_target", json!({ "project": project, "target": "sandbox:auto" }));
    let workers = m.member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Workers", "harness": "a-harness" }));
    m.member.done("role.update", json!({ "role": workers, "at_once": 2 }));
    let lead = ThreadId::parse(&m.member.created("thread.create", json!({ "title": "Lead", "project": project }))).unwrap();
    let mut as_lead = connect_thread(&m.hub, &lead, now_ms());
    let mut worker = |title: &str| ThreadId::parse(&as_lead.created("thread.create", json!({ "title": title, "project": project, "role": workers, "harness": "a-harness" }))).unwrap();
    let (parent, helper) = (worker("Parent"), worker("Never ran"));
    m.member.done("thread.send", json!({ "thread": parent, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn, &parent).await;
    placed_at_provider(&m.hub, &parent, &lab, "the parent").await;

    let raw = rusqlite::Connection::open(m.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let under = json!({ "parent": { "thread": parent, "as": "helper" } }).to_string();
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [under.as_str(), helper.as_str()]).unwrap(), 1);
    m.hub.settle().await;

    async fn answered(conn: &mut Conn, parent: &ThreadId, helper: &ThreadId, ask: bool) -> Option<Result<(), String>> {
        if ask {
            let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
            conn.send(&NodeFrame::Helper(asked)).await;
        }
        conn.until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if &g.helper == helper => Some(Some(Ok(()))),
            HubFrame::HelperRefused(r) if &r.helper == helper => Some(Some(Err(r.reason.clone()))),
            HubFrame::HelperQueued(q) if &q.helper == helper => Some(None),
            _ => None,
        })
        .await
    }
    // Another takes the room there is, so it waits.
    let first: ThreadId = IdGen::new().id(now_ms());
    if queued {
        assert_eq!(answered(&mut conn, &parent, &first, true).await, Some(Ok(())), "{at}: another");
        conn.send(&NodeFrame::Entry(mark_piece(&first, 1, started()))).await;
        placed_at_provider(&m.hub, &first, &lab, "another").await;
        assert_eq!(answered(&mut conn, &parent, &helper, true).await, None, "{at}: it waits");
    }
    let earlier: NodeId = IdGen::new().id(now_ms());
    if leave == Leave::PlacingBoundEarlier {
        m.hub.sandbox_links.bind_helper(&helper, &earlier);
    }
    let had = (leave == Leave::PlacingWithToken).then(|| m.hub.tokens.for_thread(&helper, now_ms()).unwrap());

    let keys = rusqlite::Connection::open(m.config.data.join("keys.db")).unwrap();
    keys.busy_timeout(Duration::from_secs(5)).unwrap();
    // The link it runs over, as noted and as kept; made there; its token.
    let noted = |hub: &Hub| {
        let view = hub.transcripts.view(&helper).unwrap_or_default();
        let kept: i64 = keys.query_row("SELECT count(*) FROM token WHERE thread = ?1", [helper.as_str()], |row| row.get(0)).unwrap();
        (view.link, hub.sandbox_links.helper_link(&helper), view.created, hub.tokens.has(&helper), kept)
    };
    let bound = (leave == Leave::PlacingBoundEarlier).then_some(earlier);
    let before = (None, bound, false, had.is_some(), i64::from(had.is_some()));
    assert_eq!(noted(&m.hub), before, "{at}: the premise");
    match leave {
        Leave::Placing | Leave::PlacingWithToken | Leave::PlacingBoundEarlier => {
            // As its turn starts, before it is placed: the threads it was
            // started from go round in a ring, so no root of them is seen.
            let ring = json!({ "thread": helper, "as": "helper" });
            raw.execute_batch(&format!(
                "CREATE TRIGGER ring AFTER UPDATE ON r_thread WHEN NEW.id = '{helper}' AND json_extract(NEW.body, '$.state') = 'running' \
                 BEGIN UPDATE r_thread SET body = json_set(body, '$.parent', json('{ring}')) WHERE id = '{parent}'; END"
            ))
            .unwrap();
        }
        Leave::NoToken => keys.execute_batch("CREATE TRIGGER full BEFORE INSERT ON token BEGIN SELECT RAISE(ABORT, 'the disk is full'); END").unwrap(),
        Leave::Given => {}
    }

    if queued {
        let last = end_turn(&mut conn, &first, 1).await;
        m.member.at_rest(first.as_str(), last - 1, WITHIN);
    }
    let answer = answered(&mut conn, &parent, &helper, !queued).await;
    if let Some(why) = refused {
        assert!(matches!(&answer, Some(Err(said)) if said.contains(why)), "{at}: {answer:?}");
        wait_for("its turn over", || state_of(&mut m.member, &helper) != "running").await;
        m.hub.settle().await;
        assert_eq!(noted(&m.hub), before, "{at}: as it was");
        if let Some(had) = had {
            assert_eq!(m.hub.tokens.for_thread(&helper, now_ms()).unwrap(), had, "{at}: the token it had");
        }
    } else {
        assert_eq!(answer, Some(Ok(())), "{at}: as ever");
        let link = Some(row_link(&m.hub, &parent));
        assert_eq!(noted(&m.hub), (link.clone(), link, true, true, 1), "{at}: as ever");
        placed_at_provider(&m.hub, &helper, &lab, "a helper let go").await;
    }
}

/// `itm_01MAA5KRPQ682DW3TR30A0REA5` (N1): a helper's trust in its parent's
/// sandbox workspace ends with the parent's turn it was asked for. A
/// helper already running, stamped with the workspace as it began, has its
/// pull into it asked once that turn ends (the record walks its parents
/// again on every pull, `job::turn_sandbox`); and a helper that waited in
/// the queue and is let go over the parent's link after the turn ended is
/// told no workspace at all, its pull into it asked too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_sandbox_workspace_ends_with_its_parents_turn_queued_or_running() {
    use std::os::unix::fs::PermissionsExt;
    let mut m = setup_many("sandbox-helper-workspace-expiry", &[("Lab Sandbox", PRIVATE), ("Mock Cloud", CLOUD)]).await;
    const WS: &str = "/srv/custom-sbx/workspace";
    std::fs::write(m.provs[0].here.join("workspace-at"), format!("{WS}\n")).unwrap();
    let lab = m.provs[0].provider.id.clone();
    // Heavy jobs go to a provider of their own, one that runs nothing: only
    // whether a job is asked is read here.
    let jobs_dir = m.provs[0].here.parent().unwrap().join("jobs-plugin");
    std::fs::create_dir_all(&jobs_dir).unwrap();
    let jobs = jobs_dir.join("pill-sandbox-jobs");
    std::fs::write(&jobs, "#!/bin/sh\ncase \"$1\" in describe) echo '{\"api\":1,\"name\":\"Jobs\",\"fields\":{}}' ;; *) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;; esac\n").unwrap();
    std::fs::set_permissions(&jobs, std::fs::Permissions::from_mode(0o755)).unwrap();
    m.member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": jobs.display().to_string(), "name": "Jobs", "fields": {}, "use_for_heavy_jobs": true }));

    // A project in any sandbox, whose role runs two at once (the parent and
    // one helper); its lead starts the parent in that role, at no folder.
    let (project, _) = m.member.project_with("Atlas", json!({ "harness": "a-harness" }));
    m.member.done("project.set_target", json!({ "project": project, "target": "sandbox:auto" }));
    let workers = m.member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Workers", "harness": "a-harness" }));
    m.member.done("role.update", json!({ "role": workers, "at_once": 2 }));
    let lead = ThreadId::parse(&m.member.created("thread.create", json!({ "title": "Lead", "project": project }))).unwrap();
    let parent: ThreadId = connect_thread(&m.hub, &lead, now_ms())
        .created("thread.create", json!({ "title": "Parent", "project": project, "role": workers, "harness": "a-harness" }))
        .parse()
        .unwrap();
    m.member.done("thread.send", json!({ "thread": parent, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &parent).await;
    let row = placed_at_provider(&m.hub, &parent, &lab, "the parent").await;
    assert_eq!((row.folder.clone(), row.turn_sandbox_workspace.as_deref()), (None, Some(WS)), "the parent: {row:?}");
    let last = end_turn(&mut conn, &parent, seq).await;
    m.member.at_rest(parent.as_str(), last - 1, WITHIN);

    // Its harness wakes itself: a turn begun on the link, told the
    // workspace.
    let seq = last + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&parent, seq, started()))).await;
    let row = placed_at_provider(&m.hub, &parent, &lab, "the self-woken parent").await;
    assert_eq!(row.turn_sandbox_workspace.as_deref(), Some(WS), "the self-woken parent: {row:?}");

    let ask = |thread: &ThreadId| pill_proto::wire::HelperFrame { thread: thread.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
    async fn leave(conn: &mut Conn, helper: &ThreadId) -> Result<pill_proto::wire::HelperGrant, String> {
        conn.until("the helper's leave", |f| match f {
            HubFrame::HelperGranted(g) if &g.helper == helper => Some(Ok(g.clone())),
            HubFrame::HelperRefused(r) if &r.helper == helper => Some(Err(format!("refused: {}", r.reason))),
            HubFrame::HelperQueued(q) if &q.helper == helper => Some(Err(format!("queued: {}", q.reason))),
            _ => None,
        })
        .await
    }
    let pull_into = |by: &ThreadId, to: String| json!({ "thread": by, "command": "make out", "sandbox": { "upload": false, "pull": { "paths": ["out"], "to": to } } });

    // A helper made in that turn and run once (a new helper finds room or
    // is refused; only a later run of one waits in the queue).
    let queued: ThreadId = IdGen::new().id(now_ms());
    conn.send(&NodeFrame::Helper(ask(&queued))).await;
    leave(&mut conn, &queued).await.unwrap();
    conn.send(&NodeFrame::Entry(mark_piece(&queued, 1, started()))).await;
    placed_at_provider(&m.hub, &queued, &lab, "the helper's first run").await;
    let queued_last = end_turn(&mut conn, &queued, 1).await;
    m.member.at_rest(queued.as_str(), queued_last - 1, WITHIN);

    // Another helper in that running turn: stamped with the workspace as it
    // begins, its pull into it runs unasked while the turn runs. The role
    // is full now (the parent and it run).
    let running: ThreadId = IdGen::new().id(now_ms() + 1);
    conn.send(&NodeFrame::Helper(ask(&running))).await;
    leave(&mut conn, &running).await.unwrap();
    conn.send(&NodeFrame::Entry(mark_piece(&running, 1, started()))).await;
    let row = placed_at_provider(&m.hub, &running, &lab, "the running helper").await;
    assert_eq!(row.turn_sandbox_workspace.as_deref(), Some(WS), "the running helper: {row:?}");
    let mut as_running = connect_thread(&m.hub, &running, pill_hub::Clock::now(m.clock.as_ref()));
    let ran = as_running.done("job.start", pull_into(&running, format!("{WS}/out")));
    assert!(ran["output"]["ask"].is_null(), "the running helper's pull into the workspace is asked while its parent's turn runs: {ran}");

    // The first, given a second task in that turn, finds no room and waits
    // in the queue.
    conn.send(&NodeFrame::Helper(ask(&queued))).await;
    let waits = leave(&mut conn, &queued).await.unwrap_err();
    assert!(waits.starts_with("queued:"), "{waits}");

    // The parent's self-woken turn ends, the running helper still open.
    let last = end_turn(&mut conn, &parent, seq).await;
    m.member.at_rest(parent.as_str(), last - 1, WITHIN);
    let asked = as_running.done("job.start", pull_into(&running, format!("{WS}/out")));
    assert!(asked["output"]["ask"]["id"].as_str().is_some(), "the running helper's pull into the workspace is not asked once its parent's turn ended: {asked}");

    // Room appeared: the one that waited is let go over the parent's link,
    // after the turn it was asked for ended. Told no workspace.
    leave(&mut conn, &queued).await.expect("leave once room appeared");
    let queued_seq = queued_last + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&queued, queued_seq, started()))).await;
    let row = placed_at_provider(&m.hub, &queued, &lab, "a helper let go after its parent's turn").await;
    assert_eq!(row.turn_sandbox_workspace, None, "a helper let go after its parent's turn ended was told the workspace: {row:?}");
    let mut as_queued = connect_thread(&m.hub, &queued, pill_hub::Clock::now(m.clock.as_ref()));
    let asked = as_queued.done("job.start", pull_into(&queued, format!("{WS}/out")));
    assert!(asked["output"]["ask"]["id"].as_str().is_some(), "the let-go helper's pull into the workspace is not asked: {asked}");

    let done = end_turn(&mut conn, &running, 1).await;
    m.member.at_rest(running.as_str(), done - 1, WITHIN);
    let done = end_turn(&mut conn, &queued, queued_seq).await;
    m.member.at_rest(queued.as_str(), done - 1, WITHIN);
    assert_eq!(m.hub.nodes.foreign_link_frames(), 0);
}

/// A read the hub asks of a machine or a sandbox's link.
fn file_read_of(frame: &HubFrame) -> Option<pill_proto::wire::ReadFile> {
    match frame {
        HubFrame::ReadFile(order) => Some(order.clone()),
        _ => None,
    }
}

/// The piece answering `order`: `body` whole, or `error`.
fn piece_for(order: &pill_proto::wire::ReadFile, body: &[u8], error: Option<&str>) -> NodeFrame {
    NodeFrame::FilePiece(pill_proto::wire::FilePiece {
        id: order.id.clone(),
        path: order.path.clone(),
        offset: order.offset,
        size: body.len() as u64,
        text: error.is_none().then(|| String::from_utf8_lossy(body).into_owned()),
        length: if error.is_none() { body.len() as u64 } else { 0 },
        error: error.map(str::to_owned),
        ..pill_proto::wire::FilePiece::default()
    })
}

/// Nothing more is read on `node` (the owner's Mac) a while.
async fn nothing_read_on(node: &mut common::StandIn) {
    assert!(tokio::time::timeout(Duration::from_millis(400), node.until("no read on the Mac", file_read_of)).await.is_err(), "the Mac was asked");
}

/// The workspace a test's sandbox works in, set on its binding.
const SANDBOX_WORK: &str = "/home/pill/work";

/// A picture a thread uploads to its wiki from its sandbox by path.
const MARK_SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\" height=\"1\"/></svg>";

/// Seamless writes (itm_01MAACFWKFTPW8V4DV1FPQD6JT): a thread in a cloud
/// sandbox (Home Sandbox's, `boat.dev`'s) writes and edits a file on the
/// owner's Mac through the hub at once, with no ask, as it reads one: the
/// Mac is told `WriteAuthority::Agent` and the hub's lease, never asked
/// over the sandbox's link; its own sandbox's link is never a machine it
/// writes on through these tools.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cloud_sandbox_thread_writes_the_owners_mac_through_the_hub_with_no_ask() {
    use pill_proto::node_files::{FileCommitOutcome, FileEditReply, FileStageReply, FileStatReply, FileVersion};
    use pill_proto::wire::{FileCommitResult, FileEditResult, FileStageResult, FileStatResult, WriteAuthority, FILES_AGENT_WRITES_FEATURE, FILE_WRITE_FEATURE};
    let mut s = setup("sandbox-thread-writes", true).await;
    let mac_id: NodeId = IdGen::new().id(7);
    let mac_key = "the-macs-key";
    s.member.done("node.pair", json!({ "id": mac_id, "name": "MacBook", "public_key": pill_hub::keys::digest(mac_key) }));
    let mut mac = match common::StandIn::hello_full(&format!("ws://{}", s.hub.node_address()), mac_id.as_str(), mac_key, None, false, &["durable_steer", FILE_WRITE_FEATURE, FILES_AGENT_WRITES_FEATURE]).await {
        common::Greeted::Welcomed(node, _) => node,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    wait_for("the Mac, connected", || s.hub.nodes.outbox().connected(&mac_id)).await;
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let thread = s.member.created("thread.create", json!({ "project": project, "title": "Notes", "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let call = |tool: &'static str, args: serde_json::Value| {
        let (way, thread) = (s.hub.way.clone(), thread.clone());
        tokio::spawn(async move { pill_hub::file_write::call(&way, &thread, tool, &args).await })
    };
    let agent = WriteAuthority::agent(vec![thread.to_string()]);

    let pending = call("files_write_on_node", json!({ "node": "MacBook", "path": "/Volumes/ExternalSSD/notes/plan.md", "content": "one" }));
    let HubFrame::FileStat(stat) = mac.until("the stat, on the Mac", |f| matches!(f, HubFrame::FileStat(_)).then(|| f.clone())).await else { unreachable!() };
    assert_eq!(stat.authority, agent);
    mac.send(&NodeFrame::FileStatResult(FileStatResult { id: stat.id, reply: Some(FileStatReply { path: stat.args.path.clone(), version: FileVersion::absent(), writable: true, media_type: None, lease_epoch: None }), error: None })).await;
    let HubFrame::FileStage(stage) = mac.until("the stage", |f| matches!(f, HubFrame::FileStage(_)).then(|| f.clone())).await else { unreachable!() };
    mac.send(&NodeFrame::FileStageResult(FileStageResult { id: stage.id, reply: Some(FileStageReply { token: "d".repeat(32), received: 3, sha256: stage.args.sha256.clone() }), error: None })).await;
    let HubFrame::FileCommit(commit) = mac.until("the commit", |f| matches!(f, HubFrame::FileCommit(_)).then(|| f.clone())).await else { unreachable!() };
    assert_eq!((commit.lease_epoch, &commit.authority), (1, &agent));
    let written = FileVersion { sha256: "a".repeat(64), size: 3, mtime_ns: 1, exists: true };
    mac.send(&NodeFrame::FileCommitResult(FileCommitResult { id: commit.id, outcome: Some(FileCommitOutcome::Committed { new_version: written.clone(), snapshot_id: None, lease_epoch: 1 }), error: None })).await;
    let (content, error) = pending.await.unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(content.contains("\"created\":true"), "{content}");

    let pending = call("files_edit_on_node", json!({ "node": "MacBook", "path": "/Volumes/ExternalSSD/notes/plan.md", "old_text": "one", "new_text": "two" }));
    let HubFrame::FileStat(stat) = mac.until("the stat", |f| matches!(f, HubFrame::FileStat(_)).then(|| f.clone())).await else { unreachable!() };
    mac.send(&NodeFrame::FileStatResult(FileStatResult { id: stat.id, reply: Some(FileStatReply { path: stat.args.path.clone(), version: written, writable: true, media_type: None, lease_epoch: Some(1) }), error: None })).await;
    let HubFrame::FileEdit(edit) = mac.until("the edit", |f| matches!(f, HubFrame::FileEdit(_)).then(|| f.clone())).await else { unreachable!() };
    assert_eq!((edit.lease_epoch, &edit.authority), (2, &agent));
    mac.send(&NodeFrame::FileEditResult(FileEditResult { id: edit.id, reply: Some(FileEditReply { path: edit.args.path.clone(), replacements: 1, version: FileVersion { sha256: "b".repeat(64), size: 3, mtime_ns: 2, exists: true }, snapshot_id: Some("1-0123456789ab".into()), lease_epoch: 2 }), error: None })).await;
    let (content, error) = pending.await.unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(content.contains("\"replacements\":1"), "{content}");

    // A cloud sandbox's link (a box that said in its hello it runs in a
    // provider's sandbox) is never one of the owner's machines: said so
    // plainly, whatever it says it can do, and nothing is asked of it.
    let box_id: NodeId = IdGen::new().id(8);
    let box_key = "the-boxs-key";
    s.member.done("node.pair", json!({ "id": box_id, "name": "Boat box", "public_key": pill_hub::keys::digest(box_key) }));
    let mut boxed = common::StandIn::welcomed_in_sandbox(&format!("ws://{}", s.hub.node_address()), box_id.as_str(), box_key, &["durable_steer", FILE_WRITE_FEATURE, FILES_AGENT_WRITES_FEATURE], "boat").await;
    wait_for("the box, connected", || s.hub.nodes.outbox().connected(&box_id)).await;
    let (_, error) = call("files_write_on_node", json!({ "node": "Boat box", "path": "/workspace/a.md", "content": "x" })).await.unwrap();
    let error = error.expect("refused");
    assert!(error.contains("Boat box is a cloud sandbox: never written through files_*"), "{error}");
    let until = tokio::time::Instant::now() + Duration::from_millis(300);
    while let Ok(frame) = boxed.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
        assert!(!matches!(frame, HubFrame::FileStat(_) | HubFrame::FileStage(_) | HubFrame::FileCommit(_)), "the box was asked {frame:?}");
    }
}

/// `itm_01MA5F0FZ4KDJ55TDA36Y7P7XK`: a file a thread in a cloud sandbox
/// names (`wiki_asset_upload(path)`, `channel_send(attachments)`, a
/// member's click on a file link) is read on that sandbox's own link, a
/// path not absolute in its workspace there, never on the owner's Mac
/// paired and connected beside it; a helper bound over the link reads
/// there too; its link away, the thread's own read fails closed, never
/// read on the Mac instead; and the link is never a machine an agent may
/// name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cloud_sandbox_threads_files_are_read_on_its_own_link_never_the_owners_mac() {
    let mut s = setup("sandbox-thread-files", true).await;
    // The owner's Mac, paired and connected.
    let mac_id: NodeId = IdGen::new().id(7);
    let mac_key = "the-macs-key";
    s.member.done("node.pair", json!({ "id": mac_id, "name": "MacBook", "public_key": pill_hub::keys::digest(mac_key) }));
    let (mut mac, _) = common::StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), mac_id.as_str(), mac_key).await;
    wait_for("the Mac, connected", || s.hub.nodes.outbox().connected(&mac_id)).await;

    // A thread of a project, in a cloud sandbox: no machine of its own.
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let thread = s.member.created("thread.create", json!({ "project": project, "title": "Shots", "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    assert!(s.member.thread(thread.as_str()).0["node"].is_null(), "a sandbox thread has no machine of its own");
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    let link = made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();
    let sb = links.thread_link(&thread).expect("its sandbox's link");
    assert_eq!((sb.link.clone(), sb.workspace.as_deref()), (link.clone(), Some(SANDBOX_WORK)));

    let files = s.hub.way.files().expect("the hub reads files").clone();
    let record = s.hub.record.clone();
    let read = |who: &ThreadId, path: &'static str, own_only: bool| {
        let (files, record, who) = (files.clone(), record.clone(), who.clone());
        tokio::spawn(async move { files.thread_file(&record, &who, path, own_only, 8 << 20).await.map_err(|why| why.to_string()) })
    };

    // A path not absolute: in its workspace in the sandbox, read on its link.
    let pending = read(&thread, "shots/home.txt", false);
    let order = conn.until("the read, on the sandbox's link", file_read_of).await;
    assert_eq!(order.path, format!("{SANDBOX_WORK}/shots/home.txt"));
    assert_eq!(order.thread.as_ref(), Some(&thread));
    assert!(order.unrestricted && order.within.contains(&SANDBOX_WORK.to_owned()), "{order:?}");
    assert!(order.allowed_threads.is_some(), "an agent's read is walled: {order:?}");
    conn.send(&piece_for(&order, b"home", None)).await;
    assert_eq!(pending.await.unwrap().unwrap(), ("home.txt".to_owned(), b"home".to_vec()));
    nothing_read_on(&mut mac).await;

    // An absolute path stays as it is, still on the link.
    let pending = read(&thread, "/tmp/out/report.txt", false);
    let order = conn.until("the absolute read", file_read_of).await;
    assert_eq!(order.path, "/tmp/out/report.txt");
    conn.send(&piece_for(&order, b"report", None)).await;
    assert_eq!(pending.await.unwrap().unwrap().1, b"report");

    // Held to its own folder (a contact's conversation): restricted, its
    // workspace alone; a path climbing out refused before anything is asked.
    let pending = read(&thread, "a.txt", true);
    let order = conn.until("the restricted read", file_read_of).await;
    assert!(!order.unrestricted, "{order:?}");
    assert_eq!(order.within, vec![SANDBOX_WORK.to_owned()]);
    assert_eq!(order.path, format!("{SANDBOX_WORK}/a.txt"));
    conn.send(&piece_for(&order, b"", Some("a.txt is outside the folders this may read"))).await;
    assert!(pending.await.unwrap().unwrap_err().contains("outside the folders"));
    for own_only in [true, false] {
        let why = read(&thread, "../../etc/passwd", own_only).await.unwrap().unwrap_err();
        assert!(why.contains("climb"), "{why}");
    }

    // `wiki_asset_upload(path)` from the thread, end to end: the bytes
    // come from its sandbox, kept as its project's wiki picture.
    let uploading = {
        let socket = s.hub.config.socket.clone();
        let token = s.hub.tokens.for_thread(&thread, pill_hub::Clock::now(s.clock.as_ref())).unwrap();
        tokio::task::spawn_blocking(move || {
            let mut client = Client::connect(&socket, json!({ "kind": "thread", "token": token }));
            wait_token_good(&mut client);
            client.cmd("wiki.asset_upload", json!({ "path": "shots/mark.svg", "alt": "The mark" }))
        })
    };
    let order = conn.until("the picture, read on the sandbox's link", file_read_of).await;
    assert_eq!(order.path, format!("{SANDBOX_WORK}/shots/mark.svg"));
    conn.send(&piece_for(&order, MARK_SVG, None)).await;
    let kept = uploading.await.unwrap().expect("kept from its sandbox");
    assert_eq!(kept["output"]["kind"], "wiki_asset", "{kept}");
    assert_eq!(kept["output"]["media_type"], "image/svg+xml", "{kept}");
    nothing_read_on(&mut mac).await;

    // A member's read of the thread's file: on its link first, a piece
    // past the first there too; a file not there, then on the Mac.
    let wanted = |path: &str, offset: u64| pill_proto::client::Wanted::File { node: None, place: None, project: None, path: path.into(), offset, length: Some(4), thread: Some(thread.clone()) };
    let (got, order) = tokio::join!(files.read(&record, wanted("shots/home.txt", 0)), async {
        let order = conn.until("the member's read", file_read_of).await;
        conn.send(&piece_for(&order, b"home", None)).await;
        order
    });
    assert_eq!(order.path, format!("{SANDBOX_WORK}/shots/home.txt"));
    let pill_sync::Read::Piece(piece) = got.unwrap() else { panic!("not a piece") };
    assert_eq!((piece.error.as_deref(), piece.node.as_ref()), (None, Some(&link)));
    let (got, order) = tokio::join!(files.read(&record, wanted("shots/home.txt", 4)), async {
        let order = conn.until("the member's later piece", file_read_of).await;
        conn.send(&piece_for(&order, b"", None)).await;
        order
    });
    assert_eq!(order.offset, 4);
    assert!(got.is_ok(), "{got:?}");
    let (got, (missed, found)) = tokio::join!(files.read(&record, wanted("/Users/me/plan.txt", 0)), async {
        let missed = conn.until("the member's read of a Mac path", file_read_of).await;
        conn.send(&piece_for(&missed, b"", Some("no such file"))).await;
        let found = mac.until("then on the Mac", file_read_of).await;
        mac.send(&piece_for(&found, b"plan", None)).await;
        (missed, found)
    });
    assert_eq!((missed.path.as_str(), found.path.as_str()), ("/Users/me/plan.txt", "/Users/me/plan.txt"));
    let pill_sync::Read::Piece(piece) = got.unwrap() else { panic!("not a piece") };
    assert_eq!(piece.node.as_ref(), Some(&mac_id));

    // The link is no machine an agent may name.
    let why = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.read_from_node", json!({ "node": link, "path": "/etc/hostname" })).await.unwrap_err();
    assert!(why.contains("no machine is paired"), "{why}");

    // A helper with no machine of its own reads on the Mac until bound
    // over the sandbox's link; then on that link alone.
    let helper = ThreadId::parse(&s.member.created("thread.create", json!({ "project": project, "title": "Crop the shots", "harness": "a-harness" }))).unwrap();
    assert!(s.member.thread(helper.as_str()).0["node"].is_null());
    let pending = read(&helper, "/tmp/crop.txt", false);
    let order = mac.until("the unbound helper's read, on the Mac", file_read_of).await;
    mac.send(&piece_for(&order, b"mac", None)).await;
    assert_eq!(pending.await.unwrap().unwrap().1, b"mac");
    links.bind_helper(&helper, &link);
    assert_eq!(links.thread_link(&helper).map(|sb| sb.link), Some(link.clone()), "found by its bound link alone");
    let pending = read(&helper, "crop.txt", false);
    let order = conn.until("the helper's read, on its parent's link", file_read_of).await;
    assert_eq!((order.path.clone(), order.thread.clone()), (format!("{SANDBOX_WORK}/crop.txt"), Some(helper.clone())));
    conn.send(&piece_for(&order, b"crop", None)).await;
    assert_eq!(pending.await.unwrap().unwrap().1, b"crop");
    nothing_read_on(&mut mac).await;

    // Its link away: the thread's and its helper's reads fail closed,
    // never sent to the Mac connected beside it.
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none() && !s.hub.nodes.outbox().connected(&link)).await;
    for who in [&thread, &helper] {
        let why = read(who, "shots/home.txt", false).await.unwrap().unwrap_err();
        assert!(why.contains(pill_hub::files::SANDBOX_AWAY), "{why}");
    }
    nothing_read_on(&mut mac).await;
}

/// Any file order a machine is sent: a read, a version asked, a stage, a
/// commit or a stage dropped.
fn file_order_of(frame: &HubFrame) -> Option<String> {
    match frame {
        HubFrame::ReadFile(order) => Some(format!("read {}", order.path)),
        HubFrame::FileStat(order) => Some(format!("stat {}", order.args.path)),
        HubFrame::FileStage(order) => Some(format!("stage {}", order.id)),
        HubFrame::FileCommit(order) => Some(format!("commit {}", order.args.path)),
        HubFrame::FileAbortStages(order) => Some(format!("abort {}", order.id)),
        _ => None,
    }
}

/// A thread in a cloud sandbox saves nothing while its sandbox is not
/// there to save into, by any of the four saves (`deliverable_save`,
/// `attachment_save`, `files_save_from_node`, `wiki_asset_save`): before its sandbox is made,
/// refused as one not running (and none is made for it); once made and
/// its link dropped, refused as one not connected. Refused at once, before
/// anything of the file is read: no file order sent anywhere, never to the
/// owner's Mac connected beside it in the sandbox's stead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_thread_saves_nothing_while_its_sandbox_is_gone_or_away() {
    use pill_hub::file_save::{SANDBOX_AWAY, SANDBOX_GONE};
    let mut s = setup("sandbox-save-away", true).await;
    let mac_id: NodeId = IdGen::new().id(8);
    let mac_key = "the-macs-key";
    s.member.done("node.pair", json!({ "id": mac_id, "name": "MacBook", "public_key": pill_hub::keys::digest(mac_key) }));
    let (mut mac, _) = common::StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), mac_id.as_str(), mac_key).await;
    wait_for("the Mac, connected", || s.hub.nodes.outbox().connected(&mac_id)).await;

    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let thread = s.member.created("thread.create", json!({ "project": project, "title": "Shots", "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    // A kept file carried into its project, and that file's deliverable.
    let stores = pill_hub::attachments::Stores::under(&s.hub.config.data);
    let kept = pill_hub::attachments::keep_upload(&stores, &[7u8; 4096], Some("take.bin"), Some("application/octet-stream"), now_ms()).unwrap().id;
    pill_hub::attachments::carry(&stores.uploads, &kept, &project.parse().unwrap());
    let made = s.member.done("deliverable.register", json!({ "project": project, "name": "take.bin", "media_type": "application/octet-stream", "source": { "kind": "artifact", "attachment": kept } }));
    let deliverable = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();

    let picture = pill_hub::pictures::base64_encode(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>");
    let made = s.member.done("wiki.asset_upload", json!({ "project": project, "data_base64": picture, "filename": "logo.svg" }));
    let logo = made["output"]["id"].as_str().unwrap().to_owned();

    async fn refused_by_every_save(hub: &Hub, thread: &ThreadId, saves: [(&str, serde_json::Value); 4], said: &str) {
        for (tool, args) in saves {
            let (_, why) = Box::pin(hub.tools.call_as_thread(thread, &format!("save-away-{tool}-{}", now_ms()), tool, args)).await;
            let why = why.unwrap_or_else(|| panic!("{tool}: saved"));
            assert!(why.contains(said), "{tool}: {why}");
        }
    }
    let saves = || {
        [
            ("deliverable_save", json!({ "deliverable": deliverable, "to": "take.bin" })),
            ("attachment_save", json!({ "attachment": kept, "to": "take.bin" })),
            ("files_save_from_node", json!({ "node": mac_id, "path": "/Users/me/take.bin", "to": "take.bin" })),
            ("wiki_asset_save", json!({ "asset": logo, "to": "logo.svg" })),
        ]
    };

    // Not made yet: refused as not running, and none made for it.
    refused_by_every_save(&s.hub, &thread, saves(), SANDBOX_GONE).await;
    assert!(s.hub.sandbox_links.binding(&thread).is_none(), "a save makes no sandbox");
    assert!(tokio::time::timeout(Duration::from_millis(300), s.sandboxd.next()).await.is_err(), "a save dials no sandbox");

    // Made, its link then dropped: refused as not connected.
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let conn = s.sandboxd.next().await;
    let link = made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none() && !s.hub.nodes.outbox().connected(&link)).await;
    assert!(links.thread_link(&thread).is_some(), "its sandbox still there, its link away");
    refused_by_every_save(&s.hub, &thread, saves(), SANDBOX_AWAY).await;
    assert!(tokio::time::timeout(Duration::from_millis(400), mac.until("no file order on the Mac", file_order_of)).await.is_err(), "the Mac was sent a file order");
}

/// `files_send_to_node` (itm_01MB3CDF9ET4J81MNCSFQ5TBX0): a thread in a
/// cloud sandbox sends a file of its workspace to the owner's Mac, with no
/// ask: read over its sandbox's link alone, a piece of at most 1 MiB at a
/// time, staged and committed on the Mac under what an agent may write
/// there, the thread answered with none of its bytes. Another sandbox's
/// link is no machine to send to, a key of the sandbox's is never read, and
/// with its sandbox away nothing is read on the Mac in its stead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_thread_sends_a_file_of_its_workspace_to_the_owners_mac() {
    use pill_proto::node_files::{FileCommitOutcome, FileStageReply, FileStatReply, FileVersion, STAGE_CHUNK_MOST};
    use pill_proto::wire::{FileCommitResult, FileStageResult, FileStatResult, WriteAuthority, FILES_AGENT_WRITES_FEATURE, FILE_WRITE_FEATURE};
    const THERE: &str = "/Volumes/ExternalSSD/build/app.zip";
    let mut s = setup("sandbox-send", true).await;
    let address = format!("ws://{}", s.hub.node_address());
    let mac_id: NodeId = IdGen::new().id(7);
    s.member.done("node.pair", json!({ "id": mac_id, "name": "MacBook", "public_key": pill_hub::keys::digest("the-macs-key") }));
    let mut mac = match common::StandIn::hello_full(&address, mac_id.as_str(), "the-macs-key", None, false, &["durable_steer", FILE_WRITE_FEATURE, FILES_AGENT_WRITES_FEATURE]).await {
        common::Greeted::Welcomed(node, _) => node,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let box_id: NodeId = IdGen::new().id(8);
    s.member.done("node.pair", json!({ "id": box_id, "name": "Boat box", "public_key": pill_hub::keys::digest("the-boxs-key") }));
    let _boxed = common::StandIn::welcomed_in_sandbox(&address, box_id.as_str(), "the-boxs-key", &["durable_steer", FILE_WRITE_FEATURE, FILES_AGENT_WRITES_FEATURE], "boat").await;
    wait_for("the Mac and the box, connected", || s.hub.nodes.outbox().connected(&mac_id) && s.hub.nodes.outbox().connected(&box_id)).await;

    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let thread = s.member.created("thread.create", json!({ "project": project, "title": "Build", "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    let link = made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();
    let call = |args: serde_json::Value| {
        let (way, thread) = (s.hub.way.clone(), thread.clone());
        tokio::spawn(async move { pill_hub::file_write::call(&way, &thread, "files_send_to_node", &args).await })
    };

    // Over 1 MiB, no text: two chunks, each read over its link.
    let whole: Vec<u8> = (0..(1usize << 20) + 4_321).map(|n| ((n * 7 + 3) % 256) as u8).collect();
    let pending = call(json!({ "node": "MacBook", "from": "dist/app.zip", "path": THERE }));
    let reads = async {
        loop {
            let order = conn.until("a read over the sandbox's link", |f| if let HubFrame::ReadFile(order) = f { Some(order.clone()) } else { None }).await;
            assert_eq!(order.path, format!("{SANDBOX_WORK}/dist/app.zip"));
            assert!(order.length.unwrap() <= STAGE_CHUNK_MOST);
            let from = order.offset as usize;
            let to = (from + order.length.unwrap() as usize).min(whole.len());
            let piece = pill_proto::wire::FilePiece {
                id: order.id.clone(),
                path: order.path.clone(),
                offset: order.offset,
                size: whole.len() as u64,
                length: (to - from) as u64,
                base64: Some(pill_hub::pictures::base64_encode(&whole[from..to])),
                ..Default::default()
            };
            conn.send(&NodeFrame::FilePiece(piece)).await;
        }
    };
    let agent = WriteAuthority::agent(vec![thread.to_string()]);
    let writes = async {
        let mut staged: Vec<u8> = Vec::new();
        let mut stages = 0;
        loop {
            match mac.until("an order on the Mac", |f| file_order_of(f).map(|_| f.clone())).await {
                HubFrame::FileStat(order) => {
                    assert_eq!((order.args.path.as_str(), &order.authority), (THERE, &agent));
                    mac.send(&NodeFrame::FileStatResult(FileStatResult { id: order.id, reply: Some(FileStatReply { path: order.args.path, version: FileVersion::absent(), writable: true, media_type: None, lease_epoch: None }), error: None })).await;
                }
                HubFrame::FileStage(order) => {
                    stages += 1;
                    staged.extend(pill_hub::pictures::base64_decode(&order.args.base64).unwrap());
                    mac.send(&NodeFrame::FileStageResult(FileStageResult { id: order.id, reply: Some(FileStageReply { token: "d".repeat(32), received: staged.len() as u64, sha256: order.args.sha256 }), error: None })).await;
                }
                HubFrame::FileCommit(order) => {
                    assert_eq!((&order.authority, order.args.without_snapshot), (&agent, false));
                    let new_version = FileVersion { sha256: pill_proto::sha256_hex(&staged), size: staged.len() as u64, mtime_ns: 1, exists: true };
                    mac.send(&NodeFrame::FileCommitResult(FileCommitResult { id: order.id, outcome: Some(FileCommitOutcome::Committed { new_version, snapshot_id: None, lease_epoch: order.lease_epoch }), error: None })).await;
                    break (staged, stages);
                }
                other => panic!("the Mac was asked {other:?}"),
            }
        }
    };
    let (staged, stages) = tokio::select! { () = reads => unreachable!("it reads on"), done = writes => done };
    let (content, error) = pending.await.unwrap();
    assert_eq!(error, None);
    assert_eq!((staged == whole, stages), (true, 2), "the very bytes, two chunks of at most 1 MiB");
    let said: serde_json::Value = serde_json::from_str(&content).unwrap();
    assert_eq!((&said["node"], &said["path"], &said["bytes"], &said["sha256"], &said["created"]), (&json!(mac_id), &json!(THERE), &json!(whole.len()), &json!(pill_proto::sha256_hex(&whole)), &json!(true)), "{said}");
    assert_eq!(said["source"], json!({ "kind": "workspace", "path": format!("{SANDBOX_WORK}/dist/app.zip") }));
    assert!(content.len() < 1_024, "none of its bytes: {} B", content.len());

    // A sandbox's link is no machine to send to; a key is never read.
    let (_, error) = call(json!({ "node": "Boat box", "from": "dist/app.zip", "path": THERE })).await.unwrap();
    assert!(error.as_ref().is_some_and(|why| why.contains("Boat box is a cloud sandbox")), "{error:?}");
    let (_, error) = call(json!({ "node": "MacBook", "from": "~/.aws/credentials", "path": THERE })).await.unwrap();
    assert!(error.as_ref().is_some_and(|why| why.contains("is never read")), "{error:?}");

    // Its link away: said so, and nothing read on the Mac in its stead.
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none() && !s.hub.nodes.outbox().connected(&link)).await;
    let (_, error) = call(json!({ "node": "MacBook", "from": "dist/app.zip", "path": THERE })).await.unwrap();
    assert!(error.as_ref().is_some_and(|why| why.contains(pill_hub::files::SANDBOX_AWAY)), "{error:?}");
    assert!(tokio::time::timeout(Duration::from_millis(400), mac.until("no file order on the Mac", file_order_of)).await.is_err(), "the Mac was sent a file order");
}

/// The piece of `whole` that `order` asks for, as a node reads it: the
/// bytes from its offset, at most its length, and the file's whole size.
fn piece_of(order: &pill_proto::wire::ReadFile, whole: &[u8]) -> NodeFrame {
    let start = (order.offset as usize).min(whole.len());
    let end = order.length.map_or(whole.len(), |length| (start + length as usize).min(whole.len()));
    let bytes = &whole[start..end];
    NodeFrame::FilePiece(pill_proto::wire::FilePiece {
        id: order.id.clone(),
        path: order.path.clone(),
        offset: order.offset,
        size: whole.len() as u64,
        text: Some(String::from_utf8_lossy(bytes).into_owned()),
        length: bytes.len() as u64,
        ..pill_proto::wire::FilePiece::default()
    })
}

/// What the hub's clients' address answers a plain `GET path`: its head
/// (lower case) and its body's bytes.
fn http_get(address: std::net::SocketAddr, path: &str) -> (String, Vec<u8>) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5)).expect("the clients' address");
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    stream.write_all(format!("GET {path} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\nconnection: close\r\n\r\n").as_bytes()).unwrap();
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a head");
    (String::from_utf8_lossy(&all[..end]).to_ascii_lowercase(), all[end + 4..].to_vec())
}

/// `itm_01MA5F0FZ4KDJ55TDA36Y7P7XK` (Step 4): a member's client reads a
/// cloud sandbox thread's file as every client does, naming the machine
/// that answered its first piece (`node: piece.node`, the sandbox's link)
/// with every later one: each piece is read on the link, the same file in
/// its workspace, and a stream ticket's later pieces too. The link is
/// named only for its own thread's file: never a folder's, nor another
/// thread's. A file on neither the link nor the Mac says "the thread's
/// sandbox", never the link's raw id. The link away, a piece naming it,
/// or one the hub kept on it, fails as the sandbox being away, never read
/// on the Mac instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_reads_a_sandbox_threads_file_piece_by_piece_on_its_link_as_clients_do() {
    let m = setup_many_with("sandbox-thread-file-pieces", &[("Mock Cloud", CLOUD)], |config| config.clients = Some("127.0.0.1:0".into())).await;
    let Many { hub, member, mut provs, .. } = m;
    let mut member = member;
    let mut prov = provs.remove(0);
    let address = hub.clients.as_ref().expect("listening for clients").address();
    let mac_id: NodeId = IdGen::new().id(7);
    let mac_key = "the-macs-key";
    member.done("node.pair", json!({ "id": mac_id, "name": "MacBook", "public_key": pill_hub::keys::digest(mac_key) }));
    let (mut mac, _) = common::StandIn::welcomed(&format!("ws://{}", hub.node_address()), mac_id.as_str(), mac_key).await;
    wait_for("the Mac, connected", || hub.nodes.outbox().connected(&mac_id)).await;

    let project = member.created("project.create", json!({ "name": "Site" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Shots", "harness": "a-harness" }));
    member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", prov.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let other = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Elsewhere", "harness": "a-harness" }))).unwrap();
    let links = hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), prov.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = prov.sandboxd.next().await;
    let link = made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();

    let files = hub.way.files().expect("the hub reads files").clone();
    let record = hub.record.clone();
    let body: Vec<u8> = (0..5_000).map(|i| b'a' + (i % 26) as u8).collect();
    let wanted = |who: &ThreadId, node: Option<NodeId>, path: &str, offset: u64| pill_proto::client::Wanted::File { node, place: None, project: None, path: path.into(), offset, length: Some(1_000), thread: Some(who.clone()) };

    // Piece 1 names no machine; piece 2 names the one that answered (the
    // link), as clients do: both on the link, the same file there.
    let (got, first) = tokio::join!(files.read(&record, wanted(&thread, None, "shots/big.txt", 0)), async {
        let order = conn.until("piece 1, on the link", file_read_of).await;
        conn.send(&piece_of(&order, &body)).await;
        order
    });
    let pill_sync::Read::Piece(piece) = got.unwrap() else { panic!("not a piece") };
    assert_eq!((piece.error.as_deref(), piece.node.as_ref()), (None, Some(&link)));
    let (got, second) = tokio::join!(files.read(&record, wanted(&thread, piece.node.clone(), "shots/big.txt", 1_000)), async {
        let order = conn.until("piece 2, naming the link", file_read_of).await;
        conn.send(&piece_of(&order, &body)).await;
        order
    });
    let pill_sync::Read::Piece(piece) = got.expect("piece 2 read on the link") else { panic!("not a piece") };
    assert_eq!((first.path.as_str(), second.path.as_str()), (format!("{SANDBOX_WORK}/shots/big.txt").as_str(), first.path.as_str()), "the same file");
    assert_eq!((second.offset, piece.node.as_ref(), piece.text.as_deref().map(str::as_bytes)), (1_000, Some(&link), Some(&body[1_000..2_000])));
    nothing_read_on(&mut mac).await;

    // The link named for another thread's file, or for a folder: no
    // machine of the owner's, refused before anything is asked.
    let why = files.read(&record, wanted(&other, Some(link.clone()), "shots/big.txt", 0)).await.unwrap_err();
    assert!(why.contains("isn't paired any more"), "{why}");
    let folder = pill_proto::client::Wanted::Folder { node: Some(link.clone()), place: None, project: None, path: SANDBOX_WORK.into(), after: None, limit: None };
    let why = files.read(&record, folder).await.unwrap_err();
    assert!(why.contains("isn't paired any more"), "{why}");

    // On neither the link nor the Mac: the miss on the link is the
    // thread's sandbox's, never its raw id.
    let (got, ()) = tokio::join!(files.read(&record, wanted(&thread, None, "/srv/nowhere.txt", 0)), async {
        let order = conn.until("the miss on the link", file_read_of).await;
        conn.send(&piece_for(&order, b"", Some("no such file"))).await;
        let order = mac.until("then on the Mac", file_read_of).await;
        mac.send(&piece_for(&order, b"", Some("no such file"))).await;
    });
    let why = got.unwrap_err();
    assert!(why.contains("the thread's sandbox: no such file") && !why.contains(link.as_str()), "{why}");

    // A stream ticket for the thread's file: its first byte read on the
    // link, its content read there too, piece by piece.
    let minting = tokio::task::spawn_blocking({
        let thread = thread.clone();
        move || {
            let got = member.try_get("read", json!({ "name": "files.stream_ticket", "args": { "target": { "kind": "node", "thread": thread, "path": "shots/big.txt" } } }));
            (member, got)
        }
    });
    let order = conn.until("the ticket's first byte, on the link", file_read_of).await;
    assert_eq!(order.path, format!("{SANDBOX_WORK}/shots/big.txt"));
    conn.send(&piece_of(&order, &body)).await;
    let (back, minted) = minting.await.unwrap();
    member = back;
    let minted = minted.expect("a ticket");
    assert_eq!(minted["size"].as_u64(), Some(body.len() as u64), "{minted}");
    let path = minted["url_path"].as_str().unwrap().to_owned();
    let getting = tokio::task::spawn_blocking(move || http_get(address, &path));
    let answering = async {
        let mut asked = Vec::new();
        while let Ok(order) = tokio::time::timeout(Duration::from_millis(1_500), conn.until("the stream's pieces, on the link", file_read_of)).await {
            asked.push(order.path.clone());
            conn.send(&piece_of(&order, &body)).await;
            if order.offset + order.length.unwrap_or(0) >= body.len() as u64 {
                break;
            }
        }
        asked
    };
    let ((head, got), asked) = tokio::join!(async { getting.await.unwrap() }, answering);
    assert!(head.starts_with("http/1.1 200 "), "{head}");
    assert!(got == body, "byte for byte");
    assert!(!asked.is_empty() && asked.iter().all(|p| p == &format!("{SANDBOX_WORK}/shots/big.txt")), "{asked:?}");
    nothing_read_on(&mut mac).await;

    // The link away: a piece naming it, and one the hub kept on it, fail
    // as the sandbox being away; nothing is asked of the Mac.
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none() && !hub.nodes.outbox().connected(&link)).await;
    let why = files.read(&record, wanted(&thread, Some(link.clone()), "shots/big.txt", 2_000)).await.unwrap_err();
    assert!(why.contains(pill_hub::files::SANDBOX_AWAY), "named: {why}");
    let why = files.read(&record, wanted(&thread, None, "shots/big.txt", 2_000)).await.unwrap_err();
    assert!(why.contains(pill_hub::files::SANDBOX_AWAY), "kept: {why}");
    nothing_read_on(&mut mac).await;
    drop(member);
}

/// `itm_01MA6NHMW4D34VAEW7V61W536C`: a thread in a cloud sandbox reads
/// its own files with `files_*` naming no machine, or its sandbox's link
/// by the id a read answered with: on that link, never the owner's Mac
/// beside it, which it still reads by name; another thread naming none
/// still reads the Mac, and never the link by its id. `deliverable_register`
/// of a file there (a `node` source naming the link) reads it there and
/// registers the hub's kept copy, never the link. A member's own place,
/// named, is read there. Once its sandbox is away, or its binding gone, or
/// none was ever made for a thread set to run in one: every read of its
/// files (its own, an agent's naming none, a member's, a stale link named)
/// fails as away, never read on the Mac; a reveal says the sandbox shows
/// no files, never a link's raw id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_threads_own_files_are_read_there_unnamed_kept_when_registered_and_away_without_it() {
    let mut s = setup("sandbox-thread-own-files", true).await;
    let mac_id: NodeId = IdGen::new().id(7);
    let mac_key = "the-macs-key";
    s.member.done("node.pair", json!({ "id": mac_id, "name": "MacBook", "public_key": pill_hub::keys::digest(mac_key) }));
    let (mut mac, _) = common::StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), mac_id.as_str(), mac_key).await;
    wait_for("the Mac, connected", || s.hub.nodes.outbox().connected(&mac_id)).await;

    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let thread = s.member.created("thread.create", json!({ "project": project, "title": "Shots", "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let other = ThreadId::parse(&s.member.created("thread.create", json!({ "project": project, "title": "Elsewhere", "harness": "a-harness" }))).unwrap();
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    let link = made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();

    let files = s.hub.way.files().expect("the hub reads files").clone();
    let record = s.hub.record.clone();
    let way = s.hub.way.clone();
    let agent = |who: &ThreadId, tool: &'static str, args: serde_json::Value| {
        let (files, record, way, who) = (files.clone(), record.clone(), way.clone(), who.clone());
        tokio::spawn(async move { files.agent_read(&record, Some(&way), &pill_proto::Actor::Thread { thread: who }, tool, args).await })
    };
    let notes = format!("{SANDBOX_WORK}/notes.txt");

    // Naming no machine: read in its own sandbox, over its link, and the
    // answer names that link; named by it, the same.
    for named in [None, Some(link.clone())] {
        let mut args = json!({ "path": notes });
        if let Some(link) = &named {
            args["node"] = json!(link);
        }
        let pending = agent(&thread, "files.read_from_node", args);
        let order = conn.until("the agent's read, in its sandbox", file_read_of).await;
        assert_eq!(order.path, notes);
        conn.send(&piece_for(&order, b"notes", None)).await;
        let got = pending.await.unwrap().expect("read in its sandbox");
        assert_eq!((got["node"].clone(), got["piece"]["text"].clone()), (json!(link), json!("notes")), "{named:?}: {got}");
    }
    nothing_read_on(&mut mac).await;
    // The Mac, named, is still read.
    let pending = agent(&thread, "files.read_from_node", json!({ "node": "MacBook", "path": "/Users/me/plan.txt" }));
    let order = mac.until("the Mac, named", file_read_of).await;
    mac.send(&piece_for(&order, b"plan", None)).await;
    assert_eq!(pending.await.unwrap().expect("read on the Mac")["node"], json!(mac_id));
    // Another thread naming none reads the Mac; naming the link, nothing.
    let pending = agent(&other, "files.read_from_node", json!({ "path": "/Users/me/plan.txt" }));
    let order = mac.until("another thread's read, on the Mac", file_read_of).await;
    mac.send(&piece_for(&order, b"plan", None)).await;
    assert_eq!(pending.await.unwrap().expect("read on the Mac")["node"], json!(mac_id));
    let why = agent(&other, "files.read_from_node", json!({ "node": link, "path": notes })).await.unwrap().unwrap_err();
    assert!(why.contains("no machine is paired"), "{why}");

    // A write or an edit naming no machine, or its own link, means its own
    // sandbox too: refused, told where to write, never with the link's raw
    // id, and never made on the Mac it did not name.
    for node in [None, Some(link.clone())] {
        for (tool, mut args) in [
            ("files_write_on_node", json!({ "path": "/Users/me/plan.txt", "content": "x" })),
            ("files_edit_on_node", json!({ "path": "/Users/me/plan.txt", "old_text": "plan", "new_text": "x" })),
        ] {
            if let Some(link) = &node {
                args["node"] = json!(link);
            }
            let (_, error) = pill_hub::file_write::call(&way, &thread, tool, &args).await;
            let error = error.expect("refused");
            assert!(error.contains("never written through files_*") && !error.contains(link.as_str()), "{tool}: {error}");
        }
    }
    let until = tokio::time::Instant::now() + Duration::from_millis(300);
    while let Ok(frame) = mac.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
        assert!(!matches!(frame, HubFrame::FileStat(_) | HubFrame::FileStage(_) | HubFrame::FileCommit(_) | HubFrame::FileEdit(_)), "the Mac was asked {frame:?}");
    }

    // `deliverable_register` of a file in its sandbox, named as the
    // link's: read there and kept by the hub, never the link registered.
    let report = format!("{SANDBOX_WORK}/out/report.txt");
    let args = json!({ "name": "Report", "media_type": "text/plain", "source": { "kind": "node", "node": link, "path": report } });
    let ((said, error), order) = tokio::join!(s.hub.tools.call_as_thread(&thread, "register-report", "deliverable_register", args), async {
        let order = conn.until("the registered file, read in its sandbox", file_read_of).await;
        conn.send(&piece_for(&order, b"the report", None)).await;
        order
    });
    assert!(error.is_none(), "{error:?} {said}");
    assert_eq!((order.path.as_str(), order.thread.as_ref()), (report.as_str(), Some(&thread)));
    let registered = record.read(|store| store.all::<pill_proto::Deliverable>()).await.unwrap();
    let registered = registered.into_iter().find(|d| d.name == "Report").expect("registered");
    assert!(matches!(registered.source, pill_proto::DeliverableSource::Artifact { .. }), "the hub's kept file: {:?}", registered.source);
    assert_eq!(registered.project.as_ref().map(|p| p.as_str()), Some(project.as_str()));
    nothing_read_on(&mut mac).await;

    // A member's read naming the Mac's place: read there, as asked.
    let mac_place = record.read({
        let mac_id = mac_id.clone();
        move |store| Ok(store.all::<pill_proto::Place>()?.into_iter().find(|p| p.node.as_ref() == Some(&mac_id)).map(|p| p.id))
    });
    let mac_place = mac_place.await.unwrap().expect("the Mac's own place");
    let wanted = |node: Option<NodeId>, place: Option<pill_proto::PlaceId>, path: &str, offset: u64| pill_proto::client::Wanted::File { node, place, project: None, path: path.into(), offset, length: Some(4), thread: Some(thread.clone()) };
    let (got, order) = tokio::join!(files.read(&record, wanted(None, Some(mac_place.clone()), "/Users/me/plan.txt", 0)), async {
        let order = mac.until("the member's read at the Mac's place", file_read_of).await;
        mac.send(&piece_for(&order, b"plan", None)).await;
        order
    });
    assert_eq!(order.path, "/Users/me/plan.txt");
    let pill_sync::Read::Piece(piece) = got.unwrap() else { panic!("not a piece") };
    assert_eq!(piece.node.as_ref(), Some(&mac_id));
    // A reveal of its file: a sandbox shows none, said so.
    let why = files.agent_read(&record, Some(&way), &pill_proto::Actor::Hub, "files.reveal", json!({ "path": "shots/home.txt", "thread": thread })).await.unwrap_err();
    assert_eq!(why, pill_hub::files::SANDBOX_NOT_SHOWN);

    // Its link away: its own, an agent's naming none (a read, a listing)
    // and a member's reads all fail as away; nothing is kept for a
    // registration; the Mac is never asked.
    drop(conn);
    wait_for("the dropped link to be seen", || links.live(&thread).is_none() && !s.hub.nodes.outbox().connected(&link)).await;
    let away = |why: String| assert!(why.contains(pill_hub::files::SANDBOX_AWAY), "{why}");
    away(agent(&thread, "files.read_from_node", json!({ "path": notes })).await.unwrap().unwrap_err());
    away(agent(&thread, "files.list_on_node", json!({ "path": SANDBOX_WORK })).await.unwrap().unwrap_err());
    away(files.read(&record, wanted(None, None, "shots/home.txt", 0)).await.unwrap_err());
    let args = json!({ "name": "Report again", "media_type": "text/plain", "source": { "kind": "node", "node": link, "path": report } });
    let (_, error) = s.hub.tools.call_as_thread(&thread, "register-again", "deliverable_register", args).await;
    assert!(error.as_deref().is_some_and(|e| e.contains("cloud sandbox is not connected")), "{error:?}");
    nothing_read_on(&mut mac).await;

    // Its binding gone, a member's read naming the old link, or none, and
    // its own read: away, never "not paired", never the Mac.
    let mut b = links.binding(&thread).unwrap();
    b.state = BindingState::Expired;
    links.put_binding_for_tests(&b).unwrap();
    assert!(links.thread_link(&thread).is_none(), "no sandbox to reach");
    away(files.read(&record, wanted(Some(link.clone()), None, "shots/home.txt", 4)).await.unwrap_err());
    away(files.read(&record, wanted(None, None, "shots/home.txt", 0)).await.unwrap_err());
    away(files.thread_file(&record, &thread, "shots/home.txt", false, 8 << 20).await.unwrap_err().to_string());
    away(agent(&thread, "files.read_from_node", json!({ "path": notes })).await.unwrap().unwrap_err());
    // One set to run in a sandbox, none ever made for it: the same.
    let fresh = ThreadId::parse(&s.member.created("thread.create", json!({ "project": project, "title": "Not yet", "harness": "a-harness" }))).unwrap();
    s.member.done("thread.set_target", json!({ "thread": fresh, "target": format!("sandbox:{}", s.provider.id) }));
    away(files.thread_file(&record, &fresh, "/tmp/x.txt", false, 8 << 20).await.unwrap_err().to_string());
    nothing_read_on(&mut mac).await;
    // Another thread's own read still goes to the Mac.
    let pending = agent(&other, "files.read_from_node", json!({ "path": "/Users/me/plan.txt" }));
    let order = mac.until("another thread's read, still on the Mac", file_read_of).await;
    mac.send(&piece_for(&order, b"plan", None)).await;
    assert_eq!(pending.await.unwrap().expect("read on the Mac")["node"], json!(mac_id));
}

/// The owner's Mac, paired and connected: its id and its stand-in.
async fn paired_mac(s: &mut Setup) -> (NodeId, common::StandIn) {
    let mac_id: NodeId = IdGen::new().id(7);
    let mac_key = "the-macs-key";
    s.member.done("node.pair", json!({ "id": mac_id, "name": "MacBook", "public_key": pill_hub::keys::digest(mac_key) }));
    let (mac, _) = common::StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), mac_id.as_str(), mac_key).await;
    wait_for("the Mac, connected", || s.hub.nodes.outbox().connected(&mac_id)).await;
    (mac_id, mac)
}

/// `itm_01MA6NHMW4D34VAEW7V61W536C` Step 4 (Review 1 P1-1): a thread that
/// ran in a cloud sandbox and moved to the owner's Mac keeps its sandbox
/// (it may come back to it), but runs on the Mac now: its agent's reads
/// naming no machine go to the Mac, whether that sandbox's link is up
/// (`Running`) or it sleeps, never to the sandbox, nor refused as away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_moved_off_its_sandbox_to_the_mac_reads_there_naming_no_machine_its_sandbox_kept() {
    let mut s = setup("sandbox-thread-moved-reads", true).await;
    let (mac_id, mut mac) = paired_mac(&mut s).await;
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let thread = ThreadId::parse(&s.member.created("thread.create", json!({ "project": project, "title": "Moved", "harness": "a-harness", "folder": MAC_REPO }))).unwrap();
    // Its turn runs on the Mac, where it then lives.
    s.member.done("thread.send", json!({ "thread": thread, "text": "First" }));
    turn_on_node(&mut mac, &mut s.member, &thread, 1).await;
    assert_eq!(s.member.thread(thread.as_str()).0["node"], json!(mac_id), "the premise: it runs on the Mac");
    // The sandbox it ran in before, kept (it may come back to it), its
    // link up.
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    let link = made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();
    assert_eq!(links.thread_link(&thread).map(|sb| sb.link), Some(link.clone()), "the premise: its sandbox kept");

    let files = s.hub.way.files().expect("the hub reads files").clone();
    let (record, way) = (s.hub.record.clone(), s.hub.way.clone());
    let agent = |tool: &'static str, args: serde_json::Value| {
        let (files, record, way, who) = (files.clone(), record.clone(), way.clone(), thread.clone());
        tokio::spawn(async move { files.agent_read(&record, Some(&way), &pill_proto::Actor::Thread { thread: who }, tool, args).await })
    };
    for state in [BindingState::Running, BindingState::Sleeping] {
        let mut b = links.binding(&thread).unwrap();
        b.state = state;
        links.put_binding_for_tests(&b).unwrap();
        let pending = agent("files.read_from_node", json!({ "path": "/Users/me/plan.txt" }));
        let order = mac.until("the read, on the Mac", file_read_of).await;
        mac.send(&piece_for(&order, b"plan", None)).await;
        let got = pending.await.unwrap().unwrap_or_else(|why| panic!("{state:?}: {why}"));
        assert_eq!(got["node"], json!(mac_id), "{state:?}: {got}");
        let pending = agent("files.list_on_node", json!({ "path": "/Users/me" }));
        let order = mac
            .until("the listing, on the Mac", |f| match f {
                HubFrame::ListFolder(list) => Some(list.clone()),
                _ => None,
            })
            .await;
        mac.send(&NodeFrame::FolderPage(pill_proto::wire::FolderPage { id: order.id.clone(), path: order.path.clone(), ..pill_proto::wire::FolderPage::default() })).await;
        let got = pending.await.unwrap().unwrap_or_else(|why| panic!("{state:?}: {why}"));
        assert_eq!(got["node"], json!(mac_id), "{state:?}: {got}");
        // Never asked of its sandbox.
        let asked = tokio::time::timeout(Duration::from_millis(300), conn.until("nothing read in the sandbox", file_read_of)).await;
        assert!(asked.is_err(), "{state:?}: its sandbox was asked");
    }
    // Its sandbox's link, named by id, is no machine of the owner's.
    let why = agent("files.read_from_node", json!({ "node": link, "path": "/Users/me/plan.txt" })).await.unwrap().unwrap_err();
    assert!(why.contains("no machine is paired"), "{why}");
}

/// `itm_01MA6NHMW4D34VAEW7V61W536C` Step 4 (Review 1 P2-1, P2-2, Minor 1):
/// a file in a thread's sandbox registered as a deliverable is one
/// deliverable and one kept file, however it is asked again: the same call
/// sent again answers what it did, the sandbox never read again; the same
/// file registered again is the deliverable already there, nothing kept
/// again; the file changed is a new one, said so. A paired machine named
/// is the record's to resolve, never read in the sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_file_registered_again_or_its_call_resent_is_one_deliverable_and_one_kept_file() {
    let mut s = setup("sandbox-register-once", true).await;
    let (_mac_id, mut mac) = paired_mac(&mut s).await;
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let thread = s.member.created("thread.create", json!({ "project": project, "title": "Report", "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    let link = made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();

    let report = format!("{SANDBOX_WORK}/out/report.txt");
    let args = json!({ "name": "Report", "media_type": "text/plain", "source": { "kind": "node", "node": link, "path": report } });
    let tools = s.hub.tools.clone();
    let register = |call: &'static str, args: serde_json::Value| {
        let (tools, thread) = (tools.clone(), thread.clone());
        tokio::spawn(async move { tools.call_as_thread(&thread, call, "deliverable_register", args).await })
    };
    let reports = || {
        let record = s.hub.record.clone();
        async move { record.read(|store| store.all::<pill_proto::Deliverable>()).await.unwrap().into_iter().filter(|d| d.name == "Report").collect::<Vec<_>>() }
    };
    let uploads = pill_hub::attachments::Stores::under(&s.hub.config.data).uploads;
    let kept_of = |bytes: &[u8]| pill_hub::attachments::ids_of_content(&uploads, &pill_proto::sha256_hex(bytes)).len();

    // Registered: read in its sandbox, kept once, said as a copy.
    let pending = register("register-1", args.clone());
    let order = conn.until("the file, read in its sandbox", file_read_of).await;
    assert_eq!(order.path, report);
    conn.send(&piece_for(&order, b"the report", None)).await;
    let (said, error) = pending.await.unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(said.contains("deliverable_commit"), "said to be a copy, updated by a commit: {said}");
    let first = reports().await;
    assert_eq!(first.len(), 1);
    let id = first[0].id.clone();
    assert_eq!(kept_of(b"the report"), 1);
    // Carried into its own project alone: what lets it name the copy.
    let pill_proto::DeliverableSource::Artifact { attachment } = &first[0].source else { panic!("not the hub's kept file: {:?}", first[0].source) };
    assert_eq!(pill_hub::attachments::carried_projects(&uploads, attachment), [project.as_str()]);

    // Another project named: refused by the record, its copy let go of.
    let other = s.member.created("project.create", json!({ "name": "Shop" }));
    let mut elsewhere = args.clone();
    elsewhere["project"] = json!(other);
    let pending = register("register-elsewhere", elsewhere);
    let order = conn.until("the file, read for another project", file_read_of).await;
    conn.send(&piece_for(&order, b"the report, elsewhere", None)).await;
    let (said, error) = pending.await.unwrap();
    assert!(error.as_deref().is_some_and(|error| error.contains(other.as_str())), "{error:?} {said}");
    assert_eq!((reports().await.len(), kept_of(b"the report, elsewhere")), (1, 0), "nothing registered, nothing kept");

    // The same call sent again: what it did, the sandbox never read again.
    let pending = register("register-1", args.clone());
    let asked = tokio::time::timeout(Duration::from_millis(400), conn.until("no second read", file_read_of)).await;
    assert!(asked.is_err(), "the sandbox was read again for a call sent again");
    let (said, error) = pending.await.unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(said.contains(id.as_str()) && said.contains("\"replayed\":true"), "{said}");

    // The same file registered again, by a new call: the one already there.
    let pending = register("register-2", args.clone());
    let order = conn.until("the file, read again", file_read_of).await;
    conn.send(&piece_for(&order, b"the report", None)).await;
    let (said, error) = pending.await.unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(said.contains(id.as_str()), "{said}");
    assert_eq!(reports().await.len(), 1, "no second deliverable");
    assert_eq!(kept_of(b"the report"), 1, "nothing kept again");

    // Changed since: a new deliverable, its own kept copy.
    let pending = register("register-3", args.clone());
    let order = conn.until("the changed file", file_read_of).await;
    conn.send(&piece_for(&order, b"the report, v2", None)).await;
    let (said, error) = pending.await.unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(!said.contains(id.as_str()) && said.contains("deliverable_commit"), "{said}");
    assert_eq!(reports().await.len(), 2);
    assert_eq!((kept_of(b"the report"), kept_of(b"the report, v2")), (1, 1));

    // A paired machine named, by its name: the record's, never the sandbox's.
    let named = json!({ "name": "Plan", "media_type": "text/plain", "source": { "kind": "node", "node": "MacBook", "path": "/Users/me/plan.txt" } });
    let (_, error) = register("register-mac", named).await.unwrap();
    assert!(error.is_some(), "a machine by name is no node id the record knows");
    let asked = tokio::time::timeout(Duration::from_millis(300), conn.until("nothing read in the sandbox", file_read_of)).await;
    assert!(asked.is_err(), "a paired machine named was read in the sandbox");
    nothing_read_on(&mut mac).await;
}

/// `itm_01MA6NHMW4D34VAEW7V61W536C` (delta review P2-1): the same sandbox
/// file registered again with an `outcome` links the deliverable already
/// there, as a machine's file does: an outcome that is not there is refused,
/// one linked already never moves by its source, and nothing is kept again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_file_registered_again_with_an_outcome_is_linked_to_it_and_never_moved_to_another() {
    let mut s = setup("sandbox-register-outcome", true).await;
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let ship = s.member.created("outcome.create", json!({ "project": project, "title": "Ship the site" }));
    let later = s.member.created("outcome.create", json!({ "project": project, "title": "Later" }));
    let thread = s.member.created("thread.create", json!({ "project": project, "title": "Report", "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();

    let uploads = pill_hub::attachments::Stores::under(&s.hub.config.data).uploads;
    let gone: pill_proto::OutcomeId = IdGen::new().id(9);
    let mut id = None;
    // Its name and type left to the hub: neither is asked for again.
    for (call, outcome, refused, linked) in [
        ("plain", None, None, None),
        ("not-there", Some(gone.as_str()), Some(gone.as_str()), None),
        ("linked", Some(ship.as_str()), None, Some(ship.as_str())),
        ("the-same", Some(ship.as_str()), None, Some(ship.as_str())),
        ("another", Some(later.as_str()), Some("already linked"), Some(ship.as_str())),
        ("none-named", None, None, Some(ship.as_str())),
    ] {
        let mut args = json!({ "source": { "kind": "node", "path": format!("{SANDBOX_WORK}/out/report.txt") } });
        if let Some(outcome) = outcome {
            args["outcome"] = json!(outcome);
        }
        let ((said, error), ()) = tokio::join!(s.hub.tools.call_as_thread(&thread, call, "deliverable_register", args), async {
            let order = conn.until("the file, read in its sandbox", file_read_of).await;
            conn.send(&piece_for(&order, b"the report", None)).await;
        });
        match refused {
            Some(why) => assert!(error.as_deref().is_some_and(|error| error.contains(why)), "{call}: {error:?} {said}"),
            None => assert!(error.is_none(), "{call}: {error:?}"),
        }
        let all = s.hub.record.read(|store| store.all::<pill_proto::Deliverable>()).await.unwrap();
        assert_eq!(all.len(), 1, "{call}: one deliverable");
        assert_eq!(id.get_or_insert_with(|| all[0].id.clone()), &all[0].id, "{call}");
        assert_eq!(all[0].outcome.as_ref().map(|o| o.as_str()), linked, "{call}");
        assert_eq!(pill_hub::attachments::ids_of_content(&uploads, &pill_proto::sha256_hex(b"the report")).len(), 1, "{call}: one kept file");
    }
}

/// `itm_01MA6NHMW4D34VAEW7V61W536C` (delta review Minor 1): a helper with a
/// cloud sandbox of its own that runs over its parent's link uses `files_*`
/// where it runs: naming no machine, or that link by id, it reads in its
/// parent's sandbox, the member never asked, and is told how to write there;
/// its own sandbox's link is no machine it may name meanwhile. Its parent's
/// away, it fails as away. Run by its own again, it reads there, and its
/// parent's link is no machine to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_with_a_sandbox_of_its_own_uses_files_in_its_parents_while_run_there() {
    let mut s = setup("sandbox-helper-own-files", true).await;
    let (_mac_id, mut mac) = paired_mac(&mut s).await;
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let links = s.hub.sandbox_links.clone();
    let mut placed = Vec::new();
    for title in ["Build", "Helper"] {
        let thread = s.member.created("thread.create", json!({ "project": project, "title": title, "harness": "a-harness" }));
        s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
        let thread = ThreadId::parse(&thread).unwrap();
        let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
        let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
        let conn = s.sandboxd.next().await;
        let link = made.await.unwrap().unwrap();
        let mut b = links.binding(&thread).unwrap();
        b.workspace = SANDBOX_WORK.into();
        links.put_binding_for_tests(&b).unwrap();
        placed.push((thread, link, conn));
    }
    let (helper, own, mut own_conn) = placed.pop().unwrap();
    let (_parent, link, mut conn) = placed.pop().unwrap();
    links.bind_helper(&helper, &link);
    s.hub.transcripts.set(&helper, Meta::Link(Some(link.clone())));
    assert_eq!(links.thread_link(&helper).map(|sb| sb.link), Some(own.clone()), "the premise: it has one of its own");
    assert_eq!(links.running_link(&helper), Some(link.clone()), "the premise: its parent's runs it");
    // Its approvals ask of every file on a machine not its own.
    s.member.done("workspace.set_asks_first", json!({ "asks_first": "everything" }));

    let files = s.hub.way.files().expect("the hub reads files").clone();
    let (record, way) = (s.hub.record.clone(), s.hub.way.clone());
    let notes = format!("{SANDBOX_WORK}/notes.txt");
    let read = |node: Option<&NodeId>| {
        let (files, record, way, who) = (files.clone(), record.clone(), way.clone(), helper.clone());
        let mut args = json!({ "path": notes });
        if let Some(node) = node {
            args["node"] = json!(node);
        }
        tokio::spawn(async move { files.agent_read(&record, Some(&way), &pill_proto::Actor::Thread { thread: who }, "files.read_from_node", args).await })
    };

    for named in [None, Some(&link)] {
        let pending = read(named);
        let order = conn.until("the helper's read, in its parent's sandbox", file_read_of).await;
        conn.send(&piece_for(&order, b"notes", None)).await;
        let got = pending.await.unwrap().unwrap_or_else(|why| panic!("{named:?}: {why}"));
        assert_eq!((got["node"].clone(), got["piece"]["text"].clone()), (json!(link), json!("notes")), "{named:?}: {got}");
        let mut args = json!({ "path": notes, "content": "x" });
        if let Some(node) = named {
            args["node"] = json!(node);
        }
        let (_, error) = pill_hub::file_write::call(&way, &helper, "files_write_on_node", &args).await;
        let error = error.expect("refused");
        assert!(error.contains("this thread runs in a cloud sandbox"), "{named:?}: {error}");
    }
    let why = read(Some(&own)).await.unwrap().unwrap_err();
    assert!(why.contains("no machine is paired"), "its own, not where it runs: {why}");

    // Its parent's away: never its own, up beside it, nor the Mac.
    drop(conn);
    wait_for("the dropped link to be seen", || !s.hub.nodes.outbox().connected(&link)).await;
    let why = read(None).await.unwrap().unwrap_err();
    assert!(why.contains(pill_hub::files::SANDBOX_AWAY), "{why}");
    let asked = tokio::time::timeout(Duration::from_millis(300), own_conn.until("nothing read in its own", file_read_of)).await;
    assert!(asked.is_err(), "its own sandbox was asked");
    nothing_read_on(&mut mac).await;

    // Its own runs it again.
    s.hub.transcripts.set(&helper, Meta::Link(Some(own.clone())));
    let pending = read(None);
    let order = own_conn.until("the helper's read, in its own sandbox", file_read_of).await;
    own_conn.send(&piece_for(&order, b"mine", None)).await;
    assert_eq!(pending.await.unwrap().expect("read in its own")["node"], json!(own));
    let why = read(Some(&link)).await.unwrap().unwrap_err();
    assert!(why.contains("no machine is paired"), "{why}");
}

/// A stand-in provider of its own, idle sandboxes let sleep after
/// `idle_ms`.
async fn setup_idle(name: &str, idle_ms: u64) -> Setup {
    let mock = Mock { isolated: true, ..Mock::default() };
    let mut m = setup_many_with(name, &[("Mock Cloud", mock)], |config| config.sandbox_idle_ms = idle_ms).await;
    let p = m.provs.remove(0);
    Setup { _scratch: m._scratch, here: p.here, hub: m.hub, clock: m.clock, member: m.member, sandboxd: p.sandboxd, provider: p.provider, gateway: m.gateway }
}

/// A thread made and run once in its sandbox, at rest: its link, and its
/// sandbox's id.
async fn ran_once(s: &mut Setup, title: &str) -> (ThreadId, Conn) {
    let thread = thread_in(s, title);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Done.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    (thread, conn)
}

fn state(s: &Setup, thread: &ThreadId) -> BindingState {
    s.hub.sandbox_links.binding(thread).unwrap().state
}

/// A sleeping thread's sandbox its provider has no room to wake (60/60,
/// `capacity_exhausted`): the oldest idle running sandbox of another thread
/// there is put to sleep for it, and it is woken at once, never let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_at_a_full_provider_puts_the_oldest_idle_sandbox_to_sleep_and_wakes() {
    let mut s = setup("sandbox-full-wake", true).await;
    let (a, mut conn_a) = ran_once(&mut s, "A").await;
    let a_box = conn_a.sandbox.clone();
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn_a.closed().await;
    let (b, mut conn_b) = ran_once(&mut s, "B").await;
    s.clock.advance(60_000);
    let (c, conn_c) = ran_once(&mut s, "C").await;
    s.clock.advance(10_000);
    let (b_box, c_box) = (conn_b.sandbox.clone(), conn_c.sandbox.clone());
    // Full: B and C run, and it takes no more.
    std::fs::write(s.here.join("max-running"), "2").unwrap();

    let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
    assert_eq!(woken, Some(Ok("running".to_owned())));
    let conn_a = s.sandboxd.next().await;
    assert_eq!(conn_a.sandbox, a_box, "the same sandbox, woken");
    conn_b.closed().await;
    assert_eq!(lines(&s.here.join("stops")), vec![a_box.clone(), b_box.clone()], "B, idle longest, was put to sleep; C never");
    assert_eq!(lines(&s.here.join("resumes")), vec![a_box.clone(), a_box.clone()], "refused, then asked again at once");
    assert_eq!((state(&s, &a), state(&s, &b), state(&s, &c)), (BindingState::Running, BindingState::Sleeping, BindingState::Running));
    assert!(lines(&s.here.join("destroyed")).is_empty(), "nothing let go");
    assert_eq!(lines(&s.here.join("created-args")).len(), 3, "nothing made");
    assert!(s.hub.nodes.outbox().connected(&s.hub.sandbox_links.binding(&c).unwrap().link), "C's link is as it was: {c_box}");

    // The thread put to sleep wakes with its next turn, the provider with
    // room again.
    std::fs::remove_file(s.here.join("max-running")).unwrap();
    s.member.done("thread.send", json!({ "thread": b, "text": "Again" }));
    let mut conn_b = s.sandboxd.next().await;
    assert_eq!(conn_b.sandbox, b_box);
    let (_, last) = conn_b.run_turn(&b, "Again.").await;
    s.member.at_rest(b.as_str(), last - 1, WITHIN);
    drop((conn_a, conn_c));
}

/// A sandbox with a turn open over it, or whose thread is being made ready
/// or used now (its lock held), is never put to sleep for another's wake,
/// whatever its age; with none left to put to sleep the wake fails, said
/// as out of room, and its sandbox stays asleep. An HTTP 503 with no code
/// (`max concurrent VMs`) is out of room as a code's is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_out_of_room_never_puts_a_busy_sandbox_to_sleep_and_says_why() {
    let mut s = setup("sandbox-full-busy", true).await;
    let (a, mut conn_a) = ran_once(&mut s, "A").await;
    let a_box = conn_a.sandbox.clone();
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn_a.closed().await;
    // B, the oldest, has a turn open; C, idle, is held.
    let b = thread_in(&mut s, "B");
    s.member.done("thread.send", json!({ "thread": b, "text": "Long work" }));
    let mut conn_b = s.sandboxd.next().await;
    let _open = start_turn(&mut conn_b, &b).await;
    wait_for("B's turn to open", || s.hub.transcripts.view(&b).is_some_and(|v| v.turn_open)).await;
    s.clock.advance(60_000);
    let (c, mut conn_c) = ran_once(&mut s, "C").await;
    s.clock.advance(10_000);
    std::fs::write(s.here.join("max-running"), "2").unwrap();
    std::fs::write(s.here.join("full-untyped"), "").unwrap();
    let held = s.hub.sandbox_links.hold_for_tests(&c).await;

    let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
    let unwoken = woken.expect("a thread's sandbox").expect_err("no room");
    assert!(unwoken.transient, "out of room passes: {unwoken:?}");
    let why = unwoken.why;
    assert!(why.contains("no room to wake") && why.contains("max concurrent VMs reached (2/2)") && why.contains("no other thread's sandbox there is idle"), "{why}");
    assert_eq!(state(&s, &a), BindingState::Sleeping, "asleep still, never let go");
    assert!(lines(&s.here.join("stops")).len() == 1, "nothing else put to sleep: {:?}", lines(&s.here.join("stops")));
    assert_eq!(lines(&s.here.join("resumes")), vec![a_box.clone()], "asked once: no room was made");
    assert!(lines(&s.here.join("destroyed")).is_empty());
    assert_eq!((state(&s, &b), state(&s, &c)), (BindingState::Running, BindingState::Running));

    // C let go: put to sleep for A, never B with its turn open.
    drop(held);
    let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
    assert_eq!(woken, Some(Ok("running".to_owned())));
    let conn_a = s.sandboxd.next().await;
    conn_c.closed().await;
    assert_eq!(lines(&s.here.join("stops")), vec![a_box.clone(), conn_c.sandbox.clone()]);
    assert_eq!((state(&s, &a), state(&s, &b), state(&s, &c)), (BindingState::Running, BindingState::Running, BindingState::Sleeping));
    assert!(s.hub.nodes.outbox().connected(&s.hub.sandbox_links.binding(&b).unwrap().link), "B's turn goes on");
    drop(conn_a);
}

/// Idle sandboxes sleep sooner as their provider fills: after the idle
/// time set below 80% of the most jobs the member set it (or with no
/// number), after 2 minutes from 90%, idle longest first, each one put to
/// sleep easing the pressure. The check-in's sandbox queue says threads'
/// sandboxes beside the provider's jobs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn idle_sandboxes_sleep_sooner_as_their_provider_fills_and_the_queue_says_them() {
    let mut s = setup_idle("sandbox-pressure", 30 * 60_000).await;
    let (a, conn_a) = ran_once(&mut s, "A").await;
    s.clock.advance(1_000);
    let (b, conn_b) = ran_once(&mut s, "B").await;
    let project: pill_proto::ProjectId = s.member.created("project.create", json!({ "name": "Launch" })).parse().unwrap();
    let line = s.hub.tools.sandbox_queue_line(&project, &a).await.expect("the queue");
    assert!(line.contains("· thread VMs 2 live, 0 asleep — ") && line.contains("Mock Cloud 0/8 (0 queued) · thread VMs 2 live, 0 asleep"), "{line}");
    // `places.list` says them beside the provider's jobs too.
    let said = |s: &mut Setup| {
        let jobs = s.member.get("read", json!({ "name": "places.list", "args": {} }))["sandbox_jobs"].clone();
        let id = s.provider.id.to_string();
        let at = jobs["providers"].as_array().and_then(|all| all.iter().find(|p| p["id"].as_str() == Some(id.as_str()))).cloned().unwrap_or_else(|| panic!("Mock Cloud in {jobs}"));
        let top = (jobs["thread_vms"].as_u64(), jobs["threads_sleeping"].as_u64());
        let mock = (at["running"].as_u64(), at["thread_vms"].as_u64(), at["threads_sleeping"].as_u64(), at["in_use"].as_u64(), at["threads_running"].as_u64());
        (top, mock, jobs)
    };
    let (top, mock, jobs) = said(&mut s);
    assert_eq!(top, (Some(2), Some(0)), "{jobs}");
    assert_eq!(mock, (Some(0), Some(2), Some(0), Some(2), Some(2)), "{jobs}");
    s.clock.advance(150_000);
    let set = |s: &mut Setup, most: serde_json::Value| {
        let provider = s.provider.id.to_string();
        s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_jobs": most }));
    };
    // Never set (its default, 8 as the queue says it), unlimited, and set
    // then cleared back to its default: never weighed, 30 minutes. Six more
    // threads' sandboxes, running and just used, make it 8 live of 8: were
    // the default weighed, past 90%, A (idle longest, 2.5 minutes) would
    // sleep after 2; then 7 of 8 (87.5%) gives B 3 minutes, so B stays
    // awake. Each sweep below would put one to sleep, not none, so each of
    // these bites.
    use pill_hub::sandbox_links::{pressure_idle, PRESSURE_IDLE_CRITICAL};
    let idle_after = Duration::from_millis(30 * 60_000);
    assert_eq!(pressure_idle(idle_after, 8, Some(8)), PRESSURE_IDLE_CRITICAL);
    assert!(PRESSURE_IDLE_CRITICAL < Duration::from_millis(150_000) && pressure_idle(idle_after, 8, None) == idle_after);
    let mut crowd: Vec<ThreadId> = Vec::new();
    for n in 0..6 {
        let id = format!("sb-crowd-{n}");
        a_box(&s.here, &id, "running");
        crowd.push(bound_as(&mut s, &format!("Crowd {n}"), &id, BindingState::Running));
    }
    assert_eq!(s.hub.sandbox_links.thread_vm_counts().expect("counted").get(&s.provider.id).map(|v| v.live), Some(8));
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "never set: 8 of the default 8, never weighed");
    set(&mut s, json!("unlimited"));
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "unlimited");
    set(&mut s, json!(1));
    set(&mut s, json!(0));
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "cleared: its default again, never weighed");
    assert!(lines(&s.here.join("stop-tries")).is_empty());
    // The crowd gone: 2 of 4 (50%), as set, 30 minutes.
    for thread in &crowd {
        let mut b = s.hub.sandbox_links.binding(thread).expect("the crowd's");
        b.state = BindingState::Expired;
        s.hub.sandbox_links.put_binding_for_tests(&b).unwrap();
    }
    assert_eq!(s.hub.sandbox_links.thread_vm_counts().expect("counted").get(&s.provider.id).map(|v| v.live), Some(2));
    set(&mut s, json!(4));
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0);
    assert!(lines(&s.here.join("stop-tries")).is_empty());
    // 2 of 2: idle 2.5 minutes is past 2. A, idle longest, sleeps; then 1
    // of 2 (50%) keeps B.
    set(&mut s, json!(2));
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    let mut conn_a = conn_a;
    conn_a.closed().await;
    assert_eq!(lines(&s.here.join("stops")), vec![conn_a.sandbox.clone()]);
    assert_eq!((state(&s, &a), state(&s, &b)), (BindingState::Sleeping, BindingState::Running));
    let line = s.hub.tools.sandbox_queue_line(&project, &a).await.expect("the queue");
    assert!(line.contains("Mock Cloud 0/2 (0 queued) · thread VMs 1 live, 1 asleep"), "{line}");
    let (top, mock, jobs) = said(&mut s);
    assert_eq!(top, (Some(1), Some(1)), "{jobs}");
    assert_eq!(mock, (Some(0), Some(1), Some(1), Some(1), Some(1)), "{jobs}");
    drop(conn_b);
}

/// A wake out of room whose first idle sandbox to put to sleep cannot be
/// stopped (the provider failing): it fails at once, said so, with that
/// one stop tried; no other idle sandbox is touched, and its link is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_out_of_room_stops_at_the_first_sandbox_that_cannot_be_stopped() {
    let mut s = setup("sandbox-full-stop-fails", true).await;
    let (a, mut conn_a) = ran_once(&mut s, "A").await;
    let a_box = conn_a.sandbox.clone();
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn_a.closed().await;
    let (b, conn_b) = ran_once(&mut s, "B").await;
    s.clock.advance(60_000);
    let (c, conn_c) = ran_once(&mut s, "C").await;
    s.clock.advance(10_000);
    let (b_box, c_box) = (conn_b.sandbox.clone(), conn_c.sandbox.clone());
    std::fs::write(s.here.join("max-running"), "2").unwrap();
    std::fs::write(s.here.join("stop-fails"), "").unwrap();

    let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
    let unwoken = woken.expect("a thread's sandbox").expect_err("no room");
    assert!(unwoken.transient, "out of room passes: {unwoken:?}");
    let why = unwoken.why;
    assert!(why.contains("no room to wake") && why.contains("could not be stopped") && why.contains("cannot stop now"), "{why}");
    assert_eq!(lines(&s.here.join("stop-tries")), vec![a_box.clone(), b_box.clone()], "A's own sleep, then B alone: never C");
    assert_eq!(lines(&s.here.join("resumes")), vec![a_box.clone()], "never asked again");
    assert_eq!((state(&s, &a), state(&s, &b), state(&s, &c)), (BindingState::Sleeping, BindingState::Running, BindingState::Running), "B runs on");
    assert!(s.hub.nodes.outbox().connected(&s.hub.sandbox_links.binding(&c).unwrap().link), "C keeps its link: {c_box}");
    assert!(lines(&s.here.join("destroyed")).is_empty());

    // Asked again within its backoff: B, whose stop just failed, is passed
    // over with no `stop`, and C, the next idle, is tried (still one stop a
    // wake). Its words reach the error with the URL's key redacted.
    std::fs::write(s.here.join("stop-fails"), "cannot stop now at https://mock/stop?api_token=s3cret").unwrap();
    let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
    let unwoken = woken.expect("a thread's sandbox").expect_err("no room");
    let why = unwoken.why;
    assert!(unwoken.transient && why.contains("could not be stopped to make room") && why.contains("cannot stop now"), "{why}");
    assert!(!why.contains("s3cret") && why.contains("api_token=[redacted]"), "redacted: {why}");
    assert_eq!(lines(&s.here.join("stop-tries")), vec![a_box.clone(), b_box.clone(), c_box.clone()], "B passed over, C tried");
    // Both backed off: no `stop` asked at all, and why is said.
    let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
    let unwoken = woken.expect("a thread's sandbox").expect_err("no room");
    let why = unwoken.why;
    assert!(unwoken.transient && why.contains("could not be stopped lately, and is not tried again yet") && why.contains("cannot stop now"), "{why}");
    assert_eq!(lines(&s.here.join("stop-tries")).len(), 3, "no stop asked: {:?}", lines(&s.here.join("stop-tries")));
    assert_eq!(lines(&s.here.join("resumes")), vec![a_box.clone(); 3], "each wake asked once, never again");
    // Nor by the reaper each sweep while it lasts: idle past their time,
    // B and C run on, unasked.
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0);
    assert_eq!(lines(&s.here.join("stop-tries")).len(), 3, "the reaper asked no stop: {:?}", lines(&s.here.join("stop-tries")));
    assert_eq!((state(&s, &b), state(&s, &c)), (BindingState::Running, BindingState::Running));
    // Once it passes, each is tried again: the provider stopping them now,
    // both sleep.
    std::fs::remove_file(s.here.join("stop-fails")).unwrap();
    s.clock.advance(pill_hub::sandbox_links::STOP_FAILED_BACKOFF.as_millis() as pill_proto::Millis);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 2);
    assert_eq!(lines(&s.here.join("stops")), vec![a_box.clone(), b_box.clone(), c_box.clone()]);
    assert_eq!((state(&s, &b), state(&s, &c)), (BindingState::Sleeping, BindingState::Sleeping));
    drop((conn_b, conn_c));
}

/// A failed stop is forgotten once the sandbox is stopped any way: by a
/// member's stop, by a member's stop the hub hears of, or by the sweep
/// of sleeping sandboxes still running. None is kept past it, so a
/// later failure's backoff starts afresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_stop_is_forgotten_once_the_sandbox_is_stopped_any_way() {
    let mut s = setup("sandbox-stop-failed-forgotten", true).await;
    std::fs::write(s.here.join("lists-boxes"), "").unwrap();
    let (a, mut conn) = ran_once(&mut s, "A").await;
    let a_box = conn.sandbox.clone();
    let links = s.hub.sandbox_links.clone();
    let provider = s.provider.clone();
    // Idle past its time, its provider cannot stop it: it runs on, its
    // failure kept.
    let fail_once = |s: &mut Setup| {
        std::fs::write(s.here.join("stop-fails"), "").unwrap();
        s.clock.advance(120_000);
    };
    fail_once(&mut s);
    assert_eq!(links.reap_now().await, 0);
    conn.closed().await;
    assert_eq!(state(&s, &a), BindingState::Running);
    assert!(links.stop_failed_kept_for_tests(&a), "its failure is kept");
    std::fs::remove_file(s.here.join("stop-fails")).unwrap();

    // A member's stop: forgotten.
    assert!(links.stop_sandbox(&provider, &a_box).await.is_some_and(|said| said.is_ok()));
    assert_eq!(state(&s, &a), BindingState::Sleeping);
    assert!(!links.stop_failed_kept_for_tests(&a), "forgotten on a member's stop");

    // Woken by its next turn, failing to stop again; then a member's stop
    // the hub hears of: forgotten.
    let again = |s: &mut Setup, text: &'static str| {
        let thread = a.clone();
        s.member.done("thread.send", json!({ "thread": thread, "text": text }));
    };
    again(&mut s, "Again");
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&a, "Went again.").await;
    s.member.at_rest(a.as_str(), last - 1, WITHIN);
    fail_once(&mut s);
    assert_eq!(links.reap_now().await, 0);
    conn.closed().await;
    assert!(links.stop_failed_kept_for_tests(&a));
    std::fs::remove_file(s.here.join("stop-fails")).unwrap();
    links.stopped(&provider.id, &a_box).await;
    assert_eq!(state(&s, &a), BindingState::Sleeping);
    assert!(!links.stop_failed_kept_for_tests(&a), "forgotten on a member's stop heard of");

    // Woken again and failing to stop; then noted asleep while it still
    // runs (as a hub that ended between the two leaves it), and stopped by
    // the sweep of sleeping sandboxes: forgotten.
    again(&mut s, "Once more");
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&a, "Went once more.").await;
    s.member.at_rest(a.as_str(), last - 1, WITHIN);
    fail_once(&mut s);
    assert_eq!(links.reap_now().await, 0);
    conn.closed().await;
    assert!(links.stop_failed_kept_for_tests(&a));
    std::fs::remove_file(s.here.join("stop-fails")).unwrap();
    let mut b = links.binding(&a).unwrap();
    b.state = BindingState::Sleeping;
    links.put_binding_for_tests(&b).unwrap();
    assert_eq!(links.reconcile_sleeping_now().await, 1);
    assert!(!links.stop_failed_kept_for_tests(&a), "forgotten on the sweep's stop");
}

/// A wake refused as rate limited or overloaded leaves the sandbox
/// asleep, said so, and puts no other thread's idle sandbox to sleep:
/// stopping one does not lift a rate limit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_at_a_rate_limited_provider_stays_asleep_and_stops_nothing() {
    let mut s = setup("sandbox-busy-wake", true).await;
    let (a, mut conn_a) = ran_once(&mut s, "A").await;
    let a_box = conn_a.sandbox.clone();
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn_a.closed().await;
    let (b, conn_b) = ran_once(&mut s, "B").await;
    s.clock.advance(60_000);
    std::fs::write(s.here.join("max-running"), "1").unwrap();
    for code in ["rate_limited", "overloaded", "busy"] {
        std::fs::write(s.here.join("full-code"), code).unwrap();
        let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
        let unwoken = woken.expect("a thread's sandbox").expect_err("busy");
        assert!(unwoken.transient, "{code}: busy passes: {unwoken:?}");
        let why = unwoken.why;
        assert!(why.contains("is busy") && why.contains("stays asleep"), "{code}: {why}");
        assert_eq!(state(&s, &a), BindingState::Sleeping, "{code}: asleep, never let go");
    }
    assert_eq!(lines(&s.here.join("stop-tries")), vec![a_box.clone()], "A's own sleep alone");
    assert_eq!(lines(&s.here.join("resumes")).len(), 3, "each asked once");
    assert_eq!(state(&s, &b), BindingState::Running);
    assert!(s.hub.nodes.outbox().connected(&s.hub.sandbox_links.binding(&b).unwrap().link));
    drop(conn_b);
}

/// A sandbox folder of the stand-in provider's, in `state`, made by hand.
fn a_box(here: &Path, id: &str, state: &str) {
    let dir = here.join("boxes").join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("state"), format!("{state}\n")).unwrap();
}

/// `thread`'s binding to sandbox `sandbox` at `provider`, in `state`, over
/// a link never dialled: as a hub that ended between noting it asleep and
/// stopping it left it.
fn binding_of(thread: &ThreadId, provider: &SandboxProvider, sandbox: &str, state: BindingState, now: pill_proto::Millis) -> pill_hub::sandbox_links::Binding {
    pill_hub::sandbox_links::Binding {
        thread: thread.clone(),
        provider: provider.id.clone(),
        sandbox_id: sandbox.to_owned(),
        link: IdGen::new().id(now),
        state,
        isolated: true,
        closed: false,
        fresh: false,
        workspace: String::new(),
        inbound: pill_hub::sandbox_links::DEFAULT_INBOUND.into(),
        last_active_at: now,
        created_at: now,
        secret_key: format!("sandbox_thread:{thread}"),
    }
}

/// A thread of `s`'s provider bound as [`binding_of`] says.
fn bound_as(s: &mut Setup, title: &str, sandbox: &str, state: BindingState) -> ThreadId {
    use pill_hub::clock::Clock as _;
    let thread = thread_in(s, title);
    let b = binding_of(&thread, &s.provider, sandbox, state, s.clock.now());
    s.hub.sandbox_links.put_binding_for_tests(&b).unwrap();
    thread
}

/// #11486 M2, the provider's list read whole: a sleeping binding whose
/// sandbox still runs is stopped; one the list does not name (stopped, or
/// gone) is never asked of (no `status`, no `stop`); one whose thread is
/// held (being woken) is left to its holder; one running is the reaper's.
/// Every binding keeps its state.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sleeping_sandboxes_still_running_are_stopped_from_the_providers_list() {
    let mut s = setup("sandbox-reconcile-list", true).await;
    std::fs::write(s.here.join("lists-boxes"), "").unwrap();
    a_box(&s.here, "sb-left-running", "running");
    a_box(&s.here, "sb-stopped", "stopped");
    a_box(&s.here, "sb-held", "running");
    a_box(&s.here, "sb-in-use", "running");
    let left = bound_as(&mut s, "Left running", "sb-left-running", BindingState::Sleeping);
    let stopped = bound_as(&mut s, "Stopped", "sb-stopped", BindingState::Sleeping);
    let gone = bound_as(&mut s, "Gone", "sb-gone", BindingState::Sleeping);
    let held = bound_as(&mut s, "Being woken", "sb-held", BindingState::Sleeping);
    let in_use = bound_as(&mut s, "In use", "sb-in-use", BindingState::Running);
    let links = s.hub.sandbox_links.clone();

    let holding = links.hold_for_tests(&held).await;
    assert_eq!(links.reconcile_sleeping_now().await, 1);
    drop(holding);
    assert_eq!(lines(&s.here.join("stops")), vec!["sb-left-running".to_owned()]);
    let mut asked = lines(&s.here.join("statuses"));
    asked.sort();
    assert_eq!(asked, vec!["sb-held".to_owned(), "sb-left-running".to_owned()], "only those on the list are asked of");
    for (thread, state) in [(&left, BindingState::Sleeping), (&stopped, BindingState::Sleeping), (&gone, BindingState::Sleeping), (&held, BindingState::Sleeping), (&in_use, BindingState::Running)] {
        assert_eq!(links.binding(thread).unwrap().state, state, "{thread}");
    }
    assert_eq!(std::fs::read_to_string(s.here.join("boxes/sb-in-use/state")).unwrap().trim(), "running", "a running binding's sandbox is the reaper's");
    assert_eq!(std::fs::read_to_string(s.here.join("boxes/sb-held/state")).unwrap().trim(), "running", "left to whoever wakes it");
}

/// #11486 M2, no list to go by (it failed): each sleeping binding's
/// sandbox is asked its `status`, and only one still `running` is stopped;
/// `stopped` and `not_found` ones are left as they are, asleep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sleeping_sandboxes_are_looked_at_one_by_one_without_a_list() {
    let mut s = setup("sandbox-reconcile-status", true).await;
    std::fs::write(s.here.join("list-fails"), "").unwrap();
    a_box(&s.here, "sb-left-running", "running");
    a_box(&s.here, "sb-stopped", "stopped");
    let left = bound_as(&mut s, "Left running", "sb-left-running", BindingState::Sleeping);
    let stopped = bound_as(&mut s, "Stopped", "sb-stopped", BindingState::Sleeping);
    let gone = bound_as(&mut s, "Gone", "sb-gone", BindingState::Sleeping);
    let links = s.hub.sandbox_links.clone();

    assert_eq!(links.reconcile_sleeping_now().await, 1);
    assert_eq!(lines(&s.here.join("stops")), vec!["sb-left-running".to_owned()], "no stop for a stopped or gone sandbox");
    let mut asked = lines(&s.here.join("statuses"));
    asked.sort();
    assert_eq!(asked, vec!["sb-gone".to_owned(), "sb-left-running".to_owned(), "sb-stopped".to_owned()]);
    for thread in [&left, &stopped, &gone] {
        assert_eq!(links.binding(thread).unwrap().state, BindingState::Sleeping, "{thread}");
    }
    // Looked at again: nothing more to stop.
    assert_eq!(links.reconcile_sleeping_now().await, 0);
    assert_eq!(lines(&s.here.join("stops")).len(), 1);
}

/// #11486 M2: a hub that ended between noting a thread's sandbox asleep
/// and stopping it stops it as it starts again, and it stays asleep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_stops_a_sandbox_it_left_running_asleep() {
    use pill_hub::clock::Clock as _;
    let mut m = setup_many("sandbox-reconcile-restart", &[("Mock Cloud", CLOUD)]).await;
    let (here, provider) = (m.provs[0].here.clone(), m.provs[0].provider.clone());
    std::fs::write(here.join("lists-boxes"), "").unwrap();
    a_box(&here, "sb-left-running", "running");
    let thread = thread_at(&mut m, "Left running", &format!("sandbox:{}", provider.id));
    let b = binding_of(&thread, &provider, "sb-left-running", BindingState::Sleeping, m.clock.now());
    m.hub.sandbox_links.put_binding_for_tests(&b).unwrap();
    let m = m.restart().await;
    wait_for("the sandbox left running to be stopped", || lines(&here.join("stops")) == vec!["sb-left-running".to_owned()]).await;
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping, "asleep still: its next turn wakes it");
}

/// A hub that ended as a thread's sandbox was being woken, with no turn
/// waiting for it, has it asleep as it starts again, taking no room, and
/// stops it where its provider had woken it by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_has_a_sandbox_it_was_waking_asleep_and_stopped() {
    use pill_hub::clock::Clock as _;
    let mut m = setup_many("sandbox-restart-woken", &[("Mock Cloud", CLOUD)]).await;
    let (here, provider) = (m.provs[0].here.clone(), m.provs[0].provider.clone());
    std::fs::write(here.join("lists-boxes"), "").unwrap();
    a_box(&here, "sb-woken", "running");
    let thread = thread_at(&mut m, "Woken as the hub stopped", &format!("sandbox:{}", provider.id));
    let b = binding_of(&thread, &provider, "sb-woken", BindingState::Waking, m.clock.now());
    m.hub.sandbox_links.put_binding_for_tests(&b).unwrap();
    assert_eq!(live_at(&m.hub, &provider), 1, "being woken takes room");
    let m = m.restart().await;
    assert_eq!(live_at(&m.hub, &provider), 0, "asleep, it takes none");
    wait_for("the sandbox woken as the hub stopped to be stopped", || lines(&here.join("stops")) == vec!["sb-woken".to_owned()]).await;
    let b = m.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((b.state, b.sandbox_id.as_str()), (BindingState::Sleeping, "sb-woken"), "its files kept: its next turn wakes it");
}

/// Threads' sandboxes taking room at `provider` now.
fn live_at(hub: &Hub, provider: &SandboxProvider) -> usize {
    hub.sandbox_links.thread_vm_counts().expect("counted").get(&provider.id).map_or(0, |c| c.live)
}

/// A sandbox made but never reached as the hub ended, with no turn waiting
/// for it, is let go as the hub starts again: destroyed, its secret gone,
/// and its room free, so another thread's is made under a limit of one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_lets_go_a_sandbox_made_and_never_reached() {
    use pill_hub::sandbox_links::Binding;
    let mut m = setup_many("sandbox-restart-unreached", &[("Mock Cloud", CLOUD)]).await;
    let provider = m.provs[0].provider.clone();
    let at = format!("sandbox:{}", provider.id);
    m.member.done("sandbox_provider.update", json!({ "provider": provider.id, "max_threads": 1 }));
    let first = thread_at(&mut m, "Made as the hub stopped", &at);
    let (_, conn) = ensure_at(&mut m, &first, &[0], EnsureOpts::default(), 0).await;
    let first_box = conn.sandbox.clone();
    drop(conn);
    let links = m.hub.sandbox_links.clone();
    wait_for("the dropped link to be seen", || links.live(&first).is_none()).await;
    // As one whose `create` answered and that was not dialled yet is kept.
    links.put_binding_for_tests(&Binding { state: BindingState::Creating, ..links.binding(&first).unwrap() }).unwrap();
    drop(links);
    let mut m = m.restart().await;
    let links = m.hub.sandbox_links.clone();
    wait_for("the unreached sandbox to be destroyed", || lines(&m.provs[0].here.join("destroyed")) == vec![first_box.clone()]).await;
    wait_for("its binding to go", || links.binding(&first).is_none()).await;
    wait_for("its room to be free", || live_at(&m.hub, &provider) == 0).await;
    let secret = format!("sandbox_thread:{first}");
    assert!(!m.hub.keys.secret_names().iter().any(|(name, _)| name == &secret), "no secret left behind");
    let second = thread_at(&mut m, "New after the restart", &at);
    let (_, _conn) = ensure_at(&mut m, &second, &[0], EnsureOpts::default(), 0).await;
    assert_eq!(links.binding(&second).unwrap().state, BindingState::Running);
}

/// A thread's sandbox gone at its provider, `stop` saying `not_found`
/// (a purged VM): the reaper lets it go for good, once, with no `destroy`
/// asked; it is no longer counted live, never stopped again, and the
/// thread's next turn makes it a fresh sandbox that goes on from its
/// conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_gone_at_its_provider_is_let_go_by_the_reaper_once_and_made_fresh_by_the_next_turn() {
    let mut s = setup("sandbox-gone-reaped", true).await;
    let (a, mut conn) = ran_once(&mut s, "A").await;
    let gone_box = conn.sandbox.clone();
    let link = s.hub.sandbox_links.binding(&a).unwrap().link;
    assert_eq!(s.hub.sandbox_links.thread_vm_counts().expect("counted").get(&s.provider.id).map(|c| (c.live, c.sleeping)), Some((1, 0)));
    std::fs::remove_dir_all(s.here.join("boxes").join(&gone_box)).unwrap();

    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "let go, never counted as put to sleep");
    conn.closed().await;
    assert_eq!(lines(&s.here.join("stop-calls")), vec![gone_box.clone()]);
    assert!(lines(&s.here.join("stops")).is_empty());
    assert!(lines(&s.here.join("destroyed")).is_empty(), "nothing left to destroy: never asked");
    assert!(s.hub.sandbox_links.binding(&a).is_none(), "its binding is let go");
    assert!(!s.hub.sandbox_links.thread_vm_counts().expect("counted").contains_key(&s.provider.id), "no longer counted: {:?}", s.hub.sandbox_links.thread_vm_counts());
    assert!(!s.hub.nodes.outbox().is_sandbox_link(&link), "its link is forgotten");
    assert!(s.hub.transcripts.view(&a).unwrap().link.is_none(), "the thread is on its link no more");
    assert!(!s.hub.keys.secret_names().iter().any(|(name, _)| name == &format!("sandbox_thread:{a}")), "its secret is dropped");

    // The next sweeps leave it be.
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0);
    assert_eq!(lines(&s.here.join("stop-calls")), vec![gone_box.clone()], "never stopped again");

    // Its next turn makes a fresh one, and goes on from its conversation.
    let old_last = s.hub.transcripts.view(&a).unwrap().last_seq;
    s.member.done("thread.send", json!({ "thread": a, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    assert_ne!(conn.sandbox, gone_box);
    assert_eq!(lines(&s.here.join("created-args")).len(), 2);
    assert!(lines(&s.here.join("resumes")).is_empty(), "never woken: made fresh");
    goes_on_in_a_fresh_sandbox(&mut conn, &mut s.member, &s.hub, &a, old_last, "You: Done.").await;
    assert_eq!(state(&s, &a), BindingState::Running);
}

/// Under pressure, a sandbox gone at its provider no longer counts as
/// live once let go, in the same sweep: the rest are weighed as fewer and
/// kept. One its provider fails to stop (`unavailable`) is not gone: it
/// runs on, and still counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_gone_at_its_provider_eases_the_pressure_and_one_that_fails_to_stop_runs_on() {
    let mut s = setup_idle("sandbox-gone-pressure", 30 * 60_000).await;
    let (a, conn_a) = ran_once(&mut s, "A").await;
    s.clock.advance(1_000);
    let (b, conn_b) = ran_once(&mut s, "B").await;
    s.clock.advance(1_000);
    let (c, conn_c) = ran_once(&mut s, "C").await;
    let (a_box, b_box, c_box) = (conn_a.sandbox.clone(), conn_b.sandbox.clone(), conn_c.sandbox.clone());
    std::fs::remove_dir_all(s.here.join("boxes").join(&a_box)).unwrap();
    s.clock.advance(150_000);
    let set = |s: &mut Setup, most: serde_json::Value| {
        let provider = s.provider.id.to_string();
        s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_jobs": most }));
    };

    // 3 of 3 (past 90%): A, idle longest, is gone and let go; then 2 of 3
    // (below 80%) keeps B and C.
    set(&mut s, json!(3));
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0);
    assert_eq!(lines(&s.here.join("stop-calls")), vec![a_box.clone()], "only A's stop asked: B and C weighed as 2 of 3");
    assert!(s.hub.sandbox_links.binding(&a).is_none());
    assert_eq!((state(&s, &b), state(&s, &c)), (BindingState::Running, BindingState::Running));
    assert_eq!(s.hub.sandbox_links.thread_vm_counts().expect("counted").get(&s.provider.id).map(|v| (v.live, v.sleeping)), Some((2, 0)));

    // 2 of 2, and the provider cannot stop them now: each runs on, still
    // counted. Sweeps within `STOP_FAILED_BACKOFF` pass them over with no
    // `stop`; each is tried again once it passes.
    set(&mut s, json!(2));
    std::fs::write(s.here.join("stop-fails"), "").unwrap();
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0);
    assert_eq!(lines(&s.here.join("stop-tries")), vec![b_box.clone(), c_box.clone()]);
    assert_eq!((state(&s, &b), state(&s, &c)), (BindingState::Running, BindingState::Running), "a failed stop is not a gone sandbox");
    assert_eq!(s.hub.sandbox_links.thread_vm_counts().expect("counted").get(&s.provider.id).map(|v| (v.live, v.sleeping)), Some((2, 0)));
    assert!(lines(&s.here.join("destroyed")).is_empty());
    drop((conn_a, conn_b, conn_c));
}

/// A wake out of room whose oldest idle sandbox to put to sleep is gone at
/// its provider (`stop` says `not_found`): that one is let go, and the
/// search goes on to the next idle one, put to sleep for the wake, never
/// ending it as a failed stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_out_of_room_lets_a_gone_sandbox_go_and_puts_the_next_idle_one_to_sleep() {
    let mut s = setup("sandbox-full-gone", true).await;
    let (a, mut conn_a) = ran_once(&mut s, "A").await;
    let a_box = conn_a.sandbox.clone();
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn_a.closed().await;
    let (b, mut conn_b) = ran_once(&mut s, "B").await;
    s.clock.advance(60_000);
    let (c, mut conn_c) = ran_once(&mut s, "C").await;
    s.clock.advance(10_000);
    let (b_box, c_box) = (conn_b.sandbox.clone(), conn_c.sandbox.clone());
    // B, idle longest, is gone at the provider; C runs, and it takes no
    // more.
    std::fs::remove_dir_all(s.here.join("boxes").join(&b_box)).unwrap();
    std::fs::write(s.here.join("max-running"), "1").unwrap();

    let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
    assert_eq!(woken, Some(Ok("running".to_owned())));
    let conn_a = s.sandboxd.next().await;
    assert_eq!(conn_a.sandbox, a_box, "the same sandbox, woken");
    conn_b.closed().await;
    conn_c.closed().await;
    assert_eq!(lines(&s.here.join("stop-calls")), vec![a_box.clone(), b_box.clone(), c_box.clone()], "A's own sleep, B gone, then C");
    assert_eq!(lines(&s.here.join("stops")), vec![a_box.clone(), c_box.clone()]);
    assert_eq!(lines(&s.here.join("resumes")), vec![a_box.clone(), a_box.clone()], "refused, then asked again at once");
    assert!(s.hub.sandbox_links.binding(&b).is_none(), "B let go");
    assert_eq!((state(&s, &a), state(&s, &c)), (BindingState::Running, BindingState::Sleeping));
    assert!(lines(&s.here.join("destroyed")).is_empty());
    drop(conn_a);
}

/// A member's stop of a thread's sandbox gone at its provider says so,
/// and lets it go for good rather than leave it running: its next turn
/// makes a fresh one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_stop_of_a_sandbox_gone_at_its_provider_lets_it_go() {
    let mut s = setup("sandbox-stop-gone", true).await;
    let (a, conn) = ran_once(&mut s, "A").await;
    let sandbox = conn.sandbox.clone();
    std::fs::remove_dir_all(s.here.join("boxes").join(&sandbox)).unwrap();
    let links = s.hub.sandbox_links.clone();
    let provider = s.provider.clone();

    let (said, _) = while_answering(&s.here, conn, Duration::ZERO, true, links.stop_sandbox(&provider, &sandbox)).await;
    let why = said.expect("a thread's sandbox").expect_err("gone");
    assert!(why.contains("no such sandbox"), "{why}");
    assert!(links.binding(&a).is_none(), "let go, never running again");
    assert!(!links.thread_vm_counts().expect("counted").contains_key(&provider.id));
    assert!(lines(&s.here.join("stops")).is_empty() && lines(&s.here.join("destroyed")).is_empty());

    s.member.done("thread.send", json!({ "thread": a, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    assert_ne!(conn.sandbox, sandbox, "made fresh");
    let (_, last) = conn.run_turn(&a, "Again.").await;
    s.member.at_rest(a.as_str(), last - 1, WITHIN);
    assert_eq!(state(&s, &a), BindingState::Running);
}

/// A member's stop, mid-turn, of a thread's sandbox gone at its provider:
/// the turn open over it ends (nothing is left to run it), the sandbox is
/// let go, and the next message runs in a fresh one, given the
/// conversation so far.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_stop_mid_turn_of_a_sandbox_gone_at_its_provider_ends_the_turn() {
    let mut s = setup("sandbox-stop-gone-mid-turn", true).await;
    let thread = thread_in(&mut s, "Gone mid-turn");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = s.sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    conn.send(&NodeFrame::Entry(text_piece(&thread, seq + 1, 1, false, "Halfway there."))).await;
    let seq = seq + 1;
    wait_for("the turn to be open", || s.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open && v.last_seq >= seq)).await;
    let gone_box = conn.sandbox.clone();
    std::fs::remove_dir_all(s.here.join("boxes").join(&gone_box)).unwrap();
    let links = s.hub.sandbox_links.clone();
    let provider = s.provider.clone();

    let (said, _) = while_answering(&s.here, conn, Duration::ZERO, true, links.stop_sandbox(&provider, &gone_box)).await;
    assert!(said.expect("a thread's sandbox").expect_err("gone").contains("no such sandbox"));
    let until = tokio::time::Instant::now() + WITHIN;
    while state_of(&mut s.member, &thread) == "running" {
        assert!(tokio::time::Instant::now() < until, "the turn was left open");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(links.binding(&thread).is_none());
    assert!(lines(&s.here.join("destroyed")).is_empty(), "nothing left to destroy");

    let old_last = s.hub.transcripts.view(&thread).unwrap().last_seq;
    s.member.done("thread.send", json!({ "thread": thread, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    assert_ne!(conn.sandbox, gone_box);
    goes_on_in_a_fresh_sandbox(&mut conn, &mut s.member, &s.hub, &thread, old_last, "You: Halfway there.").await;
}

/// A turn sent while the reaper asks a gone sandbox to stop (the thread's
/// lock held, the record already running the turn) was never handed to
/// that sandbox: letting it go never ends that turn, which runs in a fresh
/// sandbox made for it, given the conversation so far.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_sent_while_a_gone_sandbox_is_let_go_runs_in_a_fresh_one() {
    let mut s = setup("sandbox-gone-turn-waits", true).await;
    let (a, conn_a) = ran_once(&mut s, "A").await;
    let gone_box = conn_a.sandbox.clone();
    std::fs::remove_dir_all(s.here.join("boxes").join(&gone_box)).unwrap();
    std::fs::write(s.here.join("stop-gate"), "").unwrap();
    s.clock.advance(120_000);
    let links = s.hub.sandbox_links.clone();
    let reaping = tokio::spawn(async move { links.reap_now().await });
    let calls = s.here.join("stop-calls");
    wait_for("the stop to be asked", || lines(&calls).contains(&gone_box)).await;

    // Sent while the stop is asked: run by the record, waiting for the
    // thread's lock, never handed to the gone sandbox.
    let old_last = s.hub.transcripts.view(&a).unwrap().last_seq;
    s.member.done("thread.send", json!({ "thread": a, "text": "Again" }));
    let until = tokio::time::Instant::now() + WITHIN;
    while state_of(&mut s.member, &a) != "running" {
        assert!(tokio::time::Instant::now() < until, "the turn never ran");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    std::fs::remove_file(s.here.join("stop-gate")).unwrap();
    assert_eq!(reaping.await.unwrap(), 0, "let go, never put to sleep");

    let mut conn = s.sandboxd.next().await;
    assert_ne!(conn.sandbox, gone_box, "made fresh");
    assert_eq!(lines(&s.here.join("created-args")).len(), 2);
    goes_on_in_a_fresh_sandbox(&mut conn, &mut s.member, &s.hub, &a, old_last, "You: Done.").await;
    assert_eq!(lines(&calls), vec![gone_box.clone()], "stopped once");
    drop(conn_a);
}

/// A thread's sandbox already gone at its provider when it is let go for
/// good (`destroy` says `not_found`) counts as destroyed: one let go for
/// its snapshot is never noted to destroy again, and one torn down with
/// its thread never stays `destroying`, its binding let go at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_gone_at_its_provider_counts_as_destroyed_never_doomed_or_left_destroying() {
    let mut s = setup("sandbox-destroy-gone", true).await;
    std::fs::write(s.here.join("destroy-strict"), "").unwrap();
    let doomed = s.hub.config.data.join("sandbox-threads-doomed.json");
    let (a, mut conn) = ran_once(&mut s, "A").await;
    let first_box = conn.sandbox.clone();
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn.closed().await;

    // Its snapshot gone, and the sandbox with it: made again, the old one
    // never noted to destroy again.
    std::fs::remove_dir_all(s.here.join("boxes").join(&first_box)).unwrap();
    std::fs::write(s.here.join("expire"), "").unwrap();
    let old_last = s.hub.transcripts.view(&a).unwrap().last_seq;
    s.member.done("thread.send", json!({ "thread": a, "text": "Again" }));
    let mut conn = s.sandboxd.next().await;
    let second_box = conn.sandbox.clone();
    assert_ne!(second_box, first_box);
    goes_on_in_a_fresh_sandbox(&mut conn, &mut s.member, &s.hub, &a, old_last, "You: Done.").await;
    assert!(!std::fs::read_to_string(&doomed).unwrap_or_default().contains(&first_box), "never doomed");
    std::fs::remove_file(s.here.join("expire")).unwrap();

    // Archived with its sandbox gone: its binding let go at once.
    std::fs::remove_dir_all(s.here.join("boxes").join(&second_box)).unwrap();
    s.member.done("thread.archive", json!({ "thread": a }));
    wait_for("the binding to go", || s.hub.sandbox_links.binding(&a).is_none()).await;
    assert!(lines(&s.here.join("destroyed")).is_empty(), "both already gone: neither destroyed");
    assert!(!std::fs::read_to_string(&doomed).unwrap_or_default().contains(&second_box));
    s.hub.sandbox_links.reap_now().await;
    assert!(s.hub.sandbox_links.binding(&a).is_none());
    drop(conn);
}

/// `itm_01MA9CEQ2942NBFV1D2X0SEEN9` (Step 4): what an ask a thread in a
/// cloud sandbox raises names by its paths is read on that sandbox's link
/// and kept with the ask, never on the owner's Mac beside it; a file not
/// there refuses the ask; a helper bound over the link is a sandbox's too
/// (a file too large refuses its ask, never left as a path that dies with
/// the sandbox); and once the link is away, the ask is refused at once,
/// nothing read anywhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_a_cloud_sandbox_thread_raises_keeps_its_files_or_is_refused() {
    let mut s = setup("sandbox-ask-media", true).await;
    let mac_id: NodeId = IdGen::new().id(7);
    let mac_key = "the-macs-key";
    s.member.done("node.pair", json!({ "id": mac_id, "name": "MacBook", "public_key": pill_hub::keys::digest(mac_key) }));
    let (mut mac, _) = common::StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), mac_id.as_str(), mac_key).await;
    wait_for("the Mac, connected", || s.hub.nodes.outbox().connected(&mac_id)).await;
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let thread = s.member.created("thread.create", json!({ "project": project, "title": "Shots", "harness": "a-harness" }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let links = s.hub.sandbox_links.clone();
    let (l, t, p) = (links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let mut conn = s.sandboxd.next().await;
    let link = made.await.unwrap().unwrap();
    let mut b = links.binding(&thread).unwrap();
    b.workspace = SANDBOX_WORK.into();
    links.put_binding_for_tests(&b).unwrap();
    let helper = ThreadId::parse(&s.member.created("thread.create", json!({ "project": project, "title": "Crop the shots", "harness": "a-harness" }))).unwrap();
    links.bind_helper(&helper, &link);
    let raise = |who: &ThreadId, title: &str, src: &str| {
        let socket = s.hub.config.socket.clone();
        let token = s.hub.tokens.for_thread(who, pill_hub::Clock::now(s.clock.as_ref())).unwrap();
        let args = json!({
            "title": title,
            "context": "The launch page's hero needs picking before Friday; each answer ships that one.",
            "blocks": [{ "kind": "media", "src": src }],
            "parts": [{ "kind": "choice", "question": "Ship it?", "options": [{ "id": "y", "label": "Ship", "consequence": "Ships." }, { "id": "n", "label": "Redo", "consequence": "Waits." }] }],
        });
        tokio::task::spawn_blocking(move || {
            let mut client = Client::connect(&socket, json!({ "kind": "thread", "token": token }));
            wait_token_good(&mut client);
            client.cmd("ask.raise", args)
        })
    };
    let said = |refused: &serde_json::Value| refused["error"].as_str().map(str::to_owned).unwrap_or_else(|| refused.to_string());
    let mut src_of = |title: &str| {
        let title = title.to_owned();
        let rows = s.member.get("rows", json!({ "kind": "ask" }));
        rows.as_array().cloned().unwrap_or_default().into_iter().map(|r| r["row"].clone()).find(|a| a["title"] == title.as_str()).map(|a| a["blocks"][0]["src"].as_str().unwrap_or_default().to_owned())
    };

    // Read on its link, in its workspace there, and kept: the ask shows it.
    let raising = raise(&thread, "The hero", "shots/hero.svg");
    let order = conn.until("the ask's file, on the sandbox's link", file_read_of).await;
    assert_eq!(order.path, format!("{SANDBOX_WORK}/shots/hero.svg"));
    conn.send(&piece_for(&order, MARK_SVG, None)).await;
    raising.await.unwrap().expect("raised");
    assert!(src_of("The hero").unwrap().starts_with("pill-att://att_"), "kept with the ask");
    nothing_read_on(&mut mac).await;

    // A file not there: refused, saying so, never looked for on the Mac.
    let raising = raise(&thread, "Gone", "shots/gone.png");
    let order = conn.until("the missing file, on the link", file_read_of).await;
    conn.send(&piece_for(&order, b"", Some("shots/gone.png: No such file or directory (os error 2)"))).await;
    let why = said(&raising.await.unwrap().expect_err("refused"));
    assert!(why.contains("shots/gone.png could not be read to keep with the ask") && why.contains("cloud sandbox"), "{why}");
    assert!(src_of("Gone").is_none());
    nothing_read_on(&mut mac).await;

    // A helper over the link: a sandbox's too. A file too large to keep is
    // refused rather than left as a path its sandbox takes with it.
    let raising = raise(&helper, "Large", "clips/long.mp4");
    let order = conn.until("the helper's file, on its parent's link", file_read_of).await;
    assert_eq!(order.thread.as_ref(), Some(&helper));
    conn.send(&NodeFrame::FilePiece(pill_proto::wire::FilePiece { id: order.id.clone(), path: order.path.clone(), size: 30 << 20, text: Some("x".into()), length: 1, ..pill_proto::wire::FilePiece::default() })).await;
    let why = said(&raising.await.unwrap().expect_err("refused"));
    assert!(why.contains("clips/long.mp4") && why.contains("cloud sandbox"), "{why}");
    let raising = raise(&helper, "Crop", "crop.png");
    let order = conn.until("the helper's crop", file_read_of).await;
    conn.send(&piece_for(&order, b"\x89PNG\r\n\x1a\n a crop", None)).await;
    raising.await.unwrap().expect("raised");
    assert!(src_of("Crop").unwrap().starts_with("pill-att://"));
    nothing_read_on(&mut mac).await;

    // The link away: refused at once for the thread and its helper, nothing
    // read anywhere (never the Mac beside it).
    drop(conn);
    wait_for("the dropped link to be seen", || !s.hub.nodes.outbox().connected(&link)).await;
    for (who, title) in [(&thread, "After"), (&helper, "Helper after")] {
        let why = said(&raise(who, title, "shots/hero.svg").await.unwrap().expect_err("refused"));
        assert!(why.contains(pill_hub::files::SANDBOX_AWAY) && why.contains("cloud sandbox"), "{why}");
        assert!(src_of(title).is_none());
    }
    nothing_read_on(&mut mac).await;
}

/// `integration_exec`'s `output_file` (`itm_01MAA7K4ER9VY41THFZS92WX0G`)
/// from a thread in a cloud sandbox of its own: the file is read, staged and
/// committed in that sandbox's own folder, over its link, never on an
/// owner's machine and with no earlier version kept aside; the studio runs
/// the program elsewhere and gives back its bytes; a failing run's output
/// lands too, said back by its path, size and hash, never inline. A
/// sandbox whose link says it saves no files writes none, and nothing runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_thread_writes_an_integrations_output_file_in_its_own_sandbox() {
    use base64::Engine as _;
    use pill_proto::integrations_exec::{
        IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunOutput, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE,
    };
    use pill_proto::node_files::{FileCommitOutcome, FileStageReply, FileStatReply, FileVersion};
    use pill_proto::wire::{FileCommitResult, FileStageResult, FileStatResult, WriteAuthority};
    use sha2::Digest as _;
    let mut m = setup_many("sandbox-output-file", &[("Mock Cloud", CLOUD)]).await;
    std::fs::write(m.provs[0].here.join("file-write"), "").unwrap();
    std::fs::write(m.provs[0].here.join("workspace-at"), "/srv/sbx/workspace\n").unwrap();
    let provider = m.provs[0].provider.id.clone();
    let studio_id = NodeId::parse("nod_01JD0000000000000000000072").unwrap();
    let key = "the-key-of-the-studio";
    m.member.done("node.pair", json!({ "id": studio_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];
    let mut studio = match common::StandIn::hello_full(&format!("ws://{}", m.hub.node_address()), studio_id.as_str(), key, None, false, &features).await {
        common::Greeted::Welcomed(stand, _) => stand,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let github = m.member.created("integration.connect", json!({ "integration_id": "github", "default_node": studio_id }));
    let signed = m.member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    // Signed in, as a check that passed would (a new one starts unchecked: itm_01MA7KBN3MNKNZXSTJW38FBPSA).
    common::signed_in(&m.hub, &signed).await;
    m.member.done("integration.update", json!({ "connection": github, "proxy_allowed": true }));
    m.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));

    let thread = thread_at(&mut m, "Builds", &format!("sandbox:{provider}"));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    turn_placed(&m.hub, &thread).await;

    for (n, (exit_code, len)) in [(0, 1024 * 1024 + 777), (3, 9)].into_iter().enumerate() {
        let bytes: Vec<u8> = (0..len).map(|i: usize| (i.wrapping_mul(131) ^ (i >> 7)) as u8).collect();
        let call = format!("out-{n}");
        let named = format!("dist/out-{n}.bin");
        conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: "integration_exec".into(), arguments: json!({ "integration": "github", "args": ["run", "download", "42"], "output_file": named }), at: now_ms() })).await;
        // Read in the sandbox's own folder, before anything runs.
        let stat = conn.until("the file's version", |f| if let HubFrame::FileStat(order) = f { Some(order.clone()) } else { None }).await;
        let resolved = format!("/srv/sbx/workspace/{named}");
        assert_eq!(stat.args.path, resolved);
        assert_eq!(stat.authority, WriteAuthority::Scoped { roots: vec!["/srv/sbx/workspace".into()], thread: Some(thread.clone()) });
        conn.send(&NodeFrame::FileStatResult(FileStatResult { id: stat.id.clone(), reply: Some(FileStatReply { path: resolved.clone(), version: FileVersion::absent(), writable: true, media_type: None, lease_epoch: None }), error: None })).await;
        // Run on the studio, its output given back as bytes.
        let order = studio.until("the studio's order", |f| if let HubFrame::Integration(order) = f { Some(order.clone()) } else { None }).await;
        let IntegrationOp::Exec { run, raw_stdout, .. } = &order.op else { panic!("{:?}", order.op) };
        assert!(*raw_stdout && run.proxied, "{:?}", order.op);
        let ran = IntegrationRunOutput { exit_code: Some(exit_code), stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)), stderr: "said\n".into(), duration_ms: 5, ..IntegrationRunOutput::default() };
        studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
        // Staged and committed over the sandbox's link.
        let mut kept = Vec::new();
        let commit = loop {
            let frame = conn
                .until("a stage or the commit", |f| match f {
                    HubFrame::FileStage(_) | HubFrame::FileCommit(_) => Some(f.clone()),
                    _ => None,
                })
                .await;
            match frame {
                HubFrame::FileStage(stage) => {
                    assert_eq!(stage.args.offset, kept.len() as u64);
                    kept.extend(base64::engine::general_purpose::STANDARD.decode(&stage.args.base64).unwrap());
                    let sha = stage.args.last.then(|| sha2::Sha256::digest(&kept).iter().map(|b| format!("{b:02x}")).collect::<String>());
                    let reply = FileStageReply { token: "fedcba9876543210fedcba9876543210".into(), received: kept.len() as u64, sha256: sha };
                    conn.send(&NodeFrame::FileStageResult(FileStageResult { id: stage.id.clone(), reply: Some(reply), error: None })).await;
                }
                HubFrame::FileCommit(commit) => break commit,
                _ => unreachable!(),
            }
        };
        assert!(commit.args.without_snapshot, "a sandbox keeps no earlier version aside");
        assert_eq!(commit.args.expected_version, Some(FileVersion::absent()));
        let sha: String = sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        let outcome = FileCommitOutcome::Committed { new_version: FileVersion { sha256: sha.clone(), size: bytes.len() as u64, mtime_ns: 1, exists: true }, snapshot_id: None, lease_epoch: commit.lease_epoch };
        conn.send(&NodeFrame::FileCommitResult(FileCommitResult { id: commit.id.clone(), outcome: Some(outcome), error: None })).await;
        assert_eq!(kept, bytes, "every byte, as given");
        let result = conn
            .until("the run's result", |f| match f {
                HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
                _ => None,
            })
            .await;
        assert_eq!(result.error, None, "{result:?}");
        let answer: serde_json::Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!((answer["output_file"].as_str(), answer["bytes"].as_u64(), answer["sha256"].as_str(), answer["exit_code"].as_i64()), (Some(resolved.as_str()), Some(len as u64), Some(sha.as_str()), Some(i64::from(exit_code))), "{answer}");
        assert!(answer.get("stdout").is_none(), "never inline: {answer}");
    }

    // A path that climbs out is refused before anything runs.
    let gone = tool_call(&mut conn, &thread, "out-relative-bad", "integration_exec", json!({ "integration": "github", "args": ["pr", "list"], "output_file": "../out.bin" })).await;
    assert!(gone.error.as_deref().is_some_and(|why| why.contains("`..`")), "{gone:?}");
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(tokio::time::timeout(Duration::from_millis(300), studio.until("an order it was never sent", |f| if let HubFrame::Integration(order) = f { Some(order.clone()) } else { None })).await.is_err(), "the studio runs nothing more");
}

/// `integration_exec`'s `input_files` (`itm_01MAV1TTW6DE80AX90GWEYV67J`)
/// from a thread in a cloud sandbox: read out of that sandbox's own folder,
/// over its link, dot folders and an empty file too, and given to the run on
/// the studio, at the same path or remapped; nothing outside the thread's
/// folder there is read. The sandbox away: refused, never read on an owner's
/// machine in its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_thread_gives_a_run_files_out_of_its_own_sandbox() {
    use pill_proto::integrations_exec::{
        IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunOutput, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_INPUT_FILES_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE,
    };
    let mut m = setup_many("sandbox-input-files", &[("Mock Cloud", CLOUD)]).await;
    let made = std::env::temp_dir().join(format!("pill-sandbox-input-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&made);
    let (work, beside) = (made.join("workspace"), made.join("beside"));
    common::made_under(&work, &[(".cloudflare/output/v1/config.json", b"{\"version\":3}"), (".cloudflare/output/v1/empty", b""), ("apps/analytics/.cloudflare/output/worker/index.js", b"export default {}")]);
    common::made_under(&beside, &[("secret", b"s")]);
    std::fs::write(m.provs[0].here.join("workspace-at"), format!("{}\n", work.display())).unwrap();
    let provider = m.provs[0].provider.id.clone();
    let studio_id = NodeId::parse("nod_01JD0000000000000000000074").unwrap();
    let key = "the-key-of-the-studio";
    m.member.done("node.pair", json!({ "id": studio_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_INPUT_FILES_FEATURE];
    let mut studio = match common::StandIn::hello_full(&format!("ws://{}", m.hub.node_address()), studio_id.as_str(), key, None, false, &features).await {
        common::Greeted::Welcomed(stand, _) => stand,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let cloudflare = m.member.created("integration.connect", json!({ "integration_id": "cloudflare", "default_node": studio_id }));
    let signed = m.member.created("integration.profile_add", json!({ "integration_id": "cloudflare", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    common::signed_in(&m.hub, &signed).await;
    m.member.done("integration.update", json!({ "connection": cloudflare, "proxy_allowed": true }));
    m.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "cloudflare", "all_profiles": true, "max_capability_tier": "standard" }));

    let thread = thread_at(&mut m, "Builds", &format!("sandbox:{provider}"));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let _seq = start_turn(&mut conn, &thread).await;
    turn_placed(&m.hub, &thread).await;

    for (n, (inputs, want)) in [
        (json!([".cloudflare/output"]), vec![(".cloudflare/output/v1/config.json", &b"{\"version\":3}"[..]), (".cloudflare/output/v1/empty", b"")]),
        (json!([{ "from": "apps/analytics/.cloudflare/output", "to": ".cloudflare/output" }]), vec![(".cloudflare/output/worker/index.js", &b"export default {}"[..])]),
    ]
    .into_iter()
    .enumerate()
    {
        let call = format!("in-{n}");
        conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: "integration_exec".into(), arguments: json!({ "integration": "cloudflare", "args": ["zones", "list"], "input_files": inputs }), at: now_ms() })).await;
        let gives = async {
            loop {
                let (done, answer) = conn
                    .until("a file asked for, or the run's result", |f| match f {
                        HubFrame::ToolResult(result) if result.call == call => Some((Some(result.clone()), None)),
                        f => common::reads_inputs(None, &thread, f).map(|answer| (None, Some(answer))),
                    })
                    .await;
                match (done, answer) {
                    (Some(result), _) => break result,
                    (_, Some(answer)) => conn.send(&answer).await,
                    _ => unreachable!(),
                }
            }
        };
        let runs = async {
            let order = studio.until("the studio's order", |f| if let HubFrame::Integration(order) = f { Some(order.clone()) } else { None }).await;
            let mut taken = common::InputsTaken::default();
            assert!(taken.take(&order.op).is_none(), "small: in the order itself");
            assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.proxied), "{:?}", order.op);
            let ran = IntegrationRunOutput { exit_code: Some(0), stdout: "ok".into(), ..IntegrationRunOutput::default() };
            studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
            taken.files
        };
        let (result, files) = tokio::join!(gives, runs);
        assert_eq!(result.error, None, "{result:?}");
        assert_eq!(files.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect::<Vec<_>>(), want);
        let answer: serde_json::Value = serde_json::from_str(&result.content).unwrap();
        let bytes: usize = want.iter().map(|(_, bytes)| bytes.len()).sum();
        assert_eq!((answer["staged_files"].as_u64(), answer["staged_bytes"].as_u64()), (Some(want.len() as u64), Some(bytes as u64)), "{answer}");
    }

    // Beside the thread's folder in its sandbox: the sandbox's own node holds
    // the read to what the hub said, and nothing runs.
    let call = "in-beside";
    conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.into(), thread: thread.clone(), tool: "integration_exec".into(), arguments: json!({ "integration": "cloudflare", "args": ["zones", "list"], "input_files": [{ "from": beside.to_str().unwrap(), "to": "x" }] }), at: now_ms() })).await;
    let refused = loop {
        let (done, answer) = conn
            .until("a file asked for, or the refusal", |f| match f {
                HubFrame::ToolResult(result) if result.call == call => Some((Some(result.clone()), None)),
                f => common::reads_inputs(None, &thread, f).map(|answer| (None, Some(answer))),
            })
            .await;
        match (done, answer) {
            (Some(result), _) => break result.error.expect("refused"),
            (_, Some(answer)) => conn.send(&answer).await,
            _ => unreachable!(),
        }
    };
    assert!(refused.contains("is not inside a place this request may read"), "{refused}");

    // Its link away: refused, and no machine of the owner's is asked.
    let link = conn.sandbox.clone();
    drop(conn);
    let refused = tokio::time::timeout(WITHIN, async {
        loop {
            let (_, error) = Box::pin(m.hub.tools.call_as_thread(&thread, &format!("in-away-{}", now_ms()), "integration_exec", json!({ "integration": "cloudflare", "args": ["zones", "list"], "input_files": [".cloudflare/output"] }))).await;
            let error = error.expect("refused");
            // Until the hub sees the link end, a read waits on it.
            if error.contains(pill_hub::files::SANDBOX_AWAY) {
                break error;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{link}: never said to be away"));
    assert!(refused.contains("`input_files`"), "{refused}");
    assert!(tokio::time::timeout(Duration::from_millis(300), studio.until("an order it was never sent", |f| matches!(f, HubFrame::Integration(_) | HubFrame::ListFolder(_) | HubFrame::ReadFile(_)).then_some(()))).await.is_err(), "the studio is asked for nothing");
    let _ = std::fs::remove_dir_all(&made);
}

/// A cloud sandbox whose link says nothing of saving files writes no
/// `output_file`: refused before anything runs, never on an owner's machine
/// in its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_that_saves_no_files_writes_no_output_file_and_runs_nothing() {
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE};
    let mut m = setup_many("sandbox-output-file-none", &[("Mock Cloud", CLOUD)]).await;
    let provider = m.provs[0].provider.id.clone();
    let studio_id = NodeId::parse("nod_01JD0000000000000000000073").unwrap();
    let key = "the-key-of-the-studio";
    m.member.done("node.pair", json!({ "id": studio_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];
    let mut studio = match common::StandIn::hello_full(&format!("ws://{}", m.hub.node_address()), studio_id.as_str(), key, None, false, &features).await {
        common::Greeted::Welcomed(stand, _) => stand,
        common::Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let github = m.member.created("integration.connect", json!({ "integration_id": "github", "default_node": studio_id }));
    let signed = m.member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    // Signed in, as a check that passed would (a new one starts unchecked: itm_01MA7KBN3MNKNZXSTJW38FBPSA).
    common::signed_in(&m.hub, &signed).await;
    m.member.done("integration.update", json!({ "connection": github, "proxy_allowed": true }));
    m.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    let thread = thread_at(&mut m, "Builds", &format!("sandbox:{provider}"));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let seq = start_turn(&mut conn, &thread).await;
    turn_placed(&m.hub, &thread).await;
    let said = tool_call(&mut conn, &thread, "out-none", "integration_exec", json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin" })).await;
    assert!(said.error.as_deref().is_some_and(|why| why.contains("before saving files")), "{said:?}");
    assert!(tokio::time::timeout(Duration::from_millis(300), studio.until("an order it was never sent", |f| if let HubFrame::Integration(order) = f { Some(order.clone()) } else { None })).await.is_err(), "the studio runs nothing");
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
}

/// A picture a cloud sandbox thread's reply names by a path in its sandbox
/// is kept once its turn ends, read on the sandbox's own link; with the
/// link away (the sandbox asleep or gone), a read of that path answers from
/// what was kept, as it did from the sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_threads_reply_pictures_are_kept_past_its_link() {
    /// The smallest PNG there is, with a little more after it.
    const SHOT: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, b's', b'b', b'x',
    ];
    let mut s = setup("sandbox-reply-pictures", false).await;
    let thread = thread_in(&mut s, "Shots");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Show me" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Here: ![Shot](shots/s.png)").await;
    let order = conn.until("the picture, read on the sandbox's link", file_read_of).await;
    assert!(order.path.ends_with("shots/s.png"), "{order:?}");
    assert_eq!(order.thread.as_ref(), Some(&thread));
    let piece = pill_proto::wire::FilePiece { id: order.id.clone(), path: order.path.clone(), offset: 0, size: SHOT.len() as u64, base64: Some(b64_encode(SHOT)), length: SHOT.len() as u64, ..Default::default() };
    conn.send(&NodeFrame::FilePiece(piece)).await;
    let said = |hub: &Hub| match hub.transcripts.read(&thread, last - 2, 1, false).unwrap().first().and_then(|p| p.entry.clone()) {
        Some(pill_proto::transcript::EntryBody::Text { text }) => text,
        other => panic!("{other:?}"),
    };
    let mut named = String::new();
    for _ in 0..300 {
        named = said(&s.hub);
        if named.contains("pill-att://") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(named.starts_with("Here: ![Shot](pill-att://att_"), "{named}");
    let link = s.hub.sandbox_links.binding(&thread).unwrap().link;
    drop(conn);
    wait_for("the sandbox's link, away", || !s.hub.nodes.outbox().connected(&link)).await;
    let files = s.hub.way.files().expect("the hub reads files").clone();
    let wanted = pill_proto::client::Wanted::File { node: None, place: None, project: None, path: "shots/s.png".into(), offset: 0, length: Some(1 << 20), thread: Some(thread.clone()) };
    let read = match files.read(&s.hub.record, wanted).await.expect("answered from what was kept") {
        pill_sync::Read::Piece(piece) => {
            assert_eq!(piece.error, None);
            match (piece.text, piece.base64) {
                (Some(text), _) => text.into_bytes(),
                (None, Some(b64)) => b64_decode(&b64).unwrap(),
                (None, None) => Vec::new(),
            }
        }
        _ => panic!("not a piece"),
    };
    assert_eq!(read, SHOT);
}

/// A stand-in for pill-router's grant broker that leases every lease asked
/// (`POST /v1/grants/antigravity`) the same account a moment after it is
/// asked, so leases asked at once overlap. Gives its address and the leases
/// it was asked for so far.
async fn lease_broker() -> (String, Arc<Mutex<usize>>) {
    lease_broker_held(Arc::default()).await
}

/// [`lease_broker`], answering no lease while `held` is locked.
async fn lease_broker_held(held: Arc<tokio::sync::Mutex<()>>) -> (String, Arc<Mutex<usize>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(0usize));
    let counted = asked.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let (counted, held) = (counted.clone(), held.clone());
            tokio::spawn(async move {
                let mut read = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    let Ok(n) = stream.read(&mut chunk).await else { return };
                    if n == 0 {
                        return;
                    }
                    read.extend_from_slice(&chunk[..n]);
                    if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let head = String::from_utf8_lossy(&read[..head_end]).to_string();
                let length: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                while read.len() < head_end + length {
                    let Ok(n) = stream.read(&mut chunk).await else { return };
                    if n == 0 {
                        break;
                    }
                    read.extend_from_slice(&chunk[..n]);
                }
                let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let (status, answer) = if head.starts_with("GET ") {
                    (404, json!({}))
                } else if path == "/v1/grants/antigravity" {
                    *counted.lock().unwrap() += 1;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    drop(held.lock().await);
                    (200, json!({ "account_id": "ag-1", "access_token": "ya29.boxed", "token_type": "Bearer", "expires_at_ms": now_ms() + 3_600_000, "project_id": "proj-1" }))
                } else {
                    (200, json!({ "ok": true }))
                };
                let answer = answer.to_string();
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (url, asked)
}

/// #44174 Review 1 P2-4 (c): an idle Antigravity thread's sandbox, its lease
/// taken back as it went to sleep, woken by the thread's next turn: its link
/// back holds no lease and its thread ran a turn a moment ago, yet no lease
/// is leased for it as it comes back (a cloud sandbox's link only for what
/// is live or open then): the waking turn leases once, with no second lease
/// asked beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_sandbox_woken_is_leased_once_by_the_turn_that_woke_it() {
    let (url, asked) = lease_broker().await;
    let settings = pill_hub::grant_broker::BrokerSettings { url: pill_hub::grant_broker::broker_url(&url).unwrap(), key: Some("hub-key".into()) };
    let mut m = setup_many_with("sandbox-agy-wake", &[("Mock Cloud", CLOUD)], |config| config.antigravity_grant_broker = Some(settings)).await;
    m.member.harness("antigravity");
    let thread = m.member.created("thread.create", json!({ "title": "Agy in a box", "harness": "antigravity" }));
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", m.provs[0].provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let leased = |turn: &StartTurn| matches!(&turn.auth, Some(pill_proto::wire::TurnAuth::Account { grant: Some(grant) }) if grant.account == "pill-router:ag-1");

    // Its first turn, leased once.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    assert!(leased(&turn), "{:?}", turn.auth);
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let seq = conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq).unwrap_or(0) + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, seq, started()))).await;
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(*asked.lock().unwrap(), 1);

    // Idle: asleep, its lease taken back and nothing left out.
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = m.hub.nodes.grants().expect("the hub has its grants");
    m.clock.advance(120_000);
    let links = m.hub.sandbox_links.clone();
    let (slept, _) = while_answering(&m.provs[0].here, conn, Duration::ZERO, true, links.reap_now()).await;
    assert_eq!(slept, 1);
    assert!(grants.held_of_node_for_tests(&link).0.is_empty(), "nothing out once asleep");
    assert!(!grants.lease_out(&link));

    // Its next turn wakes it: leased by that turn alone.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Once more" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    assert!(leased(&turn), "{:?}", turn.auth);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(*asked.lock().unwrap(), 2, "the waking turn's lease alone, none leased beside it as the link came back");
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let seq = conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq).unwrap_or(0) + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, seq, started()))).await;
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(*asked.lock().unwrap(), 2);
}

/// Waits until the record has `job` in `state`.
async fn job_until(hub: &Hub, job: &pill_proto::JobId, state: pill_proto::JobState) {
    let until = tokio::time::Instant::now() + WITHIN;
    while job_state(hub, job).await != state {
        assert!(tokio::time::Instant::now() < until, "job {job} never became {state:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A job started for a thread in its sandbox (its own machine's): told to
/// that sandbox's link. Its id.
async fn job_on(member: &mut Client, conn: &mut Conn, thread: &ThreadId) -> pill_proto::JobId {
    let job: pill_proto::JobId = member.created("job.start", json!({ "thread": thread, "command": "make", "notify_on_end": false })).parse().unwrap();
    let order = conn.until("the job", |f| if let HubFrame::RunJob(r) = f { Some(r.clone()) } else { None }).await;
    assert_eq!((order.job.clone(), &order.thread), (job.clone(), thread));
    job
}

/// A thread's idle sandbox with a job of its open (queued, then running in
/// it) is never put to sleep, however long it stays idle; the job's end is
/// use, so the reaper's look right after it (before the wake its end sends)
/// leaves it awake; idle from then, it sleeps as any does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_open_for_a_thread_keeps_its_sandbox_awake_and_its_end_starts_its_idle_time_again() {
    use pill_proto::wire::{JobOut, JobOutKind};
    let mut s = setup_idle("sandbox-job-awake", 60_000).await;
    let (thread, mut conn) = ran_once(&mut s, "Runs a job").await;
    let job = job_on(&mut s.member, &mut conn, &thread).await;
    let b = s.hub.sandbox_links.binding(&thread).unwrap();
    assert!(s.hub.sandbox_links.link_has_active_local_job(&b).await, "queued");
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "never put to sleep while its job is queued");

    conn.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    job_until(&s.hub, &job, pill_proto::JobState::Running).await;
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "nor while it runs");
    assert_eq!(state(&s, &thread), BindingState::Running);
    assert!(lines(&s.here.join("stops")).is_empty());

    conn.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    job_until(&s.hub, &job, pill_proto::JobState::Done).await;
    assert!(!s.hub.sandbox_links.link_has_active_local_job(&b).await, "ended");
    assert_eq!(s.hub.sandbox_links.reap_now().await, 0, "its end is use: awake for the wake it sends");
    assert_eq!(state(&s, &thread), BindingState::Running);
    s.clock.advance(61_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1, "idle since its end: asleep");
    assert_eq!(state(&s, &thread), BindingState::Sleeping);
    conn.closed().await;
}

/// A wake at a full provider never puts to sleep a sandbox with a job of
/// its thread open, however long idle: the next idle one goes instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_out_of_room_never_puts_a_sandbox_with_a_job_open_to_sleep() {
    let mut s = setup("sandbox-full-job", true).await;
    let (a, mut conn_a) = ran_once(&mut s, "A").await;
    let a_box = conn_a.sandbox.clone();
    s.clock.advance(120_000);
    assert_eq!(s.hub.sandbox_links.reap_now().await, 1);
    conn_a.closed().await;
    // B, the oldest, has a job open; C is idle.
    let (b, mut conn_b) = ran_once(&mut s, "B").await;
    let _job = job_on(&mut s.member, &mut conn_b, &b).await;
    s.clock.advance(60_000);
    let (c, mut conn_c) = ran_once(&mut s, "C").await;
    s.clock.advance(10_000);
    let c_box = conn_c.sandbox.clone();
    std::fs::write(s.here.join("max-running"), "2").unwrap();

    let woken = s.hub.sandbox_links.wake_sandbox(&s.provider, &a_box).await;
    assert_eq!(woken, Some(Ok("running".to_owned())));
    let conn_a = s.sandboxd.next().await;
    conn_c.closed().await;
    assert_eq!(lines(&s.here.join("stops")), vec![a_box.clone(), c_box], "C put to sleep for A; B, with its job open, never");
    assert_eq!((state(&s, &a), state(&s, &b), state(&s, &c)), (BindingState::Running, BindingState::Running, BindingState::Sleeping));
    assert!(s.hub.nodes.outbox().connected(&s.hub.sandbox_links.binding(&b).unwrap().link), "B's job goes on");
    drop((conn_a, conn_b));
}

/// A project thread whose own repository could never be seeded (here: its
/// address on another forge than its Git account's, as its claimed item
/// names it; or holding a key) is said at once, planned from the record
/// before any sandbox is made: none is made, nor tried elsewhere, and the
/// reason names the repository, never its key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_own_repository_that_could_never_be_seeded_is_said_before_any_sandbox_is_made() {
    let mut s = setup("sandbox-seed-required", true).await;
    let key = "ghp_seedKeyNeverSaid9";
    s.hub.keys.put_secret("git:repo-key", key, now_ms()).unwrap();
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:repo-key" } }));
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    let off = "https://elsewhere.invalid/acme/site";
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": off, "git_account": account }] }));
    // No target of its own: nothing wakes it but this.
    let thread = ThreadId::parse(&s.member.created("thread.create", json!({ "title": "Build", "harness": "a-harness", "project": project }))).unwrap();
    let opts = EnsureOpts { contact: false, project: Some(project.clone()), image: None };
    let why = s.hub.sandbox_links.ensure_ready(&thread, std::slice::from_ref(&s.provider), opts.clone()).await.expect_err("never made ready");
    assert!(why.contains(off) && why.contains("cannot be seeded") && why.contains("not on its forge"), "{why}");
    assert!(!why.contains(key), "{why}");
    assert!(lines(&s.here.join("created-args")).is_empty(), "no sandbox made for it, nor destroyed again at every try");
    assert!(lines(&s.here.join("destroyed")).is_empty());
    assert!(s.hub.sandbox_links.binding(&thread).is_none(), "nothing bound");

    // The repository its claimed item names is the one required, before
    // the project's first.
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }, { "repo": "https://elsewhere.invalid/acme/docs", "git_account": account }] }));
    let claimed = ThreadId::parse(&s.member.created("thread.create", json!({ "title": "Docs", "harness": "a-harness", "project": project }))).unwrap();
    s.member.done("item.file", json!({ "project": project, "title": "Write the docs", "repo": "https://elsewhere.invalid/acme/docs", "auto_dispatch": false, "claim": { "thread": claimed, "lease": 3_600_000 } }));
    let why = s.hub.sandbox_links.ensure_ready(&claimed, std::slice::from_ref(&s.provider), opts.clone()).await.expect_err("never made ready");
    assert!(why.contains("https://elsewhere.invalid/acme/docs") && why.contains("cannot be seeded"), "its item's repository, required: {why}");

    // Its address holding a key: said with neither user nor key.
    let db = rusqlite::Connection::open(s.hub.config.record_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute("UPDATE r_project SET body = json_set(body, '$.settings.repos', json(?1)) WHERE id = ?2", rusqlite::params![json!([{ "repo": "https://x-access-token:ghp_LEAK@github.com/acme/site", "git_account": account }]).to_string(), project]).unwrap();
    let why = s.hub.sandbox_links.ensure_ready(&thread, std::slice::from_ref(&s.provider), opts).await.expect_err("never made ready");
    assert!(why.contains("github.com/acme/site") && why.contains("cannot be seeded"), "{why}");
    assert!(!why.contains("ghp_LEAK") && !why.contains("x-access-token"), "{why}");
    assert!(lines(&s.here.join("created-args")).is_empty());
}

/// A fresh sandbox the thread's own repository could not be seeded into
/// for the sandbox's own doing (its workspace could not be made) is let go
/// at once and the next provider is tried; with none left, why each failed
/// is said. Its server is started and reached while it is seeded, so it may
/// have been dialled by then: it is never the thread's, nor given a turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_sandbox_that_fails_its_seeding_is_let_go_and_the_next_provider_tried() {
    let mut m = setup_many("sandbox-seed-failover", &[("Lab Sandbox", CLOUD), ("Mock Cloud", CLOUD)]).await;
    m.hub.keys.put_secret("git:repo-key", "ghp_seedKeyNeverSaid9", now_ms()).unwrap();
    let account = m.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:repo-key" } }));
    let project = m.member.created("project.create", json!({ "name": "Site" }));
    m.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let thread = ThreadId::parse(&m.member.created("thread.create", json!({ "title": "Build", "harness": "a-harness", "project": project }))).unwrap();
    // Neither stand-in says where its workspace is: each fails to make it,
    // before anything is cloned.
    let providers: Vec<SandboxProvider> = m.provs.iter().map(|p| p.provider.clone()).collect();
    let why = m.hub.sandbox_links.ensure_ready(&thread, &providers, EnsureOpts { contact: false, project: Some(project), image: None }).await.expect_err("never made ready");
    assert!(why.contains("Lab Sandbox") && why.contains("Mock Cloud") && why.contains("its workspace could not be made"), "{why}");
    assert!(!why.contains("ghp_seedKeyNeverSaid9"), "{why}");
    assert_eq!(why.matches("its workspace could not be made").count(), 2, "each says that, never that its server was not reached: {why}");
    assert!(m.hub.sandbox_links.binding(&thread).is_none() && m.hub.sandbox_links.live(&thread).is_none(), "neither is the thread's");
    for p in &mut m.provs {
        assert_eq!(lines(&p.here.join("created-args")).len(), 1, "{}: made once", p.provider.name);
        assert_eq!(lines(&p.here.join("destroyed")).len(), 1, "{}: let go at once", p.provider.name);
        // One reached all the same was closed, with nothing asked of it.
        while let Ok(mut conn) = p.sandboxd.conns.try_recv() {
            let ended = loop {
                match conn.next().await {
                    Ok(frame) => assert!(!matches!(frame, HubFrame::CreateThread(_) | HubFrame::StartTurn(_)), "{}: given a turn", p.provider.name),
                    Err(why) => break why,
                }
            };
            assert!(ended.starts_with("closed"), "{}: {ended}", p.provider.name);
        }
    }
}

/// A thread in a cloud sandbox saves a kept file into its sandbox's
/// workspace on its link alone, under the thread's authority over that
/// workspace and keeping nothing aside (`without_snapshot`), a path not
/// absolute in the workspace; its saves on the owner's machines are still
/// refused ([`pill_hub::file_write::Writes::acquire_lease`]).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_thread_saves_a_kept_file_into_its_workspace_on_its_link_alone() {
    use pill_proto::node_files::{FileCommitOutcome, FileStageReply, FileStatReply, FileVersion};
    use pill_proto::wire::{FileCommitResult, FileStageResult, FileStatResult, WriteAuthority};
    const WS: &str = "/srv/sbx/workspace";
    let mut s = setup("sandbox-save-to-folder", false).await;
    std::fs::write(s.here.join("file-write"), "").unwrap();
    std::fs::write(s.here.join("workspace-at"), format!("{WS}\n")).unwrap();
    let thread = thread_in(&mut s, "Gatherer");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = s.hub.sandbox_links.binding(&thread).unwrap().link;
    assert_eq!(s.hub.sandbox_links.workspace_of(&thread).as_deref(), Some(WS));

    // The owner's machines: still refused it, as ever.
    let files = s.hub.nodes.files();
    let refused = files.writes().acquire_lease(&s.hub.record, Some(s.hub.way.as_ref()), &pill_proto::Actor::Thread { thread: thread.clone() }, pill_proto::node_files::FileStatArgs { path: "a.bin".into(), ..Default::default() }).await.unwrap_err();
    assert!(refused.message.contains("isolated"), "{}", refused.message);

    let stores = pill_hub::attachments::Stores::under(&s.hub.config.data);
    let bytes: Vec<u8> = (0..1_500_000usize).map(|n| (n % 253) as u8).collect();
    let kept = pill_hub::attachments::keep_upload(&stores, &bytes, Some("clip.bin"), Some("application/octet-stream"), now_ms()).unwrap();
    conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "s1".into(), thread: thread.clone(), tool: "attachment_save".into(), arguments: json!({ "attachment": kept.id, "to": "out/clip.bin" }), at: now_ms() })).await;
    let mut staged: Vec<u8> = Vec::new();
    let mut stages = 0;
    let result = loop {
        let frame = conn.until("the save's orders", |f| match f {
            HubFrame::FileStat(_) | HubFrame::FileStage(_) | HubFrame::FileCommit(_) | HubFrame::FileAbortStages(_) => Some(f.clone()),
            HubFrame::ToolResult(r) if r.call == "s1" => Some(f.clone()),
            _ => None,
        }).await;
        match frame {
            HubFrame::FileStat(order) => {
                assert_eq!(order.args.path, format!("{WS}/out/clip.bin"));
                assert_eq!(order.authority, WriteAuthority::Scoped { roots: vec![WS.to_owned()], thread: Some(thread.clone()) });
                let version = FileVersion { sha256: String::new(), size: 0, mtime_ns: 0, exists: false };
                conn.send(&NodeFrame::FileStatResult(FileStatResult { id: order.id, reply: Some(FileStatReply { path: order.args.path, version, writable: true, media_type: None, lease_epoch: None }), error: None })).await;
            }
            HubFrame::FileStage(order) => {
                stages += 1;
                staged.extend(pill_hub::pictures::base64_decode(&order.args.base64).unwrap());
                conn.send(&NodeFrame::FileStageResult(FileStageResult { id: order.id, reply: Some(FileStageReply { token: "b".repeat(32), received: staged.len() as u64, sha256: order.args.sha256 }), error: None })).await;
            }
            HubFrame::FileCommit(order) => {
                assert!(order.args.without_snapshot, "a sandbox's files are its own: nothing kept aside");
                assert_eq!(order.authority, WriteAuthority::Scoped { roots: vec![WS.to_owned()], thread: Some(thread.clone()) });
                let new_version = FileVersion { sha256: String::new(), size: staged.len() as u64, mtime_ns: 1, exists: true };
                conn.send(&NodeFrame::FileCommitResult(FileCommitResult { id: order.id, outcome: Some(FileCommitOutcome::Committed { new_version, snapshot_id: None, lease_epoch: order.lease_epoch }), error: None })).await;
            }
            HubFrame::FileAbortStages(order) => panic!("a save given up: {order:?}"),
            HubFrame::ToolResult(result) => break result,
            _ => unreachable!(),
        }
    };
    assert_eq!(result.error, None, "{}", result.content);
    let said: serde_json::Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!(said["path"], format!("{WS}/out/clip.bin"));
    assert_eq!(said["bytes"], bytes.len() as u64);
    assert_eq!(staged, bytes);
    assert_eq!(stages, 2, "two chunks of at most 1 MiB");
    assert!(s.hub.nodes.is_sandbox_link(&link));
    assert_eq!(node_rows(&s.hub).await, 0, "never a machine of the owner's");
}

/// A thread in a cloud sandbox whose server is from before saving files
/// (its hello says no `file-write`) saves nothing, by `attachment_save` or
/// `files_save_from_node`: refused before any byte is read, no version
/// asked of its link, nothing staged or committed there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_from_before_saving_files_saves_nothing() {
    const WS: &str = "/srv/sbx/workspace";
    let mut s = setup("sandbox-save-legacy", false).await;
    std::fs::write(s.here.join("workspace-at"), format!("{WS}\n")).unwrap();
    let thread = thread_in(&mut s, "Gatherer");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let stores = pill_hub::attachments::Stores::under(&s.hub.config.data);
    let kept = pill_hub::attachments::keep_upload(&stores, &[7u8; 4096], Some("clip.bin"), Some("application/octet-stream"), now_ms()).unwrap();
    for (call, tool, arguments) in [
        ("l1", "attachment_save", json!({ "attachment": kept.id, "to": "out/clip.bin" })),
        ("l2", "files_save_from_node", json!({ "node": "hub", "path": kept.path, "to": "out/clip.bin" })),
    ] {
        conn.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
        let result = conn
            .until("the save's answer", |f| match f {
                HubFrame::FileStat(_) | HubFrame::FileStage(_) | HubFrame::FileCommit(_) | HubFrame::FileAbortStages(_) | HubFrame::ReadFile(_) => panic!("{tool}: asked of its link: {f:?}"),
                HubFrame::ToolResult(r) if r.call == call => Some(r.clone()),
                _ => None,
            })
            .await;
        let said = result.error.unwrap_or_default();
        assert!(said.contains("from before saving files"), "{tool}: {said}");
    }
    assert_eq!(node_rows(&s.hub).await, 0, "never a machine of the owner's");
}

/// #44174 follow-up: a hub that restarts while an idle Antigravity thread's
/// running sandbox holds work in the background (no turn open or handed,
/// its harness's own agents asking the model with its lease) reaches the
/// sandbox again by itself, as it does one with a turn open; and once its
/// link back says that work is held, a lease is leased and pushed to it at
/// once (asked of the broker once), never left to lapse until a turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_holding_background_work_when_the_hub_restarts_is_reached_again_and_leased() {
    let (url, asked) = lease_broker().await;
    let settings = pill_hub::grant_broker::BrokerSettings { url: pill_hub::grant_broker::broker_url(&url).unwrap(), key: Some("hub-key".into()) };
    let mut m = setup_many_with("sandbox-agy-held-work", &[("Mock Cloud", CLOUD)], |config| config.antigravity_grant_broker = Some(settings)).await;
    m.member.harness("antigravity");
    let thread = m.member.created("thread.create", json!({ "title": "Agy at work", "harness": "antigravity" }));
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", m.provs[0].provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let held_work = |thread: &ThreadId, at: i64| {
        NodeFrame::State(pill_proto::wire::StateFrame { thread: thread.clone(), state: pill_proto::wire::LiveState::Warm, at, last_seq: 0, holds_work: true, holds_background: true })
    };

    // Its turn, leased once; ended, its harness's work goes on behind it.
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let seq = conn.have.iter().find(|a| a.thread == thread).map(|a| a.seq).unwrap_or(0) + 1;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, seq, started()))).await;
    let last = end_turn(&mut conn, &thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    conn.send(&held_work(&thread, 1)).await;
    let id = thread.clone();
    let mut kept = false;
    for _ in 0..100 {
        let id = id.clone();
        kept = m.hub.record.read(move |s| Ok(s.find::<pill_proto::Thread>(id.as_str())?.is_some_and(|row| row.holds_work))).await.unwrap();
        if kept {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(kept, "the record keeps that its work is held");
    assert_eq!(*asked.lock().unwrap(), 1);
    let sandbox = conn.sandbox.clone();

    // Restarted: nothing of the lease is held. Reached again with no turn.
    let mut m = m.restart().await;
    drop(conn);
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox, "the same sandbox, reached again");
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = m.hub.nodes.grants().expect("the hub has its grants");
    assert!(!grants.lease_out(&link), "nothing out before it says its work");

    // Its link says its work is held: a lease is pushed, asked once.
    conn.send(&held_work(&thread, 2)).await;
    let grant = conn
        .until("a lease pushed", |f| match f {
            HubFrame::Grant(grant) if !grant.revoked => Some(grant.clone()),
            HubFrame::StartTurn(turn) => panic!("a turn handed: {}", turn.id),
            _ => None,
        })
        .await;
    assert_eq!(grant.account, "pill-router:ag-1");
    assert!(grants.lease_out(&link));
    // Said again: nothing more is asked of the broker.
    conn.send(&held_work(&thread, 3)).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(*asked.lock().unwrap(), 2, "asked exactly once after the restart");
}

/// A thread's sandbox's word that its harness holds work in the background
/// (subagents, commands that wake it) with no turn running.
fn held_work_frame(thread: &ThreadId, at: i64) -> NodeFrame {
    NodeFrame::State(pill_proto::wire::StateFrame { thread: thread.clone(), state: pill_proto::wire::LiveState::Warm, at, last_seq: 0, holds_work: true, holds_background: true })
}

/// `thread` (whose target is the first provider) runs a turn that ends,
/// and its sandbox then says its harness holds work in the background,
/// which the record keeps. Its sandbox's connection.
async fn holding_work_after_a_turn(m: &mut Many, thread: &ThreadId) -> Conn {
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[0].sandboxd.next().await;
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    let seq = conn.have.iter().find(|a| &a.thread == thread).map(|a| a.seq).unwrap_or(0) + 1;
    conn.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    let last = end_turn(&mut conn, thread, seq).await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    conn.send(&held_work_frame(thread, 1)).await;
    let until = tokio::time::Instant::now() + WITHIN;
    loop {
        let id = thread.clone();
        if m.hub.record.read(move |s| Ok(s.find::<pill_proto::Thread>(id.as_str())?.is_some_and(|row| row.holds_work))).await.unwrap() {
            return conn;
        }
        assert!(tokio::time::Instant::now() < until, "the record keeps that its work is held");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// #44174 Review 1 P1-1: a hub restarted while an idle thread's running
/// sandbox held work in the background (no turn open or handed) only
/// connects to it again. One gone at its provider is never made again, and
/// one stopped there is never woken: no turn of the thread's runs, so no
/// sandbox is made or woken to sit unused (HC-R2 FU-2 R2). Its binding is
/// left as it is, for the reaper and the thread's next turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_holding_background_work_that_cannot_be_connected_after_a_restart_is_never_made_again_nor_woken() {
    for (name, gone) in [("sandbox-held-work-gone", true), ("sandbox-held-work-stopped", false)] {
        let mut m = setup_many(name, &[("Mock Cloud", CLOUD)]).await;
        let provider = m.provs[0].provider.clone();
        let here = m.provs[0].here.clone();
        let thread = thread_at(&mut m, "Held work", &format!("sandbox:{}", provider.id));
        let conn = holding_work_after_a_turn(&mut m, &thread).await;
        let sandbox = conn.sandbox.clone();
        assert_eq!(lines(&here.join("created-args")).len(), 1, "{name}");
        let dir = here.join("boxes").join(&sandbox);
        if gone {
            std::fs::remove_dir_all(&dir).unwrap();
        } else {
            std::fs::write(dir.join("state"), "stopped\n").unwrap();
            std::fs::write(dir.join("no-endpoint"), "").unwrap();
        }

        let m = m.restart().await;
        drop(conn);
        // Ample for a remake or a wake (each well under a second here).
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(lines(&here.join("created-args")).len(), 1, "{name}: never made again");
        assert!(lines(&here.join("resumes")).is_empty(), "{name}: never woken");
        let b = m.hub.sandbox_links.binding(&thread).expect("its binding is kept");
        assert_eq!((b.sandbox_id.as_str(), b.state), (sandbox.as_str(), BindingState::Running), "{name}: left as it is");
        assert!(m.hub.sandbox_links.live(&thread).is_none(), "{name}");
    }
}

/// A hub started again on sandboxes idle far past their bound, each holding
/// work in the background, with a reaper that looks at once and all the
/// time: each is reached again before the reaper may take it, so none is
/// put to sleep, and reached, its idle time starts again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sandboxes_holding_background_work_are_reached_again_after_a_restart_before_the_reaper_takes_them() {
    let mut m = setup_many("sandbox-held-work-reaper", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let here = m.provs[0].here.clone();
    let mut held = Vec::new();
    for n in 0..3 {
        let thread = thread_at(&mut m, &format!("Held work {n}"), &at);
        let conn = holding_work_after_a_turn(&mut m, &thread).await;
        held.push((thread, conn));
    }

    m.clock.advance(13 * 3_600_000);
    m.config.sandbox_check_ms = 5;
    let mut m = m.restart().await;
    let links = m.hub.sandbox_links.clone();
    let mut reached = Vec::new();
    for _ in &held {
        reached.push(m.provs[0].sandboxd.next().await);
    }
    for (thread, before) in &held {
        assert!(reached.iter().any(|conn| conn.sandbox == before.sandbox), "the same sandbox, reached again");
        wait_for("its reach to end", || !links.is_recovering(thread)).await;
    }
    // Ample for the reaper to look many times more.
    tokio::time::sleep(Duration::from_millis(500)).await;
    for (thread, _) in &held {
        assert_eq!(links.binding(thread).unwrap().state, BindingState::Running);
        assert!(links.live(thread).is_some());
    }
    assert!(lines(&here.join("stops")).is_empty(), "none put to sleep");
}

/// A clock each reading of which is later than the one before, by whomever
/// it is read: what was noted first has the earlier time.
struct Ticking(std::sync::atomic::AtomicI64);

impl pill_hub::clock::Clock for Ticking {
    fn now(&self) -> pill_proto::Millis {
        self.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel)
    }
}

/// A hub starts in this order: every sandbox to be reached again is marked,
/// the jobs a stopped hub left are swept (one of them may make room for a
/// wake), the marked ones are reached, and the reaper starts. Told from when
/// each was done, on a clock that never gives a time twice, never from a
/// race one of them may win: any two of them swapped fail this every time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_marks_those_to_be_reached_again_before_it_sweeps_jobs_and_starts_the_reaper() {
    use pill_hub::clock::Clock as _;
    use pill_proto::wire::{JobOut, JobOutKind};
    let mut m = setup_many("sandbox-start-order", &[("Mock Cloud", CLOUD)]).await;
    let at = format!("sandbox:{}", m.provs[0].provider.id);
    let thread = thread_at(&mut m, "Held work", &at);
    let mut before = holding_work_after_a_turn(&mut m, &thread).await;
    // Left open by the hub that stops, asked to stop and its sandbox never
    // saying it did: the sweep of the next one ends it.
    let job = job_on(&mut m.member, &mut before, &thread).await;
    before.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    job_until(&m.hub, &job, pill_proto::JobState::Running).await;
    m.member.done("job.stop", json!({ "job": job }));
    assert_eq!(job_state(&m.hub, &job).await, pill_proto::JobState::Running, "asked to stop, open still");

    let Many { _scratch, config, hub, clock, member, mut provs, .. } = m;
    drop(member);
    hub.stop().await;
    let hub = Hub::start(config, Arc::new(Ticking(clock.now().into()))).await.unwrap();

    let id = job.clone();
    let row = hub.record.read(move |s| s.find::<pill_proto::Job>(id.as_str())).await.unwrap().unwrap();
    assert_eq!((row.state, row.log.as_deref()), (pill_proto::JobState::Stopped, Some("Stopped by the member")));
    let swept = row.ended.expect("ended by the sweep");
    let order = hub.sandbox_links.start_order_for_tests();
    let (marked, reaching, reaping) = (order.marked.expect("marked"), order.reaching.expect("reached"), order.reaping.expect("reaped"));
    assert!(marked < swept, "marked before the jobs are swept: {order:?}, swept at {swept}");
    assert!(swept < reaching, "reached once the jobs are swept: {order:?}, swept at {swept}");
    assert!(reaching < reaping, "reached before the reaper starts: {order:?}");

    let conn = provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, before.sandbox, "the same sandbox, reached again");
}

/// #44174 Review 1 P2-2: a thread whose last turn ran more than twelve
/// hours ago (the lease upkeep's idle bound) is never leased for again as
/// its sandbox, reached again after a restart, says it holds work in the
/// background: its idle bound counts from that last turn, never from the
/// frame, so a reconnect or a restart never starts it afresh. Its next
/// turn leases as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_holding_background_work_idle_past_the_bound_is_not_leased_after_a_restart() {
    let (url, asked) = lease_broker().await;
    let settings = pill_hub::grant_broker::BrokerSettings { url: pill_hub::grant_broker::broker_url(&url).unwrap(), key: Some("hub-key".into()) };
    let mut m = setup_many_with("sandbox-agy-held-work-idle", &[("Mock Cloud", CLOUD)], |config| config.antigravity_grant_broker = Some(settings)).await;
    m.member.harness("antigravity");
    let thread = m.member.created("thread.create", json!({ "title": "Agy idle", "harness": "antigravity" }));
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", m.provs[0].provider.id) }));
    let thread = ThreadId::parse(&thread).unwrap();
    let conn = holding_work_after_a_turn(&mut m, &thread).await;
    assert_eq!(*asked.lock().unwrap(), 1, "its turn's lease");
    let sandbox = conn.sandbox.clone();

    // Thirteen hours on, the hub restarts; the sandbox is reached again.
    m.clock.advance(13 * 3_600_000);
    let mut m = m.restart().await;
    drop(conn);
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(conn.sandbox, sandbox);
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = m.hub.nodes.grants().expect("the hub has its grants");

    // It says its work is held, again and again: nothing is leased.
    for at in 2..5 {
        conn.send(&held_work_frame(&thread, at)).await;
    }
    let pushed = tokio::time::timeout(Duration::from_millis(1_500), conn.until("a lease pushed", |f| matches!(f, HubFrame::Grant(g) if !g.revoked).then_some(()))).await;
    assert!(pushed.is_err(), "no lease pushed for work idle past the bound");
    assert_eq!(*asked.lock().unwrap(), 1, "the broker never asked");
    assert!(!grants.lease_out(&link));
}

/// An Antigravity thread whose target is the first provider (Mock Cloud),
/// on a hub leasing Antigravity's account from the broker at `url`.
async fn antigravity_in_a_sandbox(name: &str, url: &str) -> (Many, ThreadId) {
    let settings = pill_hub::grant_broker::BrokerSettings { url: pill_hub::grant_broker::broker_url(url).unwrap(), key: Some("hub-key".into()) };
    let mut m = setup_many_with(name, &[("Mock Cloud", CLOUD)], |config| config.antigravity_grant_broker = Some(settings)).await;
    m.member.harness("antigravity");
    let thread = m.member.created("thread.create", json!({ "title": "Agy at work", "harness": "antigravity" }));
    m.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", m.provs[0].provider.id) }));
    (m, ThreadId::parse(&thread).unwrap())
}

/// Antigravity put on an API provider that is not there: each of its turns
/// is refused.
fn antigravity_on_a_provider_gone() -> pill_proto::Routing {
    let mut routing = pill_proto::Routing::default();
    routing.harnesses.insert("antigravity".into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::Api, provider: Some("Gone".into()) });
    routing
}

/// #44174 residuals Review 2 r3 (a): a thread's sandbox whose Antigravity
/// lease was taken back (the upkeep, its node idle past the bound; or a
/// refused turn) says, again and again, that its harness holds work in the
/// background: no lease is leased for it as it says so (the runner's State
/// path), and the broker is never asked, until it is welcomed again or a
/// turn leases.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_saying_its_work_after_its_lease_was_taken_back_is_never_leased_for_it() {
    use pill_hub::clock::Clock as _;
    for (name, idle) in [("sandbox-agy-held-work-idle-back", true), ("sandbox-agy-held-work-refused-back", false)] {
        let (url, asked) = lease_broker().await;
        let (mut m, thread) = antigravity_in_a_sandbox(name, &url).await;
        let mut conn = holding_work_after_a_turn(&mut m, &thread).await;
        assert_eq!(*asked.lock().unwrap(), 1, "{name}: its turn's lease");
        let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
        let grants = m.hub.nodes.grants().expect("the hub has its grants");
        assert!(grants.lease_out(&link), "{name}");

        let now = m.clock.now();
        if idle {
            // The upkeep, looking at it past the idle bound.
            let frames = grants.keep_up(None, &pill_proto::Routing::default(), &[], now + 13 * 3_600_000).await;
            assert!(frames.iter().any(|(n, f)| n == &link && matches!(f, HubFrame::Grant(g) if g.revoked && g.harness == "antigravity")), "{name}: taken back");
        } else {
            let (auth, back) = grants.for_turn(None, &link, "antigravity", &antigravity_on_a_provider_gone(), &[], pill_hub::grants::TurnOf::default(), now).await;
            assert!(auth.is_err(), "{name}: refused: {auth:?}");
            assert!(back.is_some_and(|g| g.revoked && g.harness == "antigravity"), "{name}: taken back");
        }
        assert!(!grants.lease_out(&link) && grants.lease_taken_back(&link), "{name}");

        // Its work said held, again and again, a moment after its turn
        // (well inside the idle bound by the runner's clock): nothing leased.
        for at in 2..5 {
            conn.send(&held_work_frame(&thread, at)).await;
        }
        let pushed = tokio::time::timeout(Duration::from_millis(1_500), conn.until("a lease pushed", |f| matches!(f, HubFrame::Grant(g) if !g.revoked).then_some(()))).await;
        assert!(pushed.is_err(), "{name}: no lease pushed after the take-back");
        assert_eq!(*asked.lock().unwrap(), 1, "{name}: the broker never asked again");
        assert!(!grants.lease_out(&link), "{name}");
    }
}

/// #44174 residuals Review 2 r2 and r3 (b): an idle Antigravity thread's
/// sandbox, asleep, is woken for the thread's next turn and says its harness
/// holds work while that turn still waits for it (`sandbox_said`, its link
/// up and the runner not yet told it is ready), then as each order after is
/// answered, while the turn waits for its lease (the node's turn). The
/// waking turn leases once; no lease is leased beside it for the work said
/// held. The first window is held open here (the thread's lock held, its
/// binding not yet marked running), never left to a race.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_woken_sandbox_saying_its_work_before_its_turn_is_leased_is_leased_once() {
    let (url, asked) = lease_broker().await;
    let (mut m, thread) = antigravity_in_a_sandbox("sandbox-agy-wake-held-work", &url).await;
    let conn = holding_work_after_a_turn(&mut m, &thread).await;
    assert_eq!(*asked.lock().unwrap(), 1, "its turn's lease");
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = m.hub.nodes.grants().expect("the hub has its grants");

    // Idle: asleep, its lease taken back and nothing left out.
    m.clock.advance(120_000);
    let links = m.hub.sandbox_links.clone();
    let (slept, _) = while_answering(&m.provs[0].here, conn, Duration::ZERO, true, links.reap_now()).await;
    assert_eq!(slept, 1);
    assert!(!grants.lease_out(&link));
    assert!(!grants.revoking(&link), "its take-back ended");

    // Reached again, its link up with nothing leased for it, and its next
    // turn waiting for it still: the wake's end, held.
    let provider = m.provs[0].provider.clone();
    links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default()).await.expect("woken");
    let mut conn = m.provs[0].sandboxd.next().await;
    m.hub.settle().await;
    let waking = links.hold_for_tests(&thread).await;
    let running = links.binding(&thread).unwrap();
    assert_eq!((&running.link, running.state), (&link, BindingState::Running));
    links.put_binding_for_tests(&pill_hub::sandbox_links::Binding { state: BindingState::Waking, ..running.clone() }).unwrap();
    m.member.done("thread.send", json!({ "thread": thread, "text": "Once more" }));
    wait_for("the turn said to wait for its sandbox to wake", || m.member.thread(thread.as_str()).0["sandbox_status"] == "waking").await;

    // Its work said held meanwhile, again and again: nothing leased for it.
    let mut at = 2;
    for _ in 0..3 {
        conn.send(&held_work_frame(&thread, at)).await;
        at += 1;
    }
    let begun = tokio::time::timeout(Duration::from_millis(1_500), conn.until("a lease or the turn", |f| matches!(f, HubFrame::StartTurn(_) | HubFrame::Grant(_)).then(|| format!("{f:?}")))).await;
    assert!(begun.is_err(), "nothing leased or run while the turn waits for its sandbox: {begun:?}");
    assert_eq!(*asked.lock().unwrap(), 1, "the broker not asked for the work said held while the turn waits for its sandbox");
    assert_eq!(m.member.thread(thread.as_str()).0["sandbox_status"], "waking", "waiting still");

    // Ready: its turn is leased and sent, its work said held after each
    // order answered.
    links.put_binding_for_tests(&running).unwrap();
    drop(waking);
    conn.send(&held_work_frame(&thread, at)).await;
    let turn = loop {
        let frame = conn.next().await.unwrap_or_else(|why| panic!("waiting for the turn: {why}"));
        let id = match &frame {
            HubFrame::StartTurn(turn) => break turn.clone(),
            HubFrame::CreateThread(create) => Some(create.id.clone()),
            HubFrame::Settings(settings) => Some(settings.id.clone()),
            HubFrame::Tools(tools) => Some(tools.id.clone()),
            HubFrame::Grant(grant) if !grant.revoked => panic!("a lease pushed for the work said held, beside the waking turn's: {}", grant.account),
            _ => None,
        };
        if let Some(id) = id {
            conn.send(&NodeFrame::Applied(Applied { id, ok: true, error: None, stopped: false, rotated: false })).await;
            at += 1;
            conn.send(&held_work_frame(&thread, at)).await;
        }
    };
    assert_eq!(turn.thread, thread);
    assert!(matches!(&turn.auth, Some(pill_proto::wire::TurnAuth::Account { grant: Some(grant) }) if grant.account == "pill-router:ag-1"), "{:?}", turn.auth);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(*asked.lock().unwrap(), 2, "the waking turn's lease alone, none leased beside it for the work said held");
    assert!(grants.lease_out(&link));
}

/// #44174 residuals Review 1 P2-1: an idle Antigravity thread's sandbox,
/// asleep, is being woken by the thread's next turn (`sandbox_said`) as the
/// member stops that turn, with nothing holding the thread yet to be sent
/// the stop: the turn ends there and then (`stop_unhanded`), and the wake
/// goes on. The woken sandbox then says its harness holds work: no turn is
/// left to lease for it, so its lease is leased for that work (the runner's
/// State path), once, however often it is said. What was said of the wake
/// for the turn stopped never holds it back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_woken_sandbox_whose_turn_was_stopped_as_it_woke_is_leased_once_for_the_work_it_holds() {
    let (url, asked) = lease_broker().await;
    let (mut m, thread) = antigravity_in_a_sandbox("sandbox-agy-wake-stopped", &url).await;
    let conn = holding_work_after_a_turn(&mut m, &thread).await;
    assert_eq!(*asked.lock().unwrap(), 1, "its turn's lease");
    let link = m.hub.sandbox_links.binding(&thread).unwrap().link;
    let grants = m.hub.nodes.grants().expect("the hub has its grants");

    // Idle: asleep, its lease taken back and nothing left out.
    m.clock.advance(120_000);
    let links = m.hub.sandbox_links.clone();
    let (slept, _) = while_answering(&m.provs[0].here, conn, Duration::ZERO, true, links.reap_now()).await;
    assert_eq!(slept, 1);
    assert!(!grants.lease_out(&link));

    // Its binding kept but the thread on no link until its sandbox is
    // reached again, as one that ran since on a machine let go is: a stop
    // meanwhile has no one to be sent to.
    m.hub.transcripts.set(&thread, pill_hub::transcripts::Meta::Link(None));

    // Its next turn wakes it, and is stopped before it is reached: the wake
    // held open here (the thread's lock held), never left to a race.
    let waking = links.hold_for_tests(&thread).await;
    m.member.done("thread.send", json!({ "thread": thread, "text": "Once more" }));
    wait_for("the turn said to wait for its sandbox to wake", || m.member.thread(thread.as_str()).0["sandbox_status"] == "waking").await;
    m.member.done("thread.interrupt", json!({ "thread": thread }));
    wait_for("the stopped turn to end", || state_of(&mut m.member, &thread) != "running").await;
    assert!(!m.hub.nodes.outbox().connected(&link), "stopped before its sandbox was reached");
    let (row, _) = m.member.thread(thread.as_str());
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert_eq!(*asked.lock().unwrap(), 1, "nothing leased for the turn stopped");

    // Woken all the same: its work said held, again and again.
    drop(waking);
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!(m.hub.sandbox_links.binding(&thread).unwrap().link, link, "the same sandbox");
    let mut pushed = 0;
    for at in 2..8 {
        conn.send(&held_work_frame(&thread, at)).await;
        let until = tokio::time::Instant::now() + Duration::from_millis(500);
        while let Ok(frame) = tokio::time::timeout_at(until, conn.next()).await {
            match frame.unwrap_or_else(|why| panic!("its link stays: {why}")) {
                HubFrame::Grant(grant) if !grant.revoked => {
                    assert_eq!((grant.harness.as_str(), grant.account.as_str()), ("antigravity", "pill-router:ag-1"));
                    pushed += 1;
                }
                HubFrame::Settings(settings) => conn.send(&NodeFrame::Applied(Applied { id: settings.id, ok: true, error: None, stopped: false, rotated: false })).await,
                HubFrame::StartTurn(turn) => panic!("the stopped turn was run: {}", turn.id),
                _ => {}
            }
        }
    }
    assert_eq!(pushed, 1, "one lease pushed for the work it holds");
    assert_eq!(*asked.lock().unwrap(), 2, "the broker asked once for it");
    assert!(grants.lease_out(&link));
    assert_ne!(state_of(&mut m.member, &thread), "running");
}

/// #44174 residuals audit P2: a sandbox put to sleep that reads nothing
/// more of its link never answers its take-backs nor the hub's close, which
/// never reach it: its link is cut (`Closed::Cut`), its take-back ended
/// unconfirmed with no mark left. That end alone never lets a lease being
/// leased for it be put out: its link is down by then, and the cut is said
/// to the runner (`NodeDown`) as any end is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sleeping_sandbox_whose_link_is_cut_unconfirmed_is_never_leased_for() {
    let held = Arc::new(tokio::sync::Mutex::new(()));
    let (url, asked) = lease_broker_held(held.clone()).await;
    let (mut m, thread) = antigravity_in_a_sandbox("sandbox-agy-cut", &url).await;
    let mut conn = holding_work_after_a_turn(&mut m, &thread).await;
    assert_eq!(*asked.lock().unwrap(), 1, "its turn's lease");
    let links = m.hub.sandbox_links.clone();
    let link = links.binding(&thread).unwrap().link;
    let grants = m.hub.nodes.grants().expect("the hub has its grants");

    // Nothing out for it and nothing marked, as after the hub restarted.
    let plan = grants.plan_revoke_node(&link);
    grants.confirm_revoked(&link, &plan);
    grants.revoke_ended(&link);
    grants.node_welcomed(&link, env!("CARGO_PKG_VERSION"));
    assert_eq!(grants.held_of_node_for_tests(&link), (Vec::new(), Vec::new(), true), "connected, holding nothing");

    // A lease being leased for it, its broker yet to answer.
    let answering = held.lock().await;
    let leasing = {
        let (grants, link, now) = (grants.clone(), link.clone(), m.clock.now());
        tokio::spawn(async move { grants.rehydrate_node_lease(&link, &pill_proto::Routing::default(), &[], None, now, now).await })
    };
    wait_for("the broker to be asked", || *asked.lock().unwrap() == 2).await;

    // It reads nothing more, with more queued for it than its socket takes:
    // its take-backs and the hub's close wait behind that, never written.
    let filler = serde_json::to_string(&"x".repeat(1 << 20)).unwrap();
    for _ in 0..32 {
        assert!(m.hub.nodes.outbox().send_text(&link, filler.clone()), "queued");
    }
    m.clock.advance(120_000);
    assert_eq!(links.reap_now().await, 1, "stopped all the same");
    assert!(!grants.revoking(&link), "its take-back ended");
    assert!(!m.hub.nodes.outbox().connected(&link), "its link down by then");
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Sleeping);
    wait_for("the runner to be told of the cut", || !grants.held_of_node_for_tests(&link).2).await;
    assert_eq!(grants.held_of_node_for_tests(&link).1, Vec::<String>::new(), "unconfirmed: nothing marked");

    // The lease comes now, good: put out for no one.
    drop(answering);
    let leased = tokio::time::timeout(WITHIN, leasing).await.expect("the broker answered").unwrap();
    assert!(leased.is_none(), "nothing to send a sandbox asleep");
    assert!(!grants.lease_out(&link));
    assert!(grants.may_rehydrate(&link, m.clock.now()), "refused for its link alone: no mark, take-back or failed lease held it off");

    // Cut, not closed in its turn: neither ever reached it.
    loop {
        match tokio::time::timeout(WITHIN, conn.socket.next()).await.expect("its link ended") {
            Some(Ok(Message::Text(text))) => assert!(!matches!(serde_json::from_str::<HubFrame>(&text), Ok(HubFrame::Grant(grant)) if grant.revoked), "a take-back reached it"),
            Some(Ok(Message::Close(close))) => panic!("closed in its turn: {close:?}"),
            Some(Ok(_)) => {}
            Some(Err(_)) | None => break,
        }
    }
}

/// #44174 residuals audit P2: a sleep let go of while it waits for its
/// sandbox to answer the take-backs ends its take-back with it: the link is
/// never left held off from leases, and nothing is taken for confirmed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sleep_let_go_of_before_its_take_backs_are_answered_ends_its_take_back() {
    use pill_hub::clock::Clock as _;
    let mut s = setup("sandbox-sleep-let-go", true).await;
    let grants = s.hub.nodes.grants().expect("the hub has its grants");
    let links = s.hub.sandbox_links.clone();
    let thread = thread_in(&mut s, "Let go of");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let link = links.binding(&thread).unwrap().link;
    lease_out(&grants, &link, s.clock.now());

    // Never answered: waited for until it is let go of.
    s.clock.advance(120_000);
    let sleeping = tokio::spawn(async move { links.reap_now().await });
    wait_for("its take-back to be under way", || grants.revoking(&link)).await;
    sleeping.abort();
    assert!(sleeping.await.expect_err("let go of").is_cancelled());
    assert!(!grants.revoking(&link), "ended with the sleep");
    let (out, taken_back, _) = grants.held_of_node_for_tests(&link);
    assert_eq!((out, taken_back), (vec!["antigravity".to_owned()], Vec::new()), "kept out, never marked taken back");
}

/// A project archived with its threads at rest lets go of their sandboxes,
/// but never of one in use: with a job running in it, a helper's turn open
/// over its link, background work its thread left, or a member's terminal
/// open in it (one that only takes terminals is let go). What runs there goes
/// on: the job's end is heard and gives back what the job held. Idle then,
/// each goes to sleep as any does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_archived_keeps_its_threads_sandboxes_in_use_and_lets_the_others_go() {
    use pill_proto::wire::{JobOut, JobOutKind, LiveState, StateFrame};
    let mut s = setup("sandbox-project-archived", true).await;
    let project = s.member.created("project.create", json!({ "name": "Spring launch" }));
    let (working, mut conn_working) = ran_once(&mut s, "Runs a job").await;
    let (helped, mut conn_helped) = ran_once(&mut s, "Has a helper").await;
    let (busy, mut conn_busy) = ran_once(&mut s, "Left work running").await;
    // The last two take terminals: one has none open, the other a shell.
    std::fs::write(s.here.join("terminals"), "").unwrap();
    let (idle, conn_idle) = ran_once(&mut s, "Idle").await;
    let (typed, conn_typed) = ran_once(&mut s, "Has a terminal open").await;
    let boxes = [&conn_working, &conn_helped, &conn_busy, &conn_typed].map(|conn| conn.sandbox.clone());
    let idle_box = conn_idle.sandbox.clone();
    let shell_open = Arc::new(AtomicBool::new(true));
    conn_idle.says_its_terminals(Arc::new(AtomicBool::new(false)));
    conn_typed.says_its_terminals(shell_open.clone());

    // A job of the first's runs, and holds the printer.
    let job = job_on(&mut s.member, &mut conn_working, &working).await;
    conn_working.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    job_until(&s.hub, &job, pill_proto::JobState::Running).await;
    let printer = s.member.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    s.member.done("resource.take", json!({ "resource": printer, "by": { "kind": "job", "job": job } }));
    // A helper's turn is open over the second's link, the helper outside
    // the project: it is no thread of its that would hold up the archive.
    let helper = helper_with_open_turn(&mut conn_helped, &s.hub, &helped).await;
    // The third's harness holds work in the background.
    let last_seq = s.hub.transcripts.view(&busy).unwrap().last_seq;
    let says = |state: LiveState, holds: bool| NodeFrame::State(StateFrame { thread: busy.clone(), state, at: now_ms(), last_seq, holds_work: holds, holds_background: holds });
    conn_busy.send(&says(LiveState::Warm, true)).await;
    let member = &mut s.member;
    wait_for("the background work to be noted", || member.thread(busy.as_str()).0["holds_work"] == true).await;

    for thread in [&working, &helped, &busy, &idle, &typed] {
        s.member.done("thread.move", json!({ "thread": thread, "project": project }));
    }
    s.member.done("project.archive", json!({ "project": project }));
    let here = s.here.clone();
    wait_for("the idle one's sandbox to be destroyed", || lines(&here.join("destroyed")).contains(&idle_box)).await;
    s.hub.settle().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(lines(&here.join("destroyed")), vec![idle_box], "one in use was destroyed: {boxes:?}");
    let links = s.hub.sandbox_links.clone();
    for (thread, sandbox) in [&working, &helped, &busy, &typed].into_iter().zip(&boxes) {
        let b = links.binding(thread).expect("its sandbox is kept");
        assert_eq!((b.state, &b.sandbox_id), (BindingState::Running, sandbox));
        assert!(links.live(thread).is_some(), "its link as it was");
    }
    assert_eq!(job_state(&s.hub, &job).await, pill_proto::JobState::Running);
    assert!(s.hub.transcripts.view(&helper).is_some_and(|v| v.turn_open), "the helper's turn goes on");

    // The job ends over its link: heard, and the printer given back.
    let holders = |s: &mut Setup| {
        let rows = s.member.get("rows", json!({ "kind": "resource" }));
        rows.as_array().unwrap().iter().find(|r| r["row"]["id"] == printer.as_str()).expect("the printer")["row"]["holders"].as_array().map_or(0, Vec::len)
    };
    assert_eq!(holders(&mut s), 1, "the job holds it still");
    conn_working.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    job_until(&s.hub, &job, pill_proto::JobState::Done).await;
    wait_for("the printer to be given back", || holders(&mut s) == 0).await;

    // The rest ends too: idle for long, each is put to sleep, not let go.
    conn_helped.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
    wait_for("the helper's turn to end", || s.hub.transcripts.view(&helper).is_some_and(|v| !v.turn_open)).await;
    conn_busy.send(&says(LiveState::Asleep, false)).await;
    let member = &mut s.member;
    wait_for("the background work to be over", || member.thread(busy.as_str()).0["holds_work"] != true).await;
    shell_open.store(false, Ordering::Release);
    s.hub.settle().await;
    s.clock.advance(120_000);
    assert_eq!(links.reap_now().await, 4, "each put to sleep once idle");
    assert_eq!(lines(&here.join("destroyed")).len(), 1, "none let go");
}

// ------------------------------------------------- the workspace's limits

fn waits_for(member: &mut Client, thread: &ThreadId) -> serde_json::Value {
    let rows = member.get("rows", json!({ "kind": "queue_entry" }));
    let mine = |row: &serde_json::Value| {
        let row = if row.get("row").is_some() { &row["row"] } else { row };
        (row["who"]["thread"] == thread.as_str()).then(|| row["waits_for"].clone())
    };
    rows.as_array().and_then(|all| all.iter().find_map(mine)).unwrap_or_default()
}

/// A provider's threads at its limit: an idle one's sandbox is put to sleep
/// for the next; with none idle that one waits in the queue, its turn the
/// same, and is let in by itself as one sleeps. Never a failed turn, nor
/// a sandbox past the limit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_past_its_providers_limit_waits_in_the_queue_and_starts_as_one_sleeps() {
    let mut s = setup("sandbox-cap-waits", true).await;
    let provider = s.provider.id.to_string();
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_threads": 1 }));
    let (a, mut conn_a) = ran_once(&mut s, "A").await;

    // A idle long enough: put to sleep for B, which starts at once.
    rest_a_while(&s.clock);
    let b = thread_in(&mut s, "B");
    s.member.done("thread.send", json!({ "thread": b, "text": "Go" }));
    conn_a.closed().await;
    let mut conn_b = s.sandboxd.next().await;
    let seq = start_turn(&mut conn_b, &b).await;
    assert_eq!((state(&s, &a), state(&s, &b)), (BindingState::Sleeping, BindingState::Running));

    // B's turn runs: C has no room, and waits as for a place.
    let c = thread_in(&mut s, "C");
    s.member.done("thread.send", json!({ "thread": c, "text": "Go" }));
    wait_for("C to wait in the queue", || state_of(&mut s.member, &c) == "queued").await;
    assert_eq!(waits_for(&mut s.member, &c), json!({ "kind": "sandbox", "provider": provider }));
    let (row, _) = s.member.thread(c.as_str());
    assert!(row["sandbox_status"].is_null() && row["last_turn"].is_null(), "waiting, never failed: {row}");
    let turn = row["turn"].clone();
    assert!(s.hub.sandbox_links.binding(&c).is_none(), "none made past the limit");
    // Looked at again and again with nothing freed: it waits on.
    for _ in 0..3 {
        assert_eq!(s.hub.sandbox_links.admit_waiting().await, 0);
    }
    assert_eq!(state_of(&mut s.member, &c), "queued");

    let last = end_turn(&mut conn_b, &b, seq).await;
    s.member.at_rest(b.as_str(), last - 1, WITHIN);
    // B idle now, and a thread that asks only now: B's sandbox sleeps for
    // C, which waited, and never for the newcomer.
    rest_a_while(&s.clock);
    let late = thread_in(&mut s, "Late");
    s.member.done("thread.send", json!({ "thread": late, "text": "Go" }));
    s.hub.sandbox_links.waits_for_room([Some(s.provider.id.clone())]);
    conn_b.closed().await;
    let mut conn_c = s.sandboxd.next().await;
    let (row, _) = s.member.thread(c.as_str());
    assert_eq!((row["state"].as_str(), &row["turn"]), (Some("running"), &turn), "the same turn: {row}");
    wait_for("the newcomer to wait", || state_of(&mut s.member, &late) == "queued").await;
    assert_eq!(state(&s, &b), BindingState::Sleeping);
    let (_, last) = conn_c.run_turn(&c, "Done.").await;
    s.member.at_rest(c.as_str(), last - 1, WITHIN);
    assert_eq!(s.hub.sandbox_links.thread_vm_counts().unwrap()[&s.provider.id].live, 1);
}

/// Said to run next, a waiting thread goes ahead of one that waited longer;
/// taken out of the queue, it is never started; and the limit raised lets
/// in who waits with nothing put to sleep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn threads_waiting_for_a_sandbox_run_next_cancel_and_start_as_the_limit_rises() {
    let mut s = setup("sandbox-cap-order", true).await;
    let provider = s.provider.id.to_string();
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_sandboxes": 1 }));
    let a = thread_in(&mut s, "A");
    s.member.done("thread.send", json!({ "thread": a, "text": "Go" }));
    let mut conn_a = s.sandboxd.next().await;
    start_turn(&mut conn_a, &a).await;
    let mut waiting = Vec::new();
    for title in ["B", "C", "D"] {
        let t = thread_in(&mut s, title);
        s.member.done("thread.send", json!({ "thread": t, "text": "Go" }));
        wait_for("it to wait", || state_of(&mut s.member, &t) == "queued").await;
        s.clock.advance(1_000);
        waiting.push(t);
    }
    let [b, c, d] = <[ThreadId; 3]>::try_from(waiting).unwrap();
    s.member.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": b } }));
    s.member.done("queue.run_next", json!({ "who": { "kind": "thread", "thread": d } }));
    // One more: D's, said next, though C waited longer.
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_sandboxes": 2 }));
    let mut conn_d = s.sandboxd.next().await;
    start_turn(&mut conn_d, &d).await;
    assert_eq!((state_of(&mut s.member, &c).as_str(), state_of(&mut s.member, &b).as_str()), ("queued", "asleep"));
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_sandboxes": 0 }));
    let mut conn_c = s.sandboxd.next().await;
    start_turn(&mut conn_c, &c).await;
    assert!(s.hub.sandbox_links.binding(&b).is_none(), "taken out, never started");
}

/// Of several providers, one at its limit passes the thread to the next,
/// but only once none idle there can be put to sleep; with every one full it
/// waits for any; and the limit across them all is no provider's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_provider_sleeps_an_idle_sandbox_before_it_fails_over_and_all_full_waits_for_any() {
    let mock = Mock { isolated: true, ..Mock::default() };
    let mut m = setup_many("sandbox-cap-failover", &[("First", mock), ("Second", mock)]).await;
    let ids: Vec<String> = m.provs.iter().map(|p| p.provider.id.to_string()).collect();
    for id in &ids {
        m.member.done("sandbox_provider.update", json!({ "provider": id, "max_threads": 1 }));
    }
    let send = |m: &mut Many, t: &ThreadId| m.member.done("thread.send", json!({ "thread": t, "text": "Go" }));
    let a = thread_at(&mut m, "A", "sandbox:auto");
    send(&mut m, &a);
    let mut conn_a = m.provs[0].sandboxd.next().await;
    let (_, last) = conn_a.run_turn(&a, "Done.").await;
    m.member.at_rest(a.as_str(), last - 1, WITHIN);
    rest_a_while(&m.clock);
    // First is full of an idle sandbox: that one sleeps, Second untouched.
    let b = thread_at(&mut m, "B", "sandbox:auto");
    send(&mut m, &b);
    let mut conn_b = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn_b, &b).await;
    assert_eq!(m.hub.sandbox_links.binding(&a).unwrap().state, BindingState::Sleeping);
    // First is full of one at work: Second takes the next.
    let c = thread_at(&mut m, "C", "sandbox:auto");
    send(&mut m, &c);
    let mut conn_c = m.provs[1].sandboxd.next().await;
    start_turn(&mut conn_c, &c).await;
    // Both at work: any's room.
    let d = thread_at(&mut m, "D", "sandbox:auto");
    send(&mut m, &d);
    wait_for("D to wait", || state_of(&mut m.member, &d) == "queued").await;
    assert_eq!(waits_for(&mut m.member, &d), json!({ "kind": "sandbox" }));
    // Room at each, but the workspace's own limit holds it still.
    m.member.done("sandbox_provider.reorder", json!({ "threads_at_once": 2 }));
    for id in &ids {
        m.member.done("sandbox_provider.update", json!({ "provider": id, "max_threads": 0 }));
    }
    assert_eq!(m.hub.sandbox_links.admit_waiting().await, 0);
    assert_eq!(state_of(&mut m.member, &d), "queued");
    m.member.done("sandbox_provider.reorder", json!({ "threads_at_once": 0 }));
    let mut conn_d = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn_d, &d).await;
}

/// A thread that names a template waits for room where that is offered,
/// though another provider has some: never let in to one that would not
/// make its sandbox, nor holding room there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_naming_a_template_waits_for_room_where_it_is_offered() {
    let mock = Mock { isolated: true, ..Mock::default() };
    let mut m = setup_many("sandbox-template-room", &[("First", mock), ("Second", mock)]).await;
    let second = m.provs[1].provider.clone();
    m.member.done("sandbox_provider.update", json!({ "provider": second.id, "max_threads": 1 }));
    let a = thread_at(&mut m, "A", &format!("sandbox:{}", second.id));
    m.member.done("thread.send", json!({ "thread": a, "text": "Go" }));
    let mut conn_a = m.provs[1].sandboxd.next().await;
    start_turn(&mut conn_a, &a).await;

    let resources = pill_proto::places::SandboxResources { templates: vec!["t3os".into()], ..Default::default() };
    let described = pill_proto::command::SandboxDescribed { provider: second.id.clone(), fields: second.fields, capabilities: second.capabilities.clone(), resources };
    m.hub.record.hub("templates-said".to_owned(), Command::HubSandboxDescribed(described)).await.unwrap();
    let b = m.member.created("thread.create", json!({ "title": "B", "harness": "a-harness", "sandbox_image": "t3os" }));
    m.member.done("thread.set_target", json!({ "thread": b, "target": "sandbox:auto" }));
    m.member.done("thread.send", json!({ "thread": b, "text": "Go" }));
    let b = ThreadId::parse(&b).unwrap();
    wait_for("B to wait", || state_of(&mut m.member, &b) == "queued").await;
    assert_eq!(m.hub.sandbox_links.admit_waiting().await, 0, "First has room, and offers no t3os");
    assert_eq!(state_of(&mut m.member, &b), "queued");
    assert!(lines(&m.provs[0].here.join("created-args")).is_empty());

    m.member.done("sandbox_provider.update", json!({ "provider": second.id, "max_threads": 0 }));
    let mut conn_b = m.provs[1].sandboxd.next().await;
    start_turn(&mut conn_b, &b).await;
    assert!(lines(&m.provs[1].here.join("created-args")).last().unwrap().contains("--image t3os "));
}

/// Threads that ask together never take more than the limit between them:
/// the rest wait, each with a turn of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn threads_asking_together_never_pass_the_limit() {
    let mut s = setup("sandbox-cap-race", true).await;
    let provider = s.provider.id.to_string();
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_sandboxes": 2 }));
    let threads: Vec<ThreadId> = (0..6).map(|n| thread_in(&mut s, &format!("T{n}"))).collect();
    for t in &threads {
        s.member.done("thread.send", json!({ "thread": t, "text": "Go" }));
    }
    let _conns = [s.sandboxd.next().await, s.sandboxd.next().await];
    wait_for("four to wait", || threads.iter().filter(|t| state_of(&mut s.member, t) == "queued").count() == 4).await;
    assert_eq!(s.hub.sandbox_links.thread_vm_counts().unwrap()[&s.provider.id].live, 2);
    assert_eq!((lines(&s.here.join("created-args")).len(), boxes(&s.here).len()), (2, 2), "two sandboxes made, no more");
}

/// A thread that asks to run at `target`, and is seen to wait in the queue
/// for a sandbox to have room.
async fn queues_at(m: &mut Many, title: &str, target: &str) -> ThreadId {
    let thread = thread_at(m, title, target);
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("it to wait for room", || state_of(&mut m.member, &thread) == "queued").await;
    assert_eq!(waits_for(&mut m.member, &thread)["kind"], "sandbox");
    thread
}

/// Until the looks at the queue its last change brought are over.
async fn looked_over(links: &pill_hub::sandbox_links::SandboxLinks) {
    let mut last = links.room_looks();
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let now = links.room_looks();
        if now == last {
            return;
        }
        last = now;
    }
    panic!("the queue is looked at without end");
}

/// Long enough for a sandbox at rest to be put to sleep for another. The
/// stand-in stamps what it sends with the time it is, and a slow machine is
/// well past the hub's clock by then: that is moved past both.
fn rest_a_while(clock: &ManualClock) {
    use pill_hub::clock::Clock as _;
    let behind = (now_ms() - clock.now()).max(0);
    clock.advance(behind + 10_000);
}

/// A thread that ran once at provider `at` and is at rest, its sandbox awake.
async fn rested_at(m: &mut Many, title: &str, at: usize) -> (ThreadId, Conn) {
    let thread = thread_at(m, title, &format!("sandbox:{}", m.provs[at].provider.id));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[at].sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Done.").await;
    m.member.at_rest(thread.as_str(), last - 1, WITHIN);
    (thread, conn)
}

/// A thread at work at provider `at`: its turn runs on.
async fn at_work_at(m: &mut Many, title: &str, at: usize) -> (ThreadId, Conn) {
    let thread = thread_at(m, title, &format!("sandbox:{}", m.provs[at].provider.id));
    m.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = m.provs[at].sandboxd.next().await;
    start_turn(&mut conn, &thread).await;
    (thread, conn)
}

fn two(name: &'static str) -> impl std::future::Future<Output = Many> {
    let mock = Mock { isolated: true, ..Mock::default() };
    async move { setup_many(name, &[("First", mock), ("Second", mock)]).await }
}

/// A thread that waits at a full limit with nothing changing costs nothing:
/// the queue is looked at when told, and else every `ROOM_LOOK_EVERY`,
/// never again and again for its own look.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_waiting_for_room_is_looked_at_no_more_than_every_so_often() {
    let mut s = setup("sandbox-cap-no-spin", true).await;
    let provider = s.provider.id.to_string();
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_threads": 1 }));
    let a = thread_in(&mut s, "A");
    s.member.done("thread.send", json!({ "thread": a, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    start_turn(&mut conn, &a).await;
    let b = thread_in(&mut s, "B");
    s.member.done("thread.send", json!({ "thread": b, "text": "Go" }));
    wait_for("B to wait", || state_of(&mut s.member, &b) == "queued").await;
    let links = s.hub.sandbox_links.clone();
    looked_over(&links).await;
    let before = links.room_looks();
    let every = pill_hub::sandbox_links::ROOM_LOOK_EVERY;
    tokio::time::sleep(every + every / 2).await;
    let looks = links.room_looks() - before;
    assert!((1..=2).contains(&looks), "looked at {looks} times in one and a half of {every:?}");
    assert_eq!(state_of(&mut s.member, &b), "queued");
}

/// Threads wait on the limit across every provider: one that asks after
/// them for a provider at its own limit has no idle sandbox put to sleep
/// for it there, as it would take their room with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_newcomer_at_a_full_provider_waits_behind_those_waiting_for_any() {
    let mut m = two("sandbox-cap-behind-any").await;
    let ids: Vec<String> = m.provs.iter().map(|p| p.provider.id.to_string()).collect();
    let (a, mut conn_a) = rested_at(&mut m, "Rests", 0).await;
    let (_b, _conn_b) = at_work_at(&mut m, "Works", 1).await;
    m.member.done("sandbox_provider.update", json!({ "provider": ids[0], "max_threads": 1 }));
    m.member.done("sandbox_provider.reorder", json!({ "threads_at_once": 2 }));
    // The one at rest is not idle for long enough yet: this one waits.
    let first = queues_at(&mut m, "Waits", &format!("sandbox:{}", ids[1])).await;
    assert_eq!(waits_for(&mut m.member, &first), json!({ "kind": "sandbox" }));
    looked_over(&m.hub.sandbox_links).await;
    rest_a_while(&m.clock);
    let late = queues_at(&mut m, "Late", &format!("sandbox:{}", ids[0])).await;
    // Its own look finds the first in line, for whom the idle one sleeps.
    conn_a.closed().await;
    let mut conn = m.provs[1].sandboxd.next().await;
    start_turn(&mut conn, &first).await;
    assert_eq!(m.hub.sandbox_links.binding(&a).unwrap().state, BindingState::Sleeping);
    assert_eq!(state_of(&mut m.member, &late), "queued");
    assert!(m.hub.sandbox_links.binding(&late).is_none());
}

/// The reverse: threads wait at a provider, and one that asks after them
/// for another is short of the limit across them all. The provider's idle
/// sandbox is never put to sleep for it: those waiting there need that room
/// and the one it would take.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn room_for_any_is_never_made_at_a_provider_others_wait_for() {
    let mut m = two("sandbox-cap-behind-one").await;
    let ids: Vec<String> = m.provs.iter().map(|p| p.provider.id.to_string()).collect();
    let (a, mut conn_a) = rested_at(&mut m, "Rests", 0).await;
    let (_b, _conn_b) = at_work_at(&mut m, "Works", 1).await;
    m.member.done("sandbox_provider.update", json!({ "provider": ids[0], "max_threads": 1 }));
    m.member.done("sandbox_provider.reorder", json!({ "threads_at_once": 2 }));
    let first = queues_at(&mut m, "Waits", &format!("sandbox:{}", ids[0])).await;
    assert_eq!(waits_for(&mut m.member, &first)["provider"], json!(ids[0]));
    looked_over(&m.hub.sandbox_links).await;
    rest_a_while(&m.clock);
    let late = queues_at(&mut m, "Late", &format!("sandbox:{}", ids[1])).await;
    conn_a.closed().await;
    let mut conn = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn, &first).await;
    assert_eq!(m.hub.sandbox_links.binding(&a).unwrap().state, BindingState::Sleeping);
    assert_eq!(state_of(&mut m.member, &late), "queued");
    assert!(m.hub.sandbox_links.binding(&late).is_none());
}

/// Room freed while a look at the queue is busy elsewhere (a slow stop) is
/// for those waiting for it, though one that asks meanwhile finds it free.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn room_freed_while_a_look_is_busy_is_not_a_newcomers() {
    let mut m = two("sandbox-cap-free-window").await;
    let ids: Vec<String> = m.provs.iter().map(|p| p.provider.id.to_string()).collect();
    for id in &ids {
        m.member.done("sandbox_provider.update", json!({ "provider": id, "max_threads": 1 }));
    }
    let (_a, _conn_a) = at_work_at(&mut m, "Works", 0).await;
    let (_c, mut conn_c) = rested_at(&mut m, "Rests", 1).await;
    // First in line at the second provider, then one at the first.
    let x = queues_at(&mut m, "Waits at the second", &format!("sandbox:{}", ids[1])).await;
    m.clock.advance(1_000);
    let w = queues_at(&mut m, "Waits at the first", &format!("sandbox:{}", ids[0])).await;
    looked_over(&m.hub.sandbox_links).await;
    // The next look puts the idle one to sleep, which takes a while; and by
    // what brought it, the first provider has one more.
    std::fs::write(m.provs[1].here.join("stop-gate"), "").unwrap();
    rest_a_while(&m.clock);
    m.member.done("sandbox_provider.update", json!({ "provider": ids[0], "max_threads": 2 }));
    conn_c.closed().await;
    let calls = m.provs[1].here.join("stop-calls");
    wait_for("the stop to be asked", || !lines(&calls).is_empty()).await;
    let late = queues_at(&mut m, "Late", &format!("sandbox:{}", ids[0])).await;
    assert!(m.hub.sandbox_links.binding(&late).is_none(), "it took the room of the one waiting");
    std::fs::remove_file(m.provs[1].here.join("stop-gate")).unwrap();
    let mut conn_x = m.provs[1].sandboxd.next().await;
    start_turn(&mut conn_x, &x).await;
    let mut conn_w = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn_w, &w).await;
    assert_eq!(state_of(&mut m.member, &late), "queued");
}

/// A member stops a thread's sandbox at a full provider: its room is the
/// next one's only once its provider stopped it, and never when it could
/// not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_stop_frees_its_room_only_once_the_sandbox_stopped() {
    let mut s = setup("sandbox-cap-member-stop", true).await;
    let provider = s.provider.id.to_string();
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_sandboxes": 1 }));
    let (a, conn_a) = ran_once(&mut s, "A").await;
    let a_box = conn_a.sandbox.clone();
    let b = thread_in(&mut s, "B");
    s.member.done("thread.send", json!({ "thread": b, "text": "Go" }));
    wait_for("B to wait", || state_of(&mut s.member, &b) == "queued").await;
    let links = s.hub.sandbox_links.clone();

    // Not stopped: it runs on, and B waits on.
    std::fs::write(s.here.join("stop-fails"), "").unwrap();
    let (said, _) = while_answering(&s.here, conn_a, Duration::ZERO, true, links.stop_sandbox(&s.provider, &a_box)).await;
    assert!(said.is_some_and(|said| said.is_err()));
    looked_over(&links).await;
    assert_eq!((state(&s, &a), state_of(&mut s.member, &b).as_str()), (BindingState::Running, "queued"));
    assert_eq!(lines(&s.here.join("create-calls")).len(), 1, "none made beside it");
    std::fs::remove_file(s.here.join("stop-fails")).unwrap();

    // Being stopped: asleep here, still running there.
    std::fs::write(s.here.join("stop-gate"), "").unwrap();
    let asked = lines(&s.here.join("stop-calls")).len();
    let (stopping, of) = (links.clone(), s.provider.clone());
    let stop = tokio::spawn(async move { stopping.stop_sandbox(&of, &a_box).await });
    wait_for("the stop to be asked", || lines(&s.here.join("stop-calls")).len() > asked).await;
    assert_eq!(state(&s, &a), BindingState::Sleeping);
    looked_over(&links).await;
    assert_eq!(state_of(&mut s.member, &b), "queued");
    assert_eq!(lines(&s.here.join("create-calls")).len(), 1, "one more would run past the limit");
    std::fs::remove_file(s.here.join("stop-gate")).unwrap();
    assert!(stop.await.unwrap().is_some_and(|said| said.is_ok()));
    let mut conn_b = s.sandboxd.next().await;
    start_turn(&mut conn_b, &b).await;
}

/// A backlog of jobs and threads waiting under one limit on both: a thread
/// said to run next has the first room freed, one a person waits on the
/// next, and the jobs all that is freed after. (Threads no one waits on take
/// it in turn with jobs: `placement`'s own tests.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn threads_waiting_are_let_in_before_a_backlog_of_jobs() {
    use pill_hub::placement::Ask;
    let mut s = setup("sandbox-cap-backlog", true).await;
    let provider = s.provider.id.clone();
    let links = s.hub.sandbox_links.clone();
    let scheduler = links.scheduler_for_tests().expect("the hub counts its sandboxes");
    s.member.done("sandbox_provider.update", json!({ "provider": provider, "max_sandboxes": 1 }));
    // Taken up as a job asks (`places.list` reads them so too).
    s.member.get("read", json!({ "name": "places.list", "args": {} }));
    let ask = || Ask { group: "p".into(), thread: None, high_priority: false, run_next: false, candidates: vec![provider.clone()], pinned: true, overflow: false, out: Default::default(), since: tokio::time::Instant::now(), not_before: None, capacity_key: None, spooled: true, existing_sandbox: None };
    let mut running = scheduler.ask(ask()).try_take();
    assert!(running.is_some(), "the first job runs");
    let mut jobs: Vec<_> = (0..6).map(|_| scheduler.ask(ask())).collect();
    let mut threads = Vec::new();
    for title in ["B", "C"] {
        let t = thread_in(&mut s, title);
        s.member.done("thread.send", json!({ "thread": t, "text": "Go" }));
        wait_for("it to wait", || state_of(&mut s.member, &t) == "queued").await;
        s.clock.advance(1_000);
        threads.push(t);
    }
    let [b, c] = <[ThreadId; 2]>::try_from(threads).unwrap();
    s.member.done("queue.run_next", json!({ "who": { "kind": "thread", "thread": c } }));
    looked_over(&links).await;

    // C before any job.
    drop(running.take());
    let mut conn_c = s.sandboxd.next().await;
    let seq = start_turn(&mut conn_c, &c).await;
    assert!(jobs.iter_mut().all(|job| job.try_take().is_none()), "past the limit");
    let last = end_turn(&mut conn_c, &c, seq).await;
    s.member.at_rest(c.as_str(), last - 1, WITHIN);
    // Its sandbox stopped: B's, which its member waits on, though six jobs
    // have waited longer.
    let stop = |links: Arc<pill_hub::sandbox_links::SandboxLinks>, provider: SandboxProvider, sandbox: String| async move { links.stop_sandbox(&provider, &sandbox).await };
    let c_box = conn_c.sandbox.clone();
    let (said, _) = while_answering(&s.here, conn_c, Duration::ZERO, true, stop(links.clone(), s.provider.clone(), c_box)).await;
    assert!(said.is_some_and(|said| said.is_ok()));
    let mut conn_b = s.sandboxd.next().await;
    let seq = start_turn(&mut conn_b, &b).await;
    assert!(jobs.iter_mut().all(|job| job.try_take().is_none()), "past the limit");
    let last = end_turn(&mut conn_b, &b, seq).await;
    s.member.at_rest(b.as_str(), last - 1, WITHIN);
    looked_over(&links).await;
    // No thread waits: the jobs', one at a time.
    let b_box = conn_b.sandbox.clone();
    let (said, _) = while_answering(&s.here, conn_b, Duration::ZERO, true, stop(links.clone(), s.provider.clone(), b_box)).await;
    assert!(said.is_some_and(|said| said.is_ok()));
    let next = jobs.iter_mut().find_map(|job| job.try_take());
    assert!(next.is_some(), "a job's turn");
    assert!(jobs.iter_mut().all(|job| job.try_take().is_none()), "past the limit");
}

/// Threads in line at two full providers hold back no one who asks for a
/// third with room, even while the queue's own look is busy.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_on_two_full_providers_holds_no_one_back_at_a_third() {
    let mock = Mock { isolated: true, ..Mock::default() };
    let mut m = setup_many("sandbox-cap-third", &[("First", mock), ("Second", mock), ("Third", mock)]).await;
    let ids: Vec<String> = m.provs.iter().map(|p| p.provider.id.to_string()).collect();
    for id in &ids[..2] {
        m.member.done("sandbox_provider.update", json!({ "provider": id, "max_threads": 1 }));
    }
    let (_a, mut conn_a) = rested_at(&mut m, "Rests", 0).await;
    let (_b, _conn_b) = at_work_at(&mut m, "Works", 1).await;
    let x = queues_at(&mut m, "Waits at the first", &format!("sandbox:{}", ids[0])).await;
    looked_over(&m.hub.sandbox_links).await;
    // The next look stops the idle one for it, which takes a while.
    std::fs::write(m.provs[0].here.join("stop-gate"), "").unwrap();
    rest_a_while(&m.clock);
    m.hub.sandbox_links.waits_for_room([Some(m.provs[0].provider.id.clone())]);
    conn_a.closed().await;
    let calls = m.provs[0].here.join("stop-calls");
    wait_for("the stop to be asked", || !lines(&calls).is_empty()).await;
    let both = queues_at(&mut m, "Waits at both", &format!("sandbox:{},{}", ids[0], ids[1])).await;
    assert_eq!(waits_for(&mut m.member, &both), json!({ "kind": "sandbox" }), "at either");
    let third = thread_at(&mut m, "At the third", &format!("sandbox:{}", ids[2]));
    m.member.done("thread.send", json!({ "thread": third, "text": "Go" }));
    let mut conn = m.provs[2].sandboxd.next().await;
    start_turn(&mut conn, &third).await;
    assert!(m.provs[0].here.join("stop-gate").exists() && state_of(&mut m.member, &both) == "queued", "that look still busy");
    std::fs::remove_file(m.provs[0].here.join("stop-gate")).unwrap();
    let mut conn_x = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn_x, &x).await;
}

/// A thread's sandbox destroyed at a full provider: its room is the next
/// one's only once it is gone, never while it is being destroyed, nor when
/// it could not be, through a restart of the hub.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_being_destroyed_keeps_its_room_until_it_is_gone() {
    let mut m = setup_many("sandbox-cap-teardown", &[("Mock Cloud", CLOUD)]).await;
    let (id, here) = (m.provs[0].provider.id.to_string(), m.provs[0].here.clone());
    m.member.done("sandbox_provider.update", json!({ "provider": id, "max_sandboxes": 1 }));
    let (a, _conn_a) = rested_at(&mut m, "Goes", 0).await;
    let b = queues_at(&mut m, "Waits", &format!("sandbox:{id}")).await;
    looked_over(&m.hub.sandbox_links).await;
    let made = |here: &Path| lines(&here.join("create-calls")).len();

    // Being destroyed.
    std::fs::write(here.join("destroy-gate"), "").unwrap();
    std::fs::write(here.join("destroy-fails"), "").unwrap();
    let (links, torn) = (m.hub.sandbox_links.clone(), a.clone());
    let teardown = tokio::spawn(async move { links.teardown(&torn, None).await });
    wait_for("the destroy to be asked", || !lines(&here.join("destroy-calls")).is_empty()).await;
    assert_eq!(m.hub.sandbox_links.binding(&a).unwrap().state, BindingState::Destroying);
    looked_over(&m.hub.sandbox_links).await;
    assert_eq!((state_of(&mut m.member, &b).as_str(), made(&here)), ("queued", 1), "it runs still");
    // Not destroyed.
    std::fs::remove_file(here.join("destroy-gate")).unwrap();
    assert!(teardown.await.unwrap());
    looked_over(&m.hub.sandbox_links).await;
    assert_eq!((state_of(&mut m.member, &b).as_str(), made(&here)), ("queued", 1), "it may run still");
    assert_eq!(m.hub.sandbox_links.thread_vm_counts().unwrap()[&m.provs[0].provider.id].live, 1);
    let mut m = m.restart().await;
    m.hub.sandbox_links.waits_for_room([Some(m.provs[0].provider.id.clone())]);
    looked_over(&m.hub.sandbox_links).await;
    assert_eq!((state_of(&mut m.member, &b).as_str(), made(&here)), ("queued", 1), "nor after a restart");
    // Gone.
    std::fs::remove_file(here.join("destroy-fails")).unwrap();
    m.hub.sandbox_links.reap_now().await;
    assert!(m.hub.sandbox_links.binding(&a).is_none());
    let mut conn_b = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn_b, &b).await;
    assert_eq!((made(&here), boxes(&here).len()), (2, 1));
}

/// The same of one let go for a fresh one, its binding forgotten at once: at
/// a provider that cannot destroy it, it has its room until the reaper did,
/// through a restart of the hub.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_let_go_and_not_destroyed_keeps_its_room() {
    let mut m = setup_many_with("sandbox-cap-expire", &[("Mock Cloud", CLOUD)], |config| config.sandbox_wake_ms = 1_500).await;
    let (id, here) = (m.provs[0].provider.id.to_string(), m.provs[0].here.clone());
    m.member.done("sandbox_provider.update", json!({ "provider": id, "max_sandboxes": 1 }));
    for file in ["never-runs", "destroy-gate", "destroy-fails"] {
        std::fs::write(here.join(file), "").unwrap();
    }
    let a = thread_at(&mut m, "Never runs", &format!("sandbox:{id}"));
    m.member.done("thread.send", json!({ "thread": a, "text": "Go" }));
    wait_for("the destroy to be asked", || !lines(&here.join("destroy-calls")).is_empty()).await;
    std::fs::remove_file(here.join("never-runs")).unwrap();
    let b = queues_at(&mut m, "Waits", &format!("sandbox:{id}")).await;
    std::fs::remove_file(here.join("destroy-gate")).unwrap();
    wait_for("the first to be forgotten", || m.hub.sandbox_links.binding(&a).is_none()).await;
    // Its message waits still, and would be tried again ahead of the other.
    m.member.done("thread.archive", json!({ "thread": a }));
    looked_over(&m.hub.sandbox_links).await;
    let made = |here: &Path| lines(&here.join("create-calls")).len();
    assert_eq!((state_of(&mut m.member, &b).as_str(), made(&here), boxes(&here).len()), ("queued", 1, 1));
    let mut m = m.restart().await;
    m.hub.sandbox_links.waits_for_room([Some(m.provs[0].provider.id.clone())]);
    looked_over(&m.hub.sandbox_links).await;
    assert_eq!((state_of(&mut m.member, &b).as_str(), made(&here)), ("queued", 1), "it may run still");
    std::fs::remove_file(here.join("destroy-fails")).unwrap();
    m.hub.sandbox_links.reap_now().await;
    let mut conn = m.provs[0].sandboxd.next().await;
    assert_eq!((made(&here), boxes(&here)), (2, vec![conn.sandbox.clone()]), "one at a time");
    start_turn(&mut conn, &b).await;
}

/// People write to one thread after another at a full provider, each let in
/// by an idle one put to sleep: a job waiting there has a turn after four
/// of them, never none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_has_a_turn_however_many_threads_people_write_to() {
    use pill_hub::placement::Ask;
    let mut m = setup_many("sandbox-cap-people", &[("Mock Cloud", CLOUD)]).await;
    let provider = m.provs[0].provider.id.clone();
    let links = m.hub.sandbox_links.clone();
    let scheduler = links.scheduler_for_tests().expect("the hub counts its sandboxes");
    m.member.done("sandbox_provider.update", json!({ "provider": provider, "max_sandboxes": 1 }));
    m.member.get("read", json!({ "name": "places.list", "args": {} }));
    let ask = Ask { group: "p".into(), thread: None, high_priority: false, run_next: false, candidates: vec![provider.clone()], pinned: true, overflow: false, out: Default::default(), since: tokio::time::Instant::now(), not_before: None, capacity_key: None, spooled: true, existing_sandbox: None };
    let (_first, mut idle) = rested_at(&mut m, "First", 0).await;
    let mut job = scheduler.ask(ask);
    let mut threads = Vec::new();
    for n in 1..=5 {
        threads.push(queues_at(&mut m, &format!("Thread {n}"), &format!("sandbox:{provider}")).await);
        m.clock.advance(1_000);
    }
    looked_over(&links).await;
    for thread in &threads[..4] {
        rest_a_while(&m.clock);
        links.waits_for_room([Some(provider.clone())]);
        idle.closed().await;
        let mut conn = m.provs[0].sandboxd.next().await;
        let seq = start_turn(&mut conn, thread).await;
        assert!(job.try_take().is_none(), "a person waits on this one");
        let last = end_turn(&mut conn, thread, seq).await;
        m.member.at_rest(thread.as_str(), last - 1, WITHIN);
        idle = conn;
    }
    looked_over(&links).await;
    rest_a_while(&m.clock);
    links.waits_for_room([Some(provider.clone())]);
    idle.closed().await;
    let grant = tokio::time::timeout(WITHIN, job.granted()).await.expect("the job's turn").ok();
    assert!(grant.is_some());
    looked_over(&links).await;
    assert_eq!(state_of(&mut m.member, &threads[4]), "queued");
    drop(grant);
    let mut conn = m.provs[0].sandboxd.next().await;
    start_turn(&mut conn, &threads[4]).await;
}

/// Once the hub refuses its links (a drain, a stop, a demotion), a
/// transfer over a thread's sandbox link already live is still served, as
/// links already served end as they would: a job finishing as the hub
/// drains hands its files back on it, never failed for the refusal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_sandbox_link_still_serves_a_transfer_once_the_hub_refuses_its_links() {
    let mut s = setup("sandbox-refused-live-transfer", true).await;
    let thread = thread_in(&mut s, "Handing back");
    let (links, t, p) = (s.hub.sandbox_links.clone(), thread.clone(), s.provider.clone());
    let made = tokio::spawn(async move { links.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    let _conn = s.sandboxd.next().await;
    let link = made.await.unwrap().expect("the thread's sandbox is made and its link welcomed");

    s.hub.sandbox_links.refuse_dial();
    assert!(!s.hub.sandbox_links.dialling());
    let (served, pin) = tokio::time::timeout(Duration::from_secs(5), s.hub.sandbox_links.ensure_connected_for_thread(&thread, Some(&link)))
        .await
        .expect("served at once")
        .expect("served over its live link")
        .expect("the thread runs in a sandbox");
    assert_eq!(served, link);
    assert!(s.hub.sandbox_links.has_active_transfer(&thread), "pinned awake for the transfer");
    drop(pin);
    assert!(!s.hub.sandbox_links.has_active_transfer(&thread));
}
