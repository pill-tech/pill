//! A cloud sandbox's unpublished commits outlive it (#32442): before an
//! idle thread's sandbox sleeps, or is let go while its thread lives on,
//! the hub bundles each repository's committed branch past its base there
//! and keeps it as a hub-local branch handoff (never pushed; committed
//! objects alone). A sandbox made fresh in place of one that was lost
//! tells its first turn, once, in that turn's context (never its opening),
//! what was kept and how to fetch it; a plain wake tells nothing. A
//! sandbox that hangs, a link that is down or a bundle too large never
//! holds a sleep up past its budget.
//!
//! The provider and sandbox server are the stand-ins of `sandbox_threads`
//! (trimmed): a shell plugin keeping each sandbox as a folder, and a
//! WebSocket server in this process that says `git_handoff` and answers
//! the hub's bundle orders with the engine a node runs, in a repository
//! on the test's disk.
//!
//! Run with `cargo test -p pill-hub --test sandbox_links sandbox_sleep_checkpoint::`.
//!
//! Unix only: its stand-in sandbox provider is a `/bin/sh` script.
#![cfg(unix)]

use crate::common;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::sandbox_links::BindingState;
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_proto::sandbox_tunnel::{b64_decode, b64_encode, GatewayHttpReq};
use pill_proto::wire::{Ack, Applied, Carries, GitBundleExported, GitBundlePiece, GitCheckpointBranchesResult, Hello, HubFrame, NodeFrame, StartTurn, TurnOutcome, GIT_CHECKPOINT_BRANCHES_FEATURE, GIT_HANDOFF_FEATURE, GIT_HANDOFF_INLINE_MOST, THREAD_BASES_FEATURE, WIRE_VERSION};
use pill_proto::{IdGen, SandboxProvider, ThreadId, Workspace, WORKSPACE_KEY};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const WITHIN: Duration = Duration::from_secs(30);

/// The stand-in provider. Each sandbox is a folder under `boxes/`, its
/// state in `state` and the secret its `exec` was given in `secret`. It
/// notes every call beside itself (`created-args`, `resumes`, `stops`,
/// `destroyed`, `endpoints`, `execs`). `no-isolated` beside it: its
/// `create` takes no `--isolated`; `expire`: its snapshots are gone;
/// `closed-inbound`: the most closed inbound mode `describe` names;
/// `inbound-modes`: the only `--inbound` modes `create` takes (one a line,
/// any other refused with `invalid_input`, as `pill-sandbox-lab` does);
/// `refuse`: `create` fails with the code it holds; `create-wait`: the
/// seconds `create` takes; `never-runs`: its sandboxes never get past
/// `starting`; `resume-fail`: `resume` fails with `unavailable`;
/// `resume-wait`: the seconds `resume` takes; `max-running`: `resume`
/// fails while that many of its sandboxes run, with `capacity_exhausted`
/// (or the code `full-code` holds), or with `full-untyped` beside it as an
/// HTTP 503 with no code (as `offbox-server` says `max concurrent VMs`);
/// every `stop` tried is noted in `stop-tries` (and every `stop` asked,
/// of a sandbox it has or not, in `stop-calls`); `stop-gate`: each `stop`
/// waits while it is there (`destroy-gate`: each `destroy`); `destroy-strict`: `destroy` of a sandbox it
/// does not have says `not_found`; `resume-forgets`: a woken
/// sandbox's server did not come back (its secret is gone, so it is
/// refused until a bootstrap); `no-endpoint`: `endpoint`
/// fails with `unavailable` (beside the plugin: for every sandbox; in a
/// sandbox's own folder: for that one alone); `destroy-fails`: `destroy` fails with
/// `unavailable`; `stop-fails`: `stop` fails with `unavailable`;
/// `workspace-at`: the workspace a sandbox's `PREPARE` says it made;
/// `list-fails`: `list` fails with `unavailable`; `lists-boxes`: `list`
/// names each sandbox not stopped (else it names none); every `status`
/// asked is noted in `statuses`;
/// `real-exec`: `exec` runs what it is asked for
/// real, in the sandbox's folder, with `pill` there its `PILL_SANDBOX_HOME`
/// and only `old` (the image's own programs) and `tools` on its `PATH`,
/// each run's kind and exit code noted in `real-execs` ([`real_exec`]); a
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
  sleep "$(cat "$here/create-wait" 2>/dev/null || echo 0.3)"
  echo "$*" >> "$here/created-args"
  if [ -f "$here/refuse" ]; then echo "{\"error\":{\"code\":\"$(cat "$here/refuse")\",\"message\":\"cannot make one now\"}}"; exit 1; fi
  if [ -f "$here/inbound-modes" ]; then
    mode=""; prev=""; for a in "$@"; do [ "$prev" = "--inbound" ] && mode="$a"; prev="$a"; done
    if [ -n "$mode" ] && ! grep -qx -- "$mode" "$here/inbound-modes"; then echo "{\"error\":{\"code\":\"invalid_input\",\"message\":\"unknown inbound mode $mode\"}}"; exit 2; fi
  fi
  n="sb-$$"; mkdir "$root/$n"
  if [ -f "$here/never-runs" ]; then echo starting > "$root/$n/state"; else echo running > "$root/$n/state"; fi
  echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; echo "$1" >> "$here/statuses"; [ -d "$root/$1" ] || gone; echo "{\"id\":\"$1\",\"state\":\"$(cat "$root/$1/state")\"}" ;;
endpoint) shift; id="$1"; [ -d "$root/$id" ] || gone
  if [ -f "$here/no-endpoint" ] || [ -f "$root/$id/no-endpoint" ]; then echo '{"error":{"code":"unavailable","message":"no endpoint now"}}'; exit 1; fi
  echo "$id" >> "$here/endpoints"
  echo "{\"url\":\"http://127.0.0.1:$(cat "$here/port")/?_token=tok-$id\",\"port\":41932,\"public\":false}" ;;
exec) shift; id="$1"; [ -d "$root/$id" ] || exit 1
  if [ -f "$here/real-exec" ]; then shift
    case "$*" in *sandbox-secret*) kind=bootstrap ;; *"uname -s"*) kind=probe ;; *sha256sum*) kind=finish ;; *"base64 -d"*) kind=stage ;; *) kind=other ;; esac
    ( cd "$root/$id" && HOME="$root/$id" PILL_SANDBOX_HOME="$root/$id/pill" PILL_SANDBOX_NO_LINK=1 PILL_SANDBOX_RESERVED_PORTS="$root/$id/reserved-ports" PATH="$here/old:$here/tools" "$@" ); rc=$?
    echo "$kind $rc" >> "$here/real-execs"
    if [ "$kind" = bootstrap ] && [ $rc -eq 0 ]; then cp "$root/$id/pill/sandbox-secret" "$root/$id/secret"; echo "$id" >> "$here/execs"
      n="$root/$id/pill/bin/pill-node"; [ -x "$n" ] || n="$here/old/pill-node"
      if [ -x "$n" ]; then "$n" --version | { read -r _ v _; echo "$v"; } > "$root/$id/serving"; fi
    fi
    exit $rc
  fi
  case "$*" in *sandbox-secret*) cat > "$root/$id/secret"; echo "$id" >> "$here/execs" ;; *"pwd -P"*) cat > /dev/null; [ -f "$here/workspace-at" ] && cat "$here/workspace-at" ;; *) cat > /dev/null ;; esac ;;
resume) shift; id="$1"; sleep "$(cat "$here/resume-wait" 2>/dev/null || echo 0.3)"; echo "$id" >> "$here/resumes"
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
  if [ -f "$here/stop-fails" ]; then echo '{"error":{"code":"unavailable","message":"cannot stop now"}}'; exit 1; fi
  echo stopped > "$root/$id/state"; echo "$id" >> "$here/stops"; echo "{\"id\":\"$id\",\"state\":\"stopped\"}" ;;
destroy) shift
  while [ -f "$here/destroy-gate" ]; do sleep 0.05; done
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
struct Conn {
    socket: WebSocketStream<TcpStream>,
    sandbox: String,
    have: Vec<Ack>,
}

/// The stand-in sandbox server: listens where the plugin's `endpoint`
/// points, takes `/ws` only with the secret put in the sandbox named by the
/// endpoint's key, says hello as a node does (`git_handoff` among what it
/// speaks when `git-handoff` is beside the plugin, `git_checkpoint_branches`
/// when `git-branches` is), and hands each welcomed
/// connection to the test.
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
                let which = Arc::new(Mutex::new(None::<String>));
                let noted = which.clone();
                let boxes = here.join("boxes");
                // Its shape is tungstenite's: a refusal is an HTTP response.
                #[allow(clippy::result_large_err)]
                let check = move |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                    use tokio_tungstenite::tungstenite::http;
                    let sandbox = req.uri().query().and_then(|q| q.strip_prefix("_token=tok-")).unwrap_or_default().to_owned();
                    let kept = std::fs::read_to_string(boxes.join(&sandbox).join("secret")).unwrap_or_default();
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
                    features: ["gateway_tunnel", THREAD_BASES_FEATURE].into_iter().chain(here.join("git-handoff").exists().then_some(GIT_HANDOFF_FEATURE)).chain(here.join("git-branches").exists().then_some(GIT_CHECKPOINT_BRANCHES_FEATURE)).map(str::to_owned).collect(),
                    node: IdGen::new().id(1),
                    key: "a-sandbox-servers-own-key".into(),
                    engine: "stand-in".into(),
                    version: pill_hub::config::VERSION.to_owned(),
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
                                let _ = tx.send(Conn { socket, sandbox, have: welcome.have });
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

/// The engine a node runs, answering a bundle order from `repo`: inline,
/// or staged under `token` in `staged` when large.
fn export_answer(o: &pill_proto::wire::GitBundleExport, repo: &Path, out: &Path, token: &str, staged: &mut HashMap<String, Vec<u8>>) -> NodeFrame {
    let b64 = base64::engine::general_purpose::STANDARD;
    let request = pill_git_handoff::ExportRequest { folder: repo, branch: o.branch.as_deref(), commit: o.commit.as_deref(), base: o.base.as_deref(), max_bytes: o.max_bytes, skip_dirty: o.skip_dirty, out };
    let base = GitBundleExported { id: o.id.clone(), ..Default::default() };
    NodeFrame::GitBundleExported(match pill_git_handoff::Git::default().export(&request) {
        Ok(info) => {
            let bytes = std::fs::read(out).unwrap();
            if bytes.len() as u64 <= GIT_HANDOFF_INLINE_MOST {
                GitBundleExported { info: Some(info), base64: Some(b64.encode(&bytes)), ..base }
            } else {
                staged.insert(token.to_owned(), bytes);
                GitBundleExported { info: Some(info), token: Some(token.to_owned()), ..base }
            }
        }
        Err(why) => GitBundleExported { error: Some(why), ..base },
    })
}

/// An order that asks to be applied, answered as applied.
fn applied_for(frame: &HubFrame) -> Option<NodeFrame> {
    let id = match frame {
        HubFrame::CreateThread(create) => create.id.clone(),
        HubFrame::Settings(settings) => settings.id.clone(),
        HubFrame::Tools(tools) => tools.id.clone(),
        _ => return None,
    };
    Some(NodeFrame::Applied(Applied { id, ok: true, error: None, stopped: false, rotated: false }))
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
            if let Some(answer) = applied_for(&frame) {
                self.send(&answer).await;
            }
        }
    }

    /// Runs the turn the hub sends: started, a model request through the
    /// gateway tunnel, its answer, a line, ended. The turn, and the last
    /// piece's number.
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

    /// Serves what a sleep sends until the hub closes the link: each
    /// bundle order answered from `repo` by the engine a node runs (never,
    /// when `hang`), each order that asks to be applied answered (the
    /// take-backs' barrier among them). How many exports were asked.
    async fn serve_until_closed(&mut self, repo: &Path, scratch: &Path, hang: bool) -> usize {
        self.serve_all(repo, scratch, Served { hang, ..Served::default() }).await.exports
    }

    /// [`Conn::serve_until_closed`], as `served` says: what was asked.
    async fn serve_all(&mut self, repo: &Path, scratch: &Path, mut served: Served) -> Served {
        loop {
            match self.next().await {
                Ok(frame) => self.answer(frame, repo, scratch, &mut served).await,
                Err(why) if why.starts_with("closed") => return served,
                Err(why) => panic!("the link was not closed: {why}"),
            }
        }
    }

    /// Serves what a refresh asks, the link left open, until `done`: what
    /// was asked.
    async fn serve_while_open(&mut self, what: &str, repo: &Path, scratch: &Path, mut done: impl FnMut(&Served) -> bool) -> Served {
        let mut served = Served::default();
        let until = tokio::time::Instant::now() + WITHIN;
        while !done(&served) {
            assert!(tokio::time::Instant::now() < until, "waited for {what}: {} list(s), {} export(s) asked", served.lists, served.exports);
            if let Ok(frame) = tokio::time::timeout(Duration::from_millis(50), self.next()).await {
                let frame = frame.unwrap_or_else(|why| panic!("waiting for {what}: {why}"));
                self.answer(frame, repo, scratch, &mut served).await;
            }
        }
        served
    }

    /// Answers one order from `repo` as a node does. A list of branches
    /// fails while `list-fails` is in `scratch`, is said cut short while
    /// `list-partial` is, and names what `list-omits` holds as left out.
    async fn answer(&mut self, frame: HubFrame, repo: &Path, scratch: &Path, served: &mut Served) {
        let b64 = base64::engine::general_purpose::STANDARD;
        if matches!(frame, HubFrame::GitCheckpointBranches(_) | HubFrame::GitBundleExport(_) | HubFrame::GitBundleReadPiece(_)) {
            served.asked.push(std::time::Instant::now());
        }
        // Each of these runs `git status` on a node.
        let looks = match &frame {
            HubFrame::GitCheckpointBranches(o) => Some(&o.folder),
            HubFrame::GitBundleExport(o) if !o.skip_dirty => Some(&o.folder),
            _ => None,
        };
        let is_slow = served.slow_folder.as_ref().is_some_and(|slow| looks.is_some_and(|folder| folder.as_ref() == Some(&slow.folder)));
        let answer = match frame {
            HubFrame::GitCheckpointBranches(o) => {
                served.lists += 1;
                if served.no_list || (o.folder.is_some() && o.folder == served.hang_folder) {
                    return;
                }
                let base = GitCheckpointBranchesResult { id: o.id, ..Default::default() };
                NodeFrame::GitCheckpointBranchesResult(if scratch.join("list-fails").exists() {
                    GitCheckpointBranchesResult { error: Some("git for-each-ref failed: a disk that does not answer".into()), ..base }
                } else {
                    let l = served.listed.clone().unwrap_or_else(|| candidates(repo));
                    GitCheckpointBranchesResult { branches: l.branches, omitted: l.omitted.into_iter().chain(lines(&scratch.join("list-omits"))).collect(), partial: l.partial || scratch.join("list-partial").exists(), origin_url: l.origin_url, ..base }
                })
            }
            HubFrame::GitBundleExport(o) => {
                served.exports += 1;
                if served.hang || (o.folder.is_some() && o.folder == served.hang_folder) {
                    return;
                }
                tokio::time::sleep(served.export_takes).await;
                let named = pill_git_handoff::unique_name(&format!("gh-{}-", self.sandbox));
                export_answer(&o, repo, &scratch.join(&named), &named, &mut served.staged)
            }
            HubFrame::GitBundleReadPiece(o) => {
                let bytes = served.staged.get(&o.token).cloned().unwrap_or_default();
                let end = ((o.offset + o.length) as usize).min(bytes.len());
                if o.release {
                    served.staged.remove(&o.token);
                }
                NodeFrame::GitBundlePiece(GitBundlePiece { id: o.id, offset: o.offset, size: bytes.len() as u64, base64: Some(b64.encode(&bytes[o.offset as usize..end])), error: None })
            }
            other => match applied_for(&other) {
                Some(answer) => answer,
                None => return,
            },
        };
        if !is_slow {
            return self.send(&answer).await;
        }
        let (Some(slow), Some(clock)) = (&mut served.slow_folder, &mut served.clock) else { panic!("a slow folder is served by a clock held") };
        served.late.push((clock.now + slow.takes, answer));
        clock.advance(slow.waits.pop_front().expect("an order of the slow folder its test did not expect")).await;
        // As a node does, one the hub gave up is answered too, once done.
        let now = clock.now;
        for (_, answer) in served.late.extract_if(.., |(at, _)| *at <= now).collect::<Vec<_>>() {
            self.send(&answer).await;
        }
    }
}

/// What a stand-in was asked for checkpoints, and how it answers.
#[derive(Default)]
struct Served {
    /// Lists of branches asked, and bundles.
    lists: usize,
    exports: usize,
    staged: HashMap<String, Vec<u8>>,
    /// No bundle order is answered.
    hang: bool,
    /// No list order is.
    no_list: bool,
    /// What a list says, read already. None: read as it is asked.
    listed: Option<pill_git_handoff::CheckpointCandidates>,
    /// Neither is, of this folder.
    hang_folder: Option<String>,
    /// How long each bundle takes.
    export_takes: Duration,
    /// A folder slow to look at. The sleep then waits by a clock held
    /// ([`sleep_listed`]).
    slow_folder: Option<SlowFolder>,
    clock: Option<HeldClock>,
    /// Answers under way, and when by that clock each is sent.
    late: Vec<(Duration, NodeFrame)>,
    /// When the sleep began ([`sleep_listed`]), and when each order of a
    /// checkpoint came.
    began: Option<std::time::Instant>,
    asked: Vec<std::time::Instant>,
}

/// A folder in which `git status` takes long: its list, and a bundle not
/// told to leave it be, are answered so much later.
struct SlowFolder {
    folder: String,
    takes: Duration,
    /// How far the clock is moved on at each such order, in turn: past when
    /// the hub gives it up, or to its answer.
    waits: VecDeque<Duration>,
}

/// The clock a sweep waits by, moved on by its test alone: what Git, the
/// disk and a busy machine take is none of its time.
struct HeldClock {
    moves: mpsc::UnboundedSender<(Duration, oneshot::Sender<()>)>,
    /// How far it was moved on.
    now: Duration,
}

impl HeldClock {
    /// Runs `sweep` by such a clock, on a runtime of its own (tokio pauses a
    /// runtime's whole clock, and only one of a single thread): the hub and
    /// its stand-ins keep theirs. Once this is dropped it runs on by itself.
    fn over(sweep: impl std::future::Future<Output = usize> + Send + 'static) -> (HeldClock, tokio::task::JoinHandle<usize>) {
        let (moves, mut asked) = mpsc::unbounded_channel::<(Duration, oneshot::Sender<()>)>();
        let swept = tokio::task::spawn_blocking(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
            runtime.block_on(async move {
                // A paused clock leaps to its next timer whenever its runtime
                // has nothing to run, unless blocking work is under way.
                let (held, until_dropped) = std::sync::mpsc::channel::<()>();
                tokio::task::spawn_blocking(move || until_dropped.recv());
                let sweep = tokio::spawn(sweep);
                while let Some((by, moved)) = asked.recv().await {
                    tokio::time::advance(by).await;
                    let _ = moved.send(());
                }
                tokio::time::resume();
                let slept = sweep.await.unwrap();
                drop(held);
                slept
            })
        });
        (HeldClock { moves, now: Duration::ZERO }, swept)
    }

    async fn advance(&mut self, by: Duration) {
        let (moved, done) = oneshot::channel();
        self.moves.send((by, moved)).expect("the sweep's runtime");
        done.await.expect("the sweep's runtime");
        self.now += by;
    }
}

impl Served {
    /// From the first order of a checkpoint to its last: what its budget
    /// bounds, the last sent while some of it was left. Never the rest of
    /// the sleep (its take-backs, its provider's stop), which a busy machine
    /// makes as long as it likes.
    ///
    /// Held to less than the whole budget: a budget twice as long has the
    /// last order come just as the right one would have run out.
    fn asked_for(&self) -> Duration {
        self.asked.last().zip(self.asked.first()).map(|(last, first)| *last - *first).expect("a checkpoint's orders")
    }

    /// From the sleep's start to its checkpoint's first order.
    fn asked_after(&self) -> Duration {
        *self.asked.first().expect("a checkpoint's orders") - self.began.expect("a sleep")
    }
}

/// What a node lists of `repo`.
fn candidates(repo: &Path) -> pill_git_handoff::CheckpointCandidates {
    pill_git_handoff::Git::default().list_checkpoint_candidates(repo, repo.parent().unwrap()).unwrap()
}

struct Setup {
    _scratch: Scratch,
    here: PathBuf,
    hub: Hub,
    clock: Arc<ManualClock>,
    member: Client,
    sandboxd: Sandboxd,
    provider: SandboxProvider,
    /// A second provider, for a thread moved to it.
    other_here: PathBuf,
    other_sandboxd: Sandboxd,
    other: SandboxProvider,
    /// The thread's repository, as its sandbox holds it, and its origin.
    repo: PathBuf,
    origin: PathBuf,
    /// Where the stand-in node stages its bundles.
    node_dir: PathBuf,
}

/// No upkeep left running behind a command: it would pack a repository's
/// loose objects and remove their folders while a test reads them.
const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

/// Runs git as a person would: its output.
fn sh(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=Pill Test", "-c", "user.email=test@pill.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"])
        .args(NO_UPKEEP)
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?} in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A bare repository at `at` to push to. Its own config says it does no
/// upkeep after a push: git hands the other side none of a push's `-c`.
fn init_bare(at: &Path) {
    sh(at.parent().unwrap(), &["init", "-q", "--bare", "-b", "main", at.to_str().unwrap()]);
    sh(at, &["config", "receive.autogc", "false"]);
}

fn commit(repo: &Path, name: &str, body: &str, message: &str) -> String {
    std::fs::write(repo.join(name), body).unwrap();
    sh(repo, &["add", "--", name]);
    sh(repo, &["commit", "-q", "-m", message]);
    sh(repo, &["rev-parse", "HEAD"])
}

/// A hub with one stand-in provider whose sandbox server takes branch
/// handoffs, and a shallow checkout of a one-commit origin for the thread.
async fn setup(name: &str) -> Setup {
    setup_with(name, |_| ()).await
}

/// [`setup`], its hub's config changed first.
async fn setup_with(name: &str, tweak: impl FnOnce(&mut Config)) -> Setup {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let here = scratch.dir.join("plugin");
    let program = plugin(&here, true, None);
    std::fs::write(here.join("git-handoff"), "").unwrap();
    let other_here = scratch.dir.join("plugin-other");
    let other_program = plugin(&other_here, true, None);
    std::fs::write(other_here.join("git-handoff"), "").unwrap();
    let other_sandboxd = sandboxd(&other_here).await;
    let sandboxd = sandboxd(&here).await;
    let (gateway_base, _seen) = gateway().await;
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.models_address = Some(gateway_base);
    config.sandbox_loopback_endpoints = true;
    config.sandbox_idle_ms = 60_000;
    config.sandbox_check_ms = 3_600_000;
    tweak(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Mock Cloud" }));
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": other_program.display().to_string(), "name": "Other Cloud" }));
    let providers = hub.record.read(|s| s.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers;
    let provider = providers.iter().find(|p| p.name == "Mock Cloud").cloned().expect("the provider");
    let other = providers.iter().find(|p| p.name == "Other Cloud").cloned().expect("the other provider");
    // origin at B0, and the thread's depth-1 checkout of it.
    let git = scratch.dir.join("git");
    std::fs::create_dir_all(&git).unwrap();
    let origin = git.join("origin.git");
    init_bare(&origin);
    let dev = git.join("dev");
    sh(&git, &["clone", "-q", &format!("file://{}", origin.display()), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let repo = git.join("sandbox-checkout");
    sh(&git, &["clone", "-q", "--depth=1", &format!("file://{}", origin.display()), repo.to_str().unwrap()]);
    let node_dir = git.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    Setup { _scratch: scratch, here, hub, clock, member, sandboxd, provider, other_here, other_sandboxd, other, repo, origin, node_dir }
}

/// A thread of a project, whose target is the provider.
fn project_thread(s: &mut Setup, title: &str) -> ThreadId {
    let project = s.member.created("project.create", json!({ "name": format!("Pill · {title}") }));
    let thread = s.member.created("thread.create", json!({ "title": title, "harness": "a-harness", "project": project }));
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.provider.id) }));
    ThreadId::parse(&thread).unwrap()
}

/// The thread's idle sandbox put to sleep by the reaper while `conn`
/// serves it: how many exports it asked, and how many sandboxes slept.
async fn sleep_served(s: &Setup, conn: &mut Conn, hang: bool) -> (usize, usize) {
    s.clock.advance(120_000);
    let links = s.hub.sandbox_links.clone();
    let reaped = tokio::spawn(async move { links.reap_now().await });
    let exports = conn.serve_until_closed(&s.repo, &s.node_dir, hang).await;
    (exports, reaped.await.unwrap())
}

const BACKUP: &str = "[Previous sandbox backup]";

fn context_of(turn: &StartTurn) -> String {
    turn.message.context.clone().unwrap_or_default()
}

fn opening_of(turn: &StartTurn) -> String {
    turn.opening.as_ref().map(|o| serde_json::to_string(o).unwrap()).unwrap_or_default()
}

/// The whole life of a checkpoint: kept as an idle sandbox sleeps, nothing
/// said on a plain wake, kept once across sleeps with nothing new, told
/// once to the first turn of the sandbox made fresh when the old one is
/// lost (and never after), fetchable whole and committed work alone; let
/// go when its repository is clean again. Its thread archived, it is told
/// to no one, but stays fetchable by its id for whoever finishes the work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sleeping_sandboxs_unpublished_commits_are_kept_and_told_once_to_its_replacement() {
    let mut s = setup("sandbox-sleep-checkpoint").await;
    let thread = project_thread(&mut s, "Ship the fix");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Fix it" }));
    let mut conn = s.sandboxd.next().await;
    let first_box = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Committed locally.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);

    // Its work, committed but never published, beside an untracked file and
    // an uncommitted edit.
    sh(&s.repo, &["checkout", "-q", "-b", "fix/sleepy"]);
    commit(&s.repo, "fix.txt", "fixed\n", "Fix one");
    let head = commit(&s.repo, "fix.txt", "fixed\nfor good\n", "Fix two");
    std::fs::write(s.repo.join("scratch.txt"), "never kept\n").unwrap();
    std::fs::write(s.repo.join("README.md"), "hi\nhalf-done\n").unwrap();

    // 1. Asleep: kept on the hub first, then stopped.
    let (exports, slept) = sleep_served(&s, &mut conn, false).await;
    assert_eq!((exports, slept), (1, 1));
    assert_eq!(lines(&s.here.join("stops")), vec![first_box.clone()]);
    let handoffs = pill_hub::git_handoff::Store::of(&s.hub.config.data).unwrap();
    let project = s.hub.record.read({
        let thread = thread.clone();
        move |store| store.find::<pill_proto::Thread>(thread.as_str())
    })
    .await
    .unwrap()
    .unwrap()
    .project
    .unwrap();
    let clock = s.clock.clone();
    let all = |handoffs: &pill_hub::git_handoff::Store| handoffs.list(project.as_str(), &pill_hub::git_handoff::Filter { limit: 100, include_auto: true, ..Default::default() }, clock.now()).unwrap();
    let kept = all(&handoffs);
    assert_eq!(kept.len(), 1, "{kept:?}");
    let gho = kept[0].id.clone();
    assert!(gho.starts_with("gho_"));
    assert_eq!((kept[0].branch.as_str(), kept[0].commit.as_str(), kept[0].commit_count, kept[0].dirty), ("fix/sleepy", head.as_str(), 2, true));
    assert_eq!(kept[0].source_thread, thread.to_string());
    assert!(kept[0].auto && kept[0].item.is_none(), "the hub's own backup, for no item");
    assert!(handoffs.list(project.as_str(), &pill_hub::git_handoff::Filter { limit: 100, ..Default::default() }, s.clock.now()).unwrap().is_empty(), "never listed unless asked");
    let noted = s.hub.sandbox_links.checkpoints_of(&thread);
    assert_eq!(noted.len(), 1);
    assert_eq!((noted[0].sandbox_id.as_str(), noted[0].handoff_id.as_str(), noted[0].folder.as_str()), (first_box.as_str(), gho.as_str(), ""));
    // Committed objects alone, restorable into a fresh shallow checkout.
    let fresh = s.node_dir.join("restored");
    sh(&s.node_dir, &["clone", "-q", "--depth=1", &format!("file://{}", s.origin.display()), fresh.to_str().unwrap()]);
    let bundle = handoffs.bundle_path(project.as_str(), &gho);
    sh(&fresh, &["fetch", "-q", bundle.to_str().unwrap(), "refs/heads/fix/sleepy:refs/heads/restored"]);
    assert_eq!(sh(&fresh, &["rev-parse", "restored"]), head);
    assert_eq!(sh(&fresh, &["ls-tree", "-r", "--name-only", "restored"]), "README.md\nfix.txt");
    assert_eq!(sh(&fresh, &["show", "restored:README.md"]), "hi");

    // 2. A plain wake: the same sandbox, told nothing.
    s.member.done("thread.send", json!({ "thread": thread, "text": "Carry on" }));
    let mut conn = s.sandboxd.next().await;
    assert_eq!(conn.sandbox, first_box);
    let (turn, last) = conn.run_turn(&thread, "Carried on.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(!context_of(&turn).contains(BACKUP), "a wake is told nothing: {}", context_of(&turn));

    // 3. Asleep again with nothing new: the same handoff, kept once.
    let (exports, slept) = sleep_served(&s, &mut conn, false).await;
    assert_eq!((exports, slept), (1, 1));
    assert_eq!(all(&handoffs).len(), 1, "never kept twice");
    assert_eq!(s.hub.sandbox_links.checkpoints_of(&thread).iter().map(|cp| cp.handoff_id.clone()).collect::<Vec<_>>(), vec![gho.clone()]);

    // 4. Its snapshot lost: made again, and its first turn there is told,
    //    in its context alone.
    std::fs::write(s.here.join("expire"), "").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "And the tests" }));
    let mut conn = s.sandboxd.next().await;
    let second_box = conn.sandbox.clone();
    assert_ne!(second_box, first_box);
    assert!(s.hub.sandbox_links.needs_carryover(&thread));
    let (turn, last) = conn.run_turn(&thread, "Went on.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let context = context_of(&turn);
    assert!(context.contains(BACKUP), "the replacement's first turn is told: {context}");
    assert!(context.contains(&gho) && context.contains("fix/sleepy") && context.contains(&head[..12]), "{context}");
    assert!(context.contains("2 commits") && context.contains("uncommitted working-tree edits not included"), "{context}");
    assert!(context.contains(&format!("branch_fetch {{\"handoff\":\"{gho}\"}}")), "{context}");
    assert!(context.contains("this fresh checkout was not modified"), "{context}");
    assert!(turn.opening.is_some() && !opening_of(&turn).contains(BACKUP), "its opening is never changed");
    assert!(turn.fork.as_ref().is_some_and(|f| f.carryover), "given the conversation so far, as before");
    // Told once: let go as that turn began.
    assert!(!s.hub.sandbox_links.needs_carryover(&thread));
    assert!(s.hub.sandbox_links.checkpoints_of(&thread).is_empty());
    s.member.done("thread.send", json!({ "thread": thread, "text": "Once more" }));
    let (again, last) = conn.run_turn(&thread, "Once more.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(!context_of(&again).contains(BACKUP), "never told again");
    assert_eq!(all(&handoffs).len(), 1, "the handoff stays fetchable for its fourteen days");

    // 5. Clean again (its work merged and reset onto its base): the
    //    replacement's own checkpoint is let go at its next sleep.
    let (_, slept) = sleep_served(&s, &mut conn, false).await;
    assert_eq!(slept, 1);
    assert_eq!(s.hub.sandbox_links.checkpoints_of(&thread).iter().map(|cp| cp.sandbox_id.clone()).collect::<Vec<_>>(), vec![second_box.clone()], "reused, for the sandbox it has now");
    assert_eq!(all(&handoffs).len(), 1);
    std::fs::remove_file(s.here.join("expire")).unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Reset it" }));
    let mut conn = s.sandboxd.next().await;
    assert_eq!(conn.sandbox, second_box);
    let (_, last) = conn.run_turn(&thread, "Reset.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let base = sh(&s.repo, &["rev-parse", "origin/main"]);
    sh(&s.repo, &["reset", "-q", "--hard", &base]);
    let (exports, slept) = sleep_served(&s, &mut conn, false).await;
    assert_eq!((exports, slept), (1, 1));
    assert!(s.hub.sandbox_links.checkpoints_of(&thread).is_empty(), "a clean repository's stale checkpoint is let go");
    assert!(all(&handoffs).is_empty(), "and the hub's own backup with it, bundle and all");
    assert!(!bundle.exists());

    // 6. New work, kept at its sleep; then archived: its sandbox
    //    destroyed and its checkpoints told no more, its newest backup kept
    //    for whoever finishes its work.
    s.member.done("thread.send", json!({ "thread": thread, "text": "One more fix" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Fixed.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    commit(&s.repo, "more.txt", "more\n", "Fix three");
    sleep_served(&s, &mut conn, false).await;
    let before = all(&handoffs);
    assert_eq!(before.len(), 1);
    // More work, asleep again: the newer backup in place of the older,
    // which is pruned.
    s.member.done("thread.send", json!({ "thread": thread, "text": "And another" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Another.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let fourth = commit(&s.repo, "more.txt", "more again\n", "Fix four");
    sleep_served(&s, &mut conn, false).await;
    let noted = s.hub.sandbox_links.checkpoints_of(&thread);
    assert_eq!(noted.len(), 1);
    assert_eq!(noted[0].commit, fourth);
    let after = all(&handoffs);
    assert_eq!(after.len(), 1, "the backup it replaced was pruned: {after:?}");
    assert_ne!(after[0].id, before[0].id);
    assert!(!handoffs.bundle_path(project.as_str(), &before[0].id).exists());
    s.member.done("thread.archive", json!({ "thread": thread }));
    let destroyed = s.here.join("destroyed");
    wait_for("the sandbox to be destroyed", || lines(&destroyed).contains(&second_box)).await;
    assert!(s.hub.sandbox_links.checkpoints_of(&thread).is_empty(), "told to no one once its thread is archived");
    let kept = all(&handoffs);
    assert_eq!(kept.iter().map(|h| h.id.clone()).collect::<Vec<_>>(), vec![after[0].id.clone()], "its newest backup outlives the archive");
    assert!(kept[0].auto && kept[0].expires_at > s.clock.now());
    kept_for_another(&mut s, &project, &thread, &kept[0].id, "fix/sleepy", &fourth, None).await;
    assert!(s.sandboxd.refused.lock().unwrap().is_empty());
}

/// What a thread's tool call of `branch_list` with `args` lists: the
/// handoffs' ids, newest first.
async fn listed(s: &Setup, by: &ThreadId, args: serde_json::Value) -> Vec<String> {
    let (out, why) = pill_hub::git_handoff::call(&s.hub.way, by, "branch_list", &args).await;
    assert_eq!(why, None, "branch_list {args}");
    let out: serde_json::Value = serde_json::from_str(&out).unwrap();
    out["handoffs"].as_array().unwrap().iter().map(|h| h["handoff"].as_str().unwrap().to_owned()).collect()
}

/// The project `thread` is in.
async fn project_of(s: &Setup, thread: &ThreadId) -> pill_proto::ProjectId {
    let thread = thread.clone();
    s.hub.record.read(move |store| store.find::<pill_proto::Thread>(thread.as_str())).await.unwrap().unwrap().project.unwrap()
}

/// `gho`, `thread`'s backup of `branch` at `head` (for `item`, when one),
/// as another thread of its project finds it once `thread` is archived:
/// listed with the hub's own backups by its thread, its commit and its
/// item, never without asking for them, never resolved by its branch or
/// commit alone; fetched by its id, its bundle whole and its commits all
/// there.
async fn kept_for_another(s: &mut Setup, project: &pill_proto::ProjectId, thread: &ThreadId, gho: &str, branch: &str, head: &str, item: Option<&str>) {
    let finisher = s.member.created("thread.create", json!({ "title": "Finish it", "harness": "a-harness", "project": project }));
    let finisher = ThreadId::parse(&finisher).unwrap();
    let ids = vec![gho.to_owned()];
    assert_eq!(listed(s, &finisher, json!({ "include_auto": true, "thread": thread })).await, ids, "by its thread");
    assert_eq!(listed(s, &finisher, json!({ "include_auto": true, "commit": &head[..12] })).await, ids, "by its commit");
    assert_eq!(listed(s, &finisher, json!({ "include_auto": true, "thread": thread, "branch": branch, "commit": head })).await, ids, "by all three");
    assert!(listed(s, &finisher, json!({ "include_auto": true, "thread": finisher })).await.is_empty(), "another thread's: none");
    assert!(listed(s, &finisher, json!({ "thread": thread })).await.is_empty(), "never listed unless asked");
    assert!(listed(s, &finisher, json!({ "commit": &head[..12] })).await.is_empty(), "never listed unless asked");
    if let Some(item) = item {
        assert_eq!(listed(s, &finisher, json!({ "include_auto": true, "item": item })).await, ids, "by its item");
        assert_eq!(listed(s, &finisher, json!({ "include_auto": true, "item": item, "thread": thread })).await, ids, "by its item and thread");
        assert!(listed(s, &finisher, json!({ "item": item })).await.is_empty(), "an item's handoffs hide the hub's own unless asked");
    }
    let handoffs = pill_hub::git_handoff::Store::of(&s.hub.config.data).unwrap();
    let now = s.clock.now();
    assert!(pill_hub::git_handoff::resolve(&handoffs, project.as_str(), None, Some(branch), None, now).is_err(), "never found by its branch");
    assert!(pill_hub::git_handoff::resolve(&handoffs, project.as_str(), None, None, Some(head), now).is_err(), "never found by its commit");
    let found = pill_hub::git_handoff::resolve(&handoffs, project.as_str(), Some(gho), None, None, now).expect("fetched by its id");
    assert_eq!((found.source_thread.as_str(), found.commit.as_str(), found.item.as_deref()), (thread.as_str(), head, item));
    let bundle = handoffs.bundle_path(project.as_str(), gho);
    assert!(bundle.is_file(), "its bundle kept");
    let fresh = s.node_dir.join(format!("finished-{gho}"));
    sh(&s.node_dir, &["clone", "-q", "--depth=1", &format!("file://{}", s.origin.display()), fresh.to_str().unwrap()]);
    sh(&fresh, &["fetch", "-q", bundle.to_str().unwrap(), &format!("refs/heads/{branch}:refs/heads/finished")]);
    assert_eq!(sh(&fresh, &["rev-parse", "finished"]), head);
}

/// A sandbox let go on purpose while its thread lives on (killed for good
/// by a member) is checkpointed before it is destroyed, and its
/// replacement told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_let_go_while_its_thread_lives_is_checkpointed_first() {
    let mut s = setup("sandbox-retire-checkpoint").await;
    let thread = project_thread(&mut s, "Retired midway");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut conn = s.sandboxd.next().await;
    let first_box = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&thread, "Started.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["checkout", "-q", "-b", "feat/retired"]);
    let head = commit(&s.repo, "work.txt", "work\n", "Work");

    let links = s.hub.sandbox_links.clone();
    let torn = thread.clone();
    let teardown = tokio::spawn(async move { links.teardown(&torn, Some("the member destroyed the thread's sandbox")).await });
    let exports = conn.serve_until_closed(&s.repo, &s.node_dir, false).await;
    assert!(teardown.await.unwrap());
    assert_eq!(exports, 1);
    let destroyed = s.here.join("destroyed");
    wait_for("the sandbox to be destroyed", || lines(&destroyed).contains(&first_box)).await;
    let noted = s.hub.sandbox_links.checkpoints_of(&thread);
    assert_eq!(noted.len(), 1);
    assert_eq!((noted[0].sandbox_id.as_str(), noted[0].commit.as_str()), (first_box.as_str(), head.as_str()));

    s.member.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
    let mut conn = s.sandboxd.next().await;
    assert_ne!(conn.sandbox, first_box);
    let (turn, last) = conn.run_turn(&thread, "Went on.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(context_of(&turn).contains(BACKUP) && context_of(&turn).contains(&noted[0].handoff_id), "{}", context_of(&turn));
    assert!(s.hub.sandbox_links.checkpoints_of(&thread).is_empty());
}

/// A sandbox that never answers the bundle order holds its sleep up no
/// longer than the checkpoint's budget: it still sleeps, its grants taken
/// back and its link closed, and nothing is kept or noted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_that_hangs_still_sleeps_within_the_checkpoints_budget() {
    let mut s = setup("sandbox-sleep-hang").await;
    let thread = project_thread(&mut s, "Hangs at sleep");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["checkout", "-q", "-b", "feat/hung"]);
    commit(&s.repo, "work.txt", "work\n", "Work");

    let began = std::time::Instant::now();
    let (exports, slept) = sleep_served(&s, &mut conn, true).await;
    assert_eq!((exports, slept), (1, 1));
    let took = began.elapsed();
    assert!(took >= pill_hub::sandbox_links::CHECKPOINT_STEP_BUDGET, "it waited for the sandbox up to its step: {took:?}");
    assert!(took < pill_hub::sandbox_links::CHECKPOINT_TOTAL_BUDGET + Duration::from_secs(10), "never held up past its budget: {took:?}");
    assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Sleeping);
    assert!(s.hub.sandbox_links.checkpoints_of(&thread).is_empty());
    let handoffs = pill_hub::git_handoff::Store::of(&s.hub.config.data).unwrap();
    let project = s.hub.record.read(move |store| store.find::<pill_proto::Thread>(thread.as_str())).await.unwrap().unwrap().project.unwrap();
    assert!(handoffs.list(project.as_str(), &pill_hub::git_handoff::Filter { limit: 10, include_auto: true, ..Default::default() }, s.clock.now()).unwrap().is_empty());
}

/// A sandbox server from before branch handoffs is never asked: its sleep
/// goes on as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_that_takes_no_handoffs_is_never_asked() {
    let mut s = setup("sandbox-sleep-legacy").await;
    std::fs::remove_file(s.here.join("git-handoff")).unwrap();
    let thread = project_thread(&mut s, "An older server");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["checkout", "-q", "-b", "feat/old"]);
    commit(&s.repo, "work.txt", "work\n", "Work");
    let (exports, slept) = sleep_served(&s, &mut conn, false).await;
    assert_eq!((exports, slept), (0, 1));
    assert!(s.hub.sandbox_links.checkpoints_of(&thread).is_empty());
}

/// Runs one turn of a fresh project thread at the first provider, then
/// commits work on a branch of its own: the thread, its sandbox's
/// connection and the commit.
async fn ran_with_work(s: &mut Setup, title: &str, branch: &str) -> (ThreadId, Conn, String) {
    let thread = project_thread(s, title);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Went.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["checkout", "-q", "-B", branch]);
    let head = commit(&s.repo, &format!("{}.txt", branch.replace('/', "-")), &format!("{title}\n"), title);
    (thread, conn, head)
}

/// A member's stop, and its provider being removed, each checkpoint a
/// running sandbox first, while its link is still open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_stop_and_a_removed_provider_checkpoint_a_running_sandbox_first() {
    let mut s = setup("sandbox-stop-remove-checkpoint").await;
    let (stopped, mut conn, head) = ran_with_work(&mut s, "Stopped", "feat/stopped").await;
    let stopped_box = conn.sandbox.clone();
    let (links, provider, sandbox) = (s.hub.sandbox_links.clone(), s.provider.clone(), stopped_box.clone());
    let stop = tokio::spawn(async move { links.stop_sandbox(&provider, &sandbox).await });
    assert_eq!(conn.serve_until_closed(&s.repo, &s.node_dir, false).await, 1);
    assert!(matches!(stop.await.unwrap(), Some(Ok(_))));
    assert_eq!(s.hub.sandbox_links.binding(&stopped).unwrap().state, BindingState::Sleeping);
    let noted = s.hub.sandbox_links.checkpoints_of(&stopped);
    assert_eq!(noted.len(), 1);
    assert_eq!((noted[0].sandbox_id.as_str(), noted[0].commit.as_str(), noted[0].branch.as_str()), (stopped_box.as_str(), head.as_str(), "feat/stopped"));

    let (removed, mut conn, head) = ran_with_work(&mut s, "Removed", "feat/removed").await;
    let removed_box = conn.sandbox.clone();
    let (links, provider) = (s.hub.sandbox_links.clone(), s.provider.clone());
    let remove = tokio::spawn(async move { links.provider_removed(&provider).await });
    assert_eq!(conn.serve_until_closed(&s.repo, &s.node_dir, false).await, 1);
    remove.await.unwrap();
    let destroyed = s.here.join("destroyed");
    wait_for("both sandboxes to be destroyed", || lines(&destroyed).contains(&removed_box) && lines(&destroyed).contains(&stopped_box)).await;
    let noted = s.hub.sandbox_links.checkpoints_of(&removed);
    assert_eq!(noted.len(), 1);
    assert_eq!((noted[0].sandbox_id.as_str(), noted[0].commit.as_str()), (removed_box.as_str(), head.as_str()));
    assert_eq!(s.hub.sandbox_links.checkpoints_of(&stopped).len(), 1, "the stopped one's, kept for the sandbox made it next");
}

/// A thread moved to another provider: its running sandbox at the old one
/// is checkpointed before it is let go, and the first turn of the one
/// made at the new provider is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_moved_to_another_provider_is_told_what_its_old_sandbox_kept() {
    let mut s = setup("sandbox-switch-checkpoint").await;
    let (thread, mut conn, head) = ran_with_work(&mut s, "Moved", "feat/moved").await;
    let old_box = conn.sandbox.clone();
    s.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", s.other.id) }));
    let (links, other, moved) = (s.hub.sandbox_links.clone(), s.other.clone(), thread.clone());
    let project = s.member.thread(thread.as_str()).0["project"].as_str().map(str::to_owned);
    let ensure = tokio::spawn(async move { links.ensure_ready(&moved, std::slice::from_ref(&other), pill_hub::sandbox_links::EnsureOpts { contact: false, project, image: None }).await });
    assert_eq!(conn.serve_until_closed(&s.repo, &s.node_dir, false).await, 1, "checkpointed before it was let go");
    let mut conn = s.other_sandboxd.next().await;
    ensure.await.unwrap().unwrap();
    let destroyed = s.here.join("destroyed");
    wait_for("the old sandbox to be destroyed", || lines(&destroyed).contains(&old_box)).await;
    assert!(lines(&s.other_here.join("created-args")).len() == 1);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Carry on there" }));
    let (turn, last) = conn.run_turn(&thread, "Carried on.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let context = context_of(&turn);
    assert!(context.contains(BACKUP) && context.contains("feat/moved") && context.contains(&head[..12]), "{context}");
    assert!(s.hub.sandbox_links.checkpoints_of(&thread).is_empty(), "told once");
}

/// A sandbox put to sleep to make room for another thread's wake is
/// checkpointed first, within the eviction's budget.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_put_to_sleep_to_make_room_is_checkpointed_first() {
    let mut s = setup("sandbox-evict-checkpoint").await;
    let (_asleep, mut conn_a, _) = ran_with_work(&mut s, "Asleep", "feat/asleep").await;
    let a_box = conn_a.sandbox.clone();
    let (_, slept) = sleep_served(&s, &mut conn_a, false).await;
    assert_eq!(slept, 1);
    let (evicted, mut conn_b, head) = ran_with_work(&mut s, "Evicted", "feat/evicted").await;
    let b_box = conn_b.sandbox.clone();
    s.clock.advance(10_000);
    std::fs::write(s.here.join("max-running"), "1").unwrap();
    let (links, provider) = (s.hub.sandbox_links.clone(), s.provider.clone());
    let began = std::time::Instant::now();
    let wake = tokio::spawn(async move { links.wake_sandbox(&provider, &a_box).await });
    assert_eq!(conn_b.serve_until_closed(&s.repo, &s.node_dir, false).await, 1, "checkpointed before it was put to sleep");
    assert_eq!(wake.await.unwrap(), Some(Ok("running".to_owned())));
    assert!(began.elapsed() < pill_hub::sandbox_links::CHECKPOINT_EVICT_BUDGET + Duration::from_secs(15));
    let _conn_a = s.sandboxd.next().await;
    assert_eq!(lines(&s.here.join("stops")).last(), Some(&b_box));
    let noted = s.hub.sandbox_links.checkpoints_of(&evicted);
    assert_eq!(noted.len(), 1);
    assert_eq!((noted[0].sandbox_id.as_str(), noted[0].commit.as_str()), (b_box.as_str(), head.as_str()));
}

/// The reaper never destroys a sandbox being torn down under its thread's
/// lock (its checkpoint under way): the teardown destroys it, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reaper_never_destroys_a_sandbox_whose_teardown_is_checkpointing_it() {
    let mut s = setup("sandbox-teardown-reaper").await;
    let (thread, mut conn, head) = ran_with_work(&mut s, "Torn down", "feat/torn").await;
    let torn_box = conn.sandbox.clone();
    let (links, torn) = (s.hub.sandbox_links.clone(), thread.clone());
    let teardown = tokio::spawn(async move { links.teardown(&torn, Some("the member stopped its sandbox for good")).await });
    let order = conn.until("the checkpoint's export", |f| if let HubFrame::GitBundleExport(o) = f { Some(o.clone()) } else { None }).await;
    assert_eq!(s.hub.sandbox_links.binding(&thread).unwrap().state, BindingState::Destroying);
    s.hub.sandbox_links.reap_now().await;
    let destroyed = s.here.join("destroyed");
    assert!(!lines(&destroyed).contains(&torn_box), "the reaper left it to its teardown");
    conn.send(&export_answer(&order, &s.repo, &s.node_dir.join("torn.bundle"), "gh-torn", &mut HashMap::new())).await;
    assert_eq!(conn.serve_until_closed(&s.repo, &s.node_dir, false).await, 0);
    assert!(teardown.await.unwrap());
    assert_eq!(lines(&destroyed).iter().filter(|b| **b == torn_box).count(), 1, "destroyed once");
    let noted = s.hub.sandbox_links.checkpoints_of(&thread);
    assert_eq!(noted.len(), 1);
    assert_eq!(noted[0].commit, head);
}

/// A thread whose role only reads is never told of a backup, even one kept
/// before it was made so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_only_reads_is_never_told_of_a_backup() {
    let mut s = setup("sandbox-reads-only-backup").await;
    let (thread, mut conn, _) = ran_with_work(&mut s, "Reads only", "feat/reader").await;
    let (_, slept) = sleep_served(&s, &mut conn, false).await;
    assert_eq!(slept, 1);
    assert_eq!(s.hub.sandbox_links.checkpoints_of(&thread).len(), 1);
    let role = s.member.thread(thread.as_str()).0["role"].as_str().expect("a project thread has a role").to_owned();
    s.member.done("role.update", json!({ "role": role, "reads_only": true }));
    std::fs::write(s.here.join("expire"), "").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Look again" }));
    let mut conn = s.sandboxd.next().await;
    let (turn, last) = conn.run_turn(&thread, "Looked.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(turn.fork.as_ref().is_some_and(|f| f.carryover), "a replacement's first turn");
    assert!(!context_of(&turn).contains(BACKUP), "never told: {}", context_of(&turn));
}

/// A thread archived after its sandbox was lost and none was made again
/// (no binding left) has its checkpoints told to no one, while the hub's
/// own backup of the item it worked on stays for whoever finishes it
/// (#40216: a stalled worker archived as another took over its item).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_archived_thread_with_no_sandbox_left_keeps_its_backups_for_whoever_finishes_its_item() {
    let mut s = setup("sandbox-archive-unbound").await;
    let (thread, mut conn, head) = ran_with_work(&mut s, "Lost", "feat/lost").await;
    let project = project_of(&s, &thread).await;
    let filed = s.member.done("item.file", json!({ "project": project, "title": "Ship the lost work", "claim": { "thread": thread, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("{filed}")).to_owned();
    sleep_served(&s, &mut conn, false).await;
    let noted = s.hub.sandbox_links.checkpoints_of(&thread);
    assert_eq!(noted.len(), 1);
    let handoffs = pill_hub::git_handoff::Store::of(&s.hub.config.data).unwrap();
    let bundle = handoffs.bundle_path(&noted[0].project, &noted[0].handoff_id);
    assert!(bundle.is_file());
    let gho = noted[0].handoff_id.clone();
    let kept = handoffs.get(project.as_str(), &gho, s.clock.now()).unwrap().unwrap();
    assert!(kept.auto);
    assert_eq!(kept.item.as_deref(), Some(item.as_str()), "the one item its thread holds");
    // Lost, and none can be made again.
    std::fs::write(s.here.join("expire"), "").unwrap();
    std::fs::write(s.here.join("refuse"), "invalid_input").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Wake up" }));
    let links = s.hub.sandbox_links.clone();
    wait_for("its binding to be let go", || links.binding(&thread).is_none()).await;
    assert_eq!(links.checkpoints_of(&thread).len(), 1, "kept while the thread lives");
    s.member.done("thread.archive", json!({ "thread": thread }));
    wait_for("its checkpoints to go", || links.checkpoints_of(&thread).is_empty()).await;
    assert!(bundle.is_file(), "its backup outlives the archive");
    kept_for_another(&mut s, &project, &thread, &gho, "feat/lost", &head, Some(&item)).await;
}

/// A thread removed after its sandbox was lost and none was made again
/// (no binding left) lets its unpushed backups go with it, bundle and all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_thread_with_no_sandbox_left_lets_its_unpushed_backups_go() {
    let mut s = setup("sandbox-remove-unbound").await;
    let (thread, mut conn, _) = ran_with_work(&mut s, "Lost then removed", "feat/lost-removed").await;
    sleep_served(&s, &mut conn, false).await;
    let noted = s.hub.sandbox_links.checkpoints_of(&thread);
    assert_eq!(noted.len(), 1);
    let handoffs = pill_hub::git_handoff::Store::of(&s.hub.config.data).unwrap();
    let (project, gho) = (noted[0].project.clone(), noted[0].handoff_id.clone());
    let bundle = handoffs.bundle_path(&project, &gho);
    assert!(bundle.is_file());
    // Lost, and none can be made again.
    std::fs::write(s.here.join("expire"), "").unwrap();
    std::fs::write(s.here.join("refuse"), "invalid_input").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Wake up" }));
    let links = s.hub.sandbox_links.clone();
    wait_for("its binding to be let go", || links.binding(&thread).is_none()).await;
    assert_eq!(links.checkpoints_of(&thread).len(), 1, "kept while the thread lives");
    s.member.done("thread.remove", json!({ "thread": thread }));
    wait_for("its checkpoints to go", || links.checkpoints_of(&thread).is_empty()).await;
    wait_for("its backup to be pruned", || !bundle.exists()).await;
    assert!(handoffs.get(&project, &gho, s.clock.now()).unwrap().is_none(), "its row with it");
}

/// A thread removed lets its sandboxes' unpushed backups go with it; a
/// backup ever pushed, and a handoff its thread published, stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_thread_lets_its_unpushed_backups_go_and_keeps_what_was_published_or_pushed() {
    let mut s = setup("sandbox-remove-checkpoint").await;
    let handoffs = pill_hub::git_handoff::Store::of(&s.hub.config.data).unwrap();
    let destroyed = s.here.join("destroyed");

    // Unpushed: let go, bundle and all; what it published stays.
    let (gone, mut conn, _) = ran_with_work(&mut s, "Removed", "feat/removed").await;
    let gone_box = conn.sandbox.clone();
    sleep_served(&s, &mut conn, false).await;
    let noted = s.hub.sandbox_links.checkpoints_of(&gone);
    assert_eq!(noted.len(), 1);
    let project = project_of(&s, &gone).await;
    let backup = handoffs.get(project.as_str(), &noted[0].handoff_id, s.clock.now()).unwrap().unwrap();
    let backup_bundle = handoffs.bundle_path(project.as_str(), &backup.id);
    let copy = s.node_dir.join("published.bundle");
    std::fs::copy(&backup_bundle, &copy).unwrap();
    let published = pill_hub::git_handoff::Handoff { id: "gho_01JD0000000000000000000P01".into(), auto: false, ..backup.clone() };
    handoffs.insert(&published, &copy).unwrap();
    s.member.done("thread.remove", json!({ "thread": gone }));
    wait_for("its sandbox to be destroyed", || lines(&destroyed).contains(&gone_box)).await;
    wait_for("its backup to go", || !backup_bundle.exists()).await;
    assert!(s.hub.sandbox_links.checkpoints_of(&gone).is_empty());
    assert!(handoffs.get(project.as_str(), &backup.id, s.clock.now()).unwrap().is_none(), "its row with it");
    assert!(handoffs.get(project.as_str(), &published.id, s.clock.now()).unwrap().is_some(), "what it published stays");
    assert!(handoffs.bundle_path(project.as_str(), &published.id).is_file());

    // Pushed once: kept.
    let (pushed, mut conn, _) = ran_with_work(&mut s, "Pushed", "feat/pushed").await;
    let pushed_box = conn.sandbox.clone();
    sleep_served(&s, &mut conn, false).await;
    let noted = s.hub.sandbox_links.checkpoints_of(&pushed);
    assert_eq!(noted.len(), 1);
    let project = project_of(&s, &pushed).await;
    let backup = handoffs.get(project.as_str(), &noted[0].handoff_id, s.clock.now()).unwrap().unwrap();
    handoffs
        .record_push(&pill_hub::git_handoff::PushRecord {
            id: "ghp_01JD0000000000000000000P02".into(),
            project: project.to_string(),
            thread: pushed.to_string(),
            parent: None,
            item: None,
            handoff: backup.id.clone(),
            repo: backup.repo.clone(),
            remote_ref: "refs/heads/wip/pushed".into(),
            old: None,
            new: backup.commit.clone(),
            at: s.clock.now(),
            any_branch: Some(false),
            pusher_seen: false,
            item_seen: false,
        })
        .unwrap();
    s.member.done("thread.remove", json!({ "thread": pushed }));
    wait_for("its sandbox to be destroyed", || lines(&destroyed).contains(&pushed_box)).await;
    wait_for("its checkpoints to go", || s.hub.sandbox_links.checkpoints_of(&pushed).is_empty()).await;
    assert!(handoffs.get(project.as_str(), &backup.id, s.clock.now()).unwrap().is_some(), "a backup ever pushed stays");
    assert!(handoffs.bundle_path(project.as_str(), &backup.id).is_file());
}

/// A sandbox server that lists its branches from its first dial, and the
/// thread's first turn waiting for it there.
async fn lists_branches(name: &str, title: &str) -> (Setup, ThreadId, Conn) {
    // Quick to take a turn up again once its sandbox is lost.
    let mut s = setup_with(name, |config| {
        config.node_away_ms = 400;
        config.no_node_ms = 400;
        config.crash_resume_ms = 400;
        config.retry_most_ms = 1_500;
    })
    .await;
    std::fs::write(s.here.join("git-branches"), "").unwrap();
    // A push is seen there: a `--depth=1` clone tracks `main` alone.
    sh(&s.repo, &["config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"]);
    let thread = project_thread(&mut s, title);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let conn = s.sandboxd.next().await;
    (s, thread, conn)
}

/// The branches noted for `thread`, in the order they are told, each with
/// its commit.
fn noted(s: &Setup, thread: &ThreadId) -> Vec<(String, String)> {
    s.hub.sandbox_links.checkpoints_of(thread).into_iter().map(|cp| (cp.branch, cp.commit)).collect()
}

/// [`sleep_served`], for a sandbox that lists its branches: what its sleep
/// asked. Its list is read before it: the many Git runs of one can outlast,
/// on a busy machine, what a sleep waits for it, which then rightly bundles
/// the branch checked out instead. With a slow folder it waits by a clock
/// held ([`HeldClock`]), until its link is closed.
async fn sleep_listed(s: &Setup, conn: &mut Conn, served: Served) -> Served {
    let mut served = Served { listed: Some(candidates(&s.repo)), began: Some(std::time::Instant::now()), ..served };
    s.clock.advance(120_000);
    let links = s.hub.sandbox_links.clone();
    let sweep = async move { links.reap_now().await };
    let reaped = if served.slow_folder.is_some() {
        let (clock, reaped) = HeldClock::over(sweep);
        served.clock = Some(clock);
        reaped
    } else {
        tokio::spawn(sweep)
    };
    let mut served = conn.serve_all(&s.repo, &s.node_dir, served).await;
    drop(served.clock.take());
    assert_eq!(reaped.await.unwrap(), 1, "it slept");
    served
}

/// A sandbox gone at its provider in the middle of a turn, never having
/// slept: every local branch, linked worktree and detached HEAD with
/// commits origin lacks was backed up as its turns ended and by the sweep
/// while a turn ran, and the sandbox made in its place is told of each.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_lost_with_no_sleep_loses_no_branch_or_worktree_backed_up_while_it_ran() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-lost", "Lost midway").await;
    let first_box = conn.sandbox.clone();
    let git_dir = s.repo.parent().unwrap().to_path_buf();
    // The main checkout clean on `main`; the work in linked worktrees and
    // on a branch checked out nowhere; one branch pushed.
    let (wt, loose_wt) = (git_dir.join("wt-feature"), git_dir.join("wt-loose"));
    sh(&s.repo, &["worktree", "add", "-q", "-b", "wip/feature", wt.to_str().unwrap()]);
    commit(&wt, "feature.txt", "one\n", "F1");
    let feature = commit(&wt, "feature.txt", "two\n", "F2");
    sh(&s.repo, &["worktree", "add", "-q", "--detach", loose_wt.to_str().unwrap()]);
    let loose = commit(&loose_wt, "loose.txt", "loose\n", "Loose");
    let loose_name = format!("detached-{}", &loose[..12]);
    sh(&s.repo, &["checkout", "-q", "-b", "aside"]);
    let aside = commit(&s.repo, "aside.txt", "aside\n", "Aside");
    sh(&s.repo, &["checkout", "-q", "-b", "pushed", "main"]);
    commit(&s.repo, "pushed.txt", "pushed\n", "Pushed");
    sh(&s.repo, &["push", "-q", "origin", "pushed"]);
    sh(&s.repo, &["checkout", "-q", "main"]);

    // 1. The turn's end alone backs them up, the sandbox running on.
    let (_, last) = conn.run_turn(&thread, "Committed.").await;
    let links = s.hub.sandbox_links.clone();
    let served = conn.serve_while_open("the turn's backup", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).len() == 3).await;
    assert_eq!((served.lists, served.exports), (1, 3));
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let mut told = noted(&s, &thread);
    assert_eq!(told.last().unwrap(), &("aside".to_owned(), aside.clone()), "what is checked out comes first: {told:?}");
    told.sort();
    let mut wanted = vec![("wip/feature".to_owned(), feature.clone()), (loose_name.clone(), loose.clone()), ("aside".to_owned(), aside.clone())];
    wanted.sort();
    assert_eq!(told, wanted, "neither `main` nor `pushed`");
    assert_eq!(links.binding(&thread).unwrap().state, BindingState::Running);
    assert!(lines(&s.here.join("stops")).is_empty());

    // 2. A turn that ends within the cooldown starts none; the sweep does
    //    once it is over, and only what is new is bundled.
    s.member.done("thread.send", json!({ "thread": thread, "text": "More" }));
    let feature = commit(&wt, "feature.txt", "three\n", "F3");
    let (_, last) = conn.run_turn(&thread, "More.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    links.reap_now().await;
    // Served meanwhile: a refresh begun all the same would have its list
    // asked here, not left waiting to pass for the sweep's below.
    let mut quiet = None;
    let served = conn
        .serve_while_open("no refresh within its cooldown", &s.repo, &s.node_dir, |_| quiet.get_or_insert_with(std::time::Instant::now).elapsed() > Duration::from_millis(300))
        .await;
    assert_eq!((served.lists, served.exports), (0, 0), "not within its cooldown");
    assert!(!noted(&s, &thread).iter().any(|(_, commit)| *commit == feature), "not within its cooldown");
    s.clock.advance(31_000);
    assert_eq!(links.reap_now().await, 0);
    let served = conn.serve_while_open("the remembered backup", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).iter().any(|cp| cp.commit == feature)).await;
    assert_eq!((served.lists, served.exports), (1, 1), "the two unchanged were not bundled again");
    assert_eq!(noted(&s, &thread).len(), 3);

    // 3. A long turn: the sweep backs up what it commits before it ends.
    s.member.done("thread.send", json!({ "thread": thread, "text": "A long one" }));
    let turn = conn.until("the long turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, last + 1, started()))).await;
    wait_for("the turn to be under way", || s.hub.transcripts.view(&thread).is_some_and(|view| view.turn_open)).await;
    let feature = commit(&wt, "feature.txt", "four\n", "F4");
    s.clock.advance(pill_hub::sandbox_links::CHECKPOINT_PERIODIC_INTERVAL.as_millis() as i64);
    assert_eq!(links.reap_now().await, 0, "a turn runs in it");
    let served = conn.serve_while_open("the sweep's backup", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).iter().any(|cp| cp.commit == feature)).await;
    assert_eq!((served.lists, served.exports), (1, 1));

    // 4. Gone at its provider, the turn still open: made again, and the
    //    turn taken up there by itself, nobody asking, is told.
    std::fs::remove_dir_all(s.here.join("boxes").join(&first_box)).unwrap();
    drop(conn);
    let mut conn = s.sandboxd.next().await;
    assert_ne!(conn.sandbox, first_box);
    let (turn, last) = conn.run_turn(&thread, "Went on.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let context = context_of(&turn);
    assert!(context.contains(BACKUP), "{context}");
    for (branch, commit) in [("wip/feature", &feature), (loose_name.as_str(), &loose), ("aside", &aside)] {
        assert!(context.contains(&format!("branch {branch} at {} ", &commit[..12])), "{branch}: {context}");
    }
    assert!(!context.contains("branch pushed at"), "{context}");
}

/// A pass over branches unchanged asks for no bundle; one pushed or
/// deleted since has its backup let go at the next pass that lists them,
/// and never at one that could not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn backups_unchanged_are_not_bundled_again_and_go_once_pushed_or_deleted() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-prune", "Pushed later").await;
    sh(&s.repo, &["checkout", "-q", "-b", "gone"]);
    let gone = commit(&s.repo, "gone.txt", "gone\n", "Gone");
    sh(&s.repo, &["checkout", "-q", "-b", "landed", "main"]);
    let landed = commit(&s.repo, "landed.txt", "landed\n", "Landed");
    let both = vec![("landed".to_owned(), landed.clone()), ("gone".to_owned(), gone.clone())];
    let (_, last) = conn.run_turn(&thread, "Two branches.").await;
    let links = s.hub.sandbox_links.clone();
    conn.serve_while_open("the first backup", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).len() == 2).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(noted(&s, &thread), both);
    let handoffs = pill_hub::git_handoff::Store::of(&s.hub.config.data).unwrap();
    let project = project_of(&s, &thread).await;
    let kept = |now: i64| handoffs.list(project.as_str(), &pill_hub::git_handoff::Filter { limit: 100, include_auto: true, ..Default::default() }, now).unwrap();
    let first: Vec<String> = kept(s.clock.now()).into_iter().map(|h| h.id).collect();

    // Asleep with nothing new, an edit begun: no bundle, the edit said.
    std::fs::write(s.repo.join("landed.txt"), "half-done\n").unwrap();
    let served = sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!((served.lists, served.exports), (1, 0));
    assert_eq!(noted(&s, &thread), both);
    assert_eq!(kept(s.clock.now()).into_iter().map(|h| h.id).collect::<Vec<_>>(), first, "the same two");
    assert!(links.checkpoints_of(&thread).iter().all(|cp| cp.dirty == (cp.branch == "landed")));
    sh(&s.repo, &["checkout", "-q", "--", "landed.txt"]);

    // Pushed and deleted, but the list fails: both backups stand.
    s.member.done("thread.send", json!({ "thread": thread, "text": "Push it" }));
    let mut conn = s.sandboxd.next().await;
    s.clock.advance(31_000);
    sh(&s.repo, &["push", "-q", "origin", "landed"]);
    std::fs::write(s.node_dir.join("list-fails"), "").unwrap();
    let (_, last) = conn.run_turn(&thread, "Pushed.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let mut quiet = None;
    let served = conn
        .serve_while_open("the refresh with no list", &s.repo, &s.node_dir, |served| served.exports == 1 && quiet.get_or_insert_with(std::time::Instant::now).elapsed() > Duration::from_secs(1))
        .await;
    assert_eq!((served.lists, served.exports), (1, 1), "the branch checked out alone, after its turn");
    let served = sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!((served.lists, served.exports), (1, 1), "and at its sleep");
    assert_eq!(noted(&s, &thread), both);

    // Listed again: the pushed one's goes, its bundle with it.
    std::fs::remove_file(s.node_dir.join("list-fails")).unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
    let mut conn = s.sandboxd.next().await;
    s.clock.advance(31_000);
    let (_, last) = conn.run_turn(&thread, "On.").await;
    let served = conn.serve_while_open("the pushed one to go", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).len() == 1).await;
    assert_eq!(served.exports, 0);
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(noted(&s, &thread), vec![("gone".to_owned(), gone)]);
    assert_eq!(kept(s.clock.now()).len(), 1);

    // Deleted: nothing left.
    sh(&s.repo, &["branch", "-q", "-D", "gone"]);
    let served = sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!((served.lists, served.exports), (1, 0));
    assert!(noted(&s, &thread).is_empty() && kept(s.clock.now()).is_empty());
}

/// One damaged branch hides none of the others: the branch checked out is
/// backed up as the sandbox sleeps, and the damaged one's earlier backup,
/// now all there is of it, stands. So with a list that fails whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_damaged_branch_or_a_list_that_fails_still_has_the_checked_out_branch_kept() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-damaged", "Damaged").await;
    sh(&s.repo, &["checkout", "-q", "-b", "hurt"]);
    let hurt = commit(&s.repo, "hurt.txt", "hurt\n", "Hurt");
    sh(&s.repo, &["checkout", "-q", "-b", "well", "main"]);
    let well = commit(&s.repo, "well.txt", "one\n", "Well");
    let (_, last) = conn.run_turn(&thread, "Two.").await;
    let links = s.hub.sandbox_links.clone();
    conn.serve_while_open("both backups", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).len() == 2).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert_eq!(noted(&s, &thread), vec![("well".to_owned(), well), ("hurt".to_owned(), hurt.clone())]);

    std::fs::write(s.repo.join(".git/refs/heads/hurt"), format!("{}\n", "1".repeat(40))).unwrap();
    let well = commit(&s.repo, "well.txt", "two\n", "Better");
    let served = sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!((served.lists, served.exports), (1, 1));
    assert_eq!(noted(&s, &thread), vec![("well".to_owned(), well), ("hurt".to_owned(), hurt.clone())]);

    std::fs::write(s.node_dir.join("list-fails"), "").unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "On.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let well = commit(&s.repo, "well.txt", "three\n", "Best");
    sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!(noted(&s, &thread), vec![("well".to_owned(), well), ("hurt".to_owned(), hurt)]);

    // Level with its base again, but not listed: nothing is let go for it.
    s.member.done("thread.send", json!({ "thread": thread, "text": "Reset it" }));
    let mut conn = s.sandboxd.next().await;
    let (_, last) = conn.run_turn(&thread, "Reset.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["reset", "-q", "--hard", "main"]);
    let before = noted(&s, &thread);
    sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!(noted(&s, &thread), before);
}

/// A sandbox that never lists its branches leaves its sleep time to keep
/// the one checked out, within the budget all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_that_never_comes_leaves_the_sleep_time_to_keep_the_checked_out_branch() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-unlisted", "Unlisted").await;
    let (_, last) = conn.run_turn(&thread, "Started.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["checkout", "-q", "-b", "feat/unlisted"]);
    let head = commit(&s.repo, "u.txt", "u\n", "U");
    let began = std::time::Instant::now();
    let served = sleep_listed(&s, &mut conn, Served { no_list: true, ..Served::default() }).await;
    let took = began.elapsed();
    assert!(took < pill_hub::sandbox_links::CHECKPOINT_TOTAL_BUDGET + Duration::from_secs(10), "{took:?}");
    assert_eq!(served.exports, 1);
    assert_eq!(noted(&s, &thread), vec![("feat/unlisted".to_owned(), head)]);
}

/// The backup of a branch no longer listed stands while the list says it
/// was cut short, or names that branch as left out; it goes only once
/// neither is so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backup_stands_while_the_list_is_cut_short_or_names_its_branch_left_out() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-guards", "Left out").await;
    sh(&s.repo, &["checkout", "-q", "-b", "gone"]);
    let gone = commit(&s.repo, "gone.txt", "gone\n", "Gone");
    let (_, last) = conn.run_turn(&thread, "One.").await;
    let links = s.hub.sandbox_links.clone();
    conn.serve_while_open("its backup", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).len() == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["checkout", "-q", "main"]);
    sh(&s.repo, &["branch", "-q", "-D", "gone"]);

    let kept = [("gone".to_owned(), gone)];
    for (said, holds, left) in [("list-partial", "", &kept[..]), ("list-omits", "gone\n", &kept[..]), ("list-omits", "another\n", &[])] {
        std::fs::write(s.node_dir.join(said), holds).unwrap();
        let served = sleep_listed(&s, &mut conn, Served::default()).await;
        assert_eq!((served.lists, served.exports), (1, 0), "{said} {holds:?}");
        assert_eq!(noted(&s, &thread), left, "{said} {holds:?}");
        std::fs::remove_file(s.node_dir.join(said)).unwrap();
        if !left.is_empty() {
            s.member.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
            conn = s.sandboxd.next().await;
            // Past the cooldown, so the turn's refresh is seen to list. One
            // held back by it shows nothing, and may not have looked at the
            // clock yet as the next sleep moves it on: it would list too.
            s.clock.advance(31_000);
            std::fs::write(s.node_dir.join("list-partial"), "").unwrap();
            let (_, last) = conn.run_turn(&thread, "On.").await;
            let served = conn.serve_while_open("the turn's refresh", &s.repo, &s.node_dir, |served| served.lists == 1).await;
            assert_eq!(served.exports, 0);
            std::fs::remove_file(s.node_dir.join("list-partial")).unwrap();
            s.member.at_rest(thread.as_str(), last - 1, WITHIN);
        }
    }
}

/// Commits a file of `bytes` that do not compress.
fn commit_noise(repo: &Path, name: &str, bytes: u64) -> String {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let noise: Vec<u8> = (0..bytes / 8)
        .flat_map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed.to_le_bytes()
        })
        .collect();
    std::fs::write(repo.join(name), noise).unwrap();
    sh(repo, &["add", "--", name]);
    sh(repo, &["commit", "-q", "-m", "Large"]);
    sh(repo, &["rev-parse", "HEAD"])
}

/// A turn of `thread`, its cooldown over, and what the refresh after it asks
/// until it has listed, bundled `exports` times and gone quiet.
async fn refreshed(s: &mut Setup, thread: &ThreadId, conn: &mut Conn, exports: usize, words: &str) {
    s.clock.advance(31_000);
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
    let (_, last) = conn.run_turn(thread, words).await;
    let mut quiet = None;
    let served = conn
        .serve_while_open("the refresh to end", &s.repo, &s.node_dir, |served| served.lists == 1 && served.exports >= exports && quiet.get_or_insert_with(std::time::Instant::now).elapsed() > Duration::from_secs(1))
        .await;
    assert_eq!((served.lists, served.exports), (1, exports), "{words}");
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
}

/// A repository that answers nothing as its sandbox sleeps takes its own
/// share of the time alone: the next is listed and kept all the same,
/// within the budget.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repository_that_hangs_leaves_the_next_its_share_of_the_sleep() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-sleep-two-repos", "Two repositories").await;
    let (_, last) = conn.run_turn(&thread, "Started.").await;
    conn.serve_while_open("the turn's own list", &s.repo, &s.node_dir, |served| served.lists == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let project = project_of(&s, &thread).await;
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:octo", "how": "token" } }));
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/slow", "git_account": account }, { "repo": "acme/well", "git_account": account }] }));
    sh(&s.repo, &["checkout", "-q", "-b", "feat/well"]);
    let head = commit(&s.repo, "well.txt", "well\n", "Well");
    let began = std::time::Instant::now();
    let served = sleep_listed(&s, &mut conn, Served { hang_folder: Some("slow".into()), ..Served::default() }).await;
    let took = began.elapsed();
    assert_eq!((served.lists, served.exports), (2, 2), "both listed; the first's branch checked out tried in vain");
    let kept: Vec<_> = s.hub.sandbox_links.checkpoints_of(&thread).into_iter().map(|cp| (cp.folder, cp.branch, cp.commit)).collect();
    assert_eq!(kept, vec![("well".to_owned(), "feat/well".to_owned(), head)]);
    let budget = pill_hub::sandbox_links::CHECKPOINT_TOTAL_BUDGET;
    assert!(served.asked_for() < budget * 4 / 5, "{:?}", served.asked_for());
    assert!(took < budget + Duration::from_secs(10), "the whole sleep: {took:?}");
}

/// A repository slow to list, but not past what the sleep has in all, is
/// looked at again with what the quick ones after it left: every branch of
/// each is kept, within the budget.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_repository_is_kept_with_the_time_the_quick_ones_leave() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-sleep-slow-first", "Slow first").await;
    let (_, last) = conn.run_turn(&thread, "Started.").await;
    conn.serve_while_open("the turn's own list", &s.repo, &s.node_dir, |served| served.lists == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let project = project_of(&s, &thread).await;
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:octo", "how": "token" } }));
    let repos: Vec<_> = ["acme/large", "acme/quick", "acme/quicker"].iter().map(|repo| json!({ "repo": repo, "git_account": account })).collect();
    s.member.done("project.set_repos", json!({ "project": project, "repos": repos }));
    sh(&s.repo, &["checkout", "-q", "-b", "feat/aside"]);
    let aside = commit(&s.repo, "aside.txt", "aside\n", "Aside");
    sh(&s.repo, &["checkout", "-q", "-b", "feat/out", "main"]);
    let out = commit(&s.repo, "out.txt", "out\n", "Out");
    // Its share is a third of the budget: half of that for its first list,
    // the rest for the branch checked out alone. Each is given up before its
    // answer: were either waited for any longer, nothing more would be asked
    // and the link never closed. Its second list is waited for past both,
    // with what the quick ones left: they take none of the clock's time.
    let takes = Duration::from_millis(3_200);
    let budget = pill_hub::sandbox_links::CHECKPOINT_TOTAL_BUDGET;
    let given_up = budget / 6 + Duration::from_millis(1);
    assert!(takes > given_up && takes < budget / 3);
    let slow = SlowFolder { folder: "large".into(), takes, waits: [given_up, given_up, takes].into() };
    let served = sleep_listed(&s, &mut conn, Served { slow_folder: Some(slow), ..Served::default() }).await;
    assert_eq!(served.lists, 4, "the slow one's twice");
    let mut kept: Vec<_> = s.hub.sandbox_links.checkpoints_of(&thread).into_iter().map(|cp| (cp.folder, cp.branch, cp.commit)).collect();
    kept.sort();
    let wanted: Vec<_> = ["large", "quick", "quicker"].iter().flat_map(|folder| [("feat/aside", &aside), ("feat/out", &out)].map(|(branch, commit)| ((*folder).to_owned(), branch.to_owned(), commit.clone()))).collect();
    assert_eq!(kept, wanted);
}

/// The one bundle a sleep has to wait for may take longer than a step does
/// when others wait after it: it is not cut while the budget lasts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sleeps_only_bundle_may_take_what_is_left_of_the_budget() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-sleep-slow-bundle", "Slow bundle").await;
    let (_, last) = conn.run_turn(&thread, "Started.").await;
    conn.serve_while_open("the turn's own list", &s.repo, &s.node_dir, |served| served.lists == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["checkout", "-q", "-b", "feat/slow"]);
    let head = commit(&s.repo, "slow.txt", "slow\n", "Slow");
    let export_takes = pill_hub::sandbox_links::CHECKPOINT_STEP_BUDGET + Duration::from_secs(1);
    let served = sleep_listed(&s, &mut conn, Served { export_takes, ..Served::default() }).await;
    assert_eq!((served.lists, served.exports), (1, 1));
    assert_eq!(noted(&s, &thread), vec![("feat/slow".to_owned(), head)]);
}

/// The sweep refreshes a sandbox in use before it destroys any left over,
/// so a provider slow to destroy one never holds up the others' backups.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_destroy_never_holds_up_the_sweeps_refreshes() {
    let (mut s, gone, mut conn) = lists_branches("sandbox-refresh-slow-destroy", "Let go").await;
    let gone_box = conn.sandbox.clone();
    let (_, last) = conn.run_turn(&gone, "Done.").await;
    s.member.at_rest(gone.as_str(), last - 1, WITHIN);
    std::fs::write(s.here.join("destroy-fails"), "").unwrap();
    let (links, torn) = (s.hub.sandbox_links.clone(), gone.clone());
    let teardown = tokio::spawn(async move { links.teardown(&torn, Some("the member destroyed the thread's sandbox")).await });
    conn.serve_until_closed(&s.repo, &s.node_dir, false).await;
    teardown.await.unwrap();
    assert_eq!(s.hub.sandbox_links.binding(&gone).unwrap().state, BindingState::Destroying, "its destroy failed");

    // Another in use, with work its turn could not have backed up yet.
    let thread = project_thread(&mut s, "In use");
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let mut conn = s.sandboxd.next().await;
    sh(&s.repo, &["checkout", "-q", "-b", "feat/used"]);
    commit(&s.repo, "used.txt", "one\n", "One");
    let (_, last) = conn.run_turn(&thread, "One.").await;
    let links = s.hub.sandbox_links.clone();
    conn.serve_while_open("the first backup", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).len() == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    s.member.done("thread.send", json!({ "thread": thread, "text": "More" }));
    let head = commit(&s.repo, "used.txt", "two\n", "Two");
    let (_, last) = conn.run_turn(&thread, "Two.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    tokio::time::sleep(Duration::from_millis(300)).await;

    std::fs::write(s.here.join("destroy-gate"), "").unwrap();
    std::fs::remove_file(s.here.join("destroy-fails")).unwrap();
    s.clock.advance(31_000);
    let reaper = links.clone();
    let reaped = tokio::spawn(async move { reaper.reap_now().await });
    conn.serve_while_open("its backup, the destroy still under way", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).iter().any(|cp| cp.commit == head)).await;
    let destroyed = s.here.join("destroyed");
    assert!(!reaped.is_finished() && !lines(&destroyed).contains(&gone_box), "the sweep still waits on the destroy");
    std::fs::remove_file(s.here.join("destroy-gate")).unwrap();
    assert_eq!(reaped.await.unwrap(), 0);
    assert!(lines(&destroyed).contains(&gone_box));
}

/// With no list, the branch checked out past the most a checkpoint keeps is
/// bundled once by the refreshes, and again by a sleep, or once a list came
/// in between.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_checked_out_branch_too_large_is_bundled_once_by_refreshes_with_no_list() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-large-unlisted", "Large, unlisted").await;
    let (_, last) = conn.run_turn(&thread, "Started.").await;
    conn.serve_while_open("the first list", &s.repo, &s.node_dir, |served| served.lists == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    sh(&s.repo, &["checkout", "-q", "-b", "large"]);
    commit_noise(&s.repo, "large.bin", pill_hub::git_handoff::CHECKPOINT_BUNDLE_MOST + (1 << 20));
    let fails = s.node_dir.join("list-fails");
    std::fs::write(&fails, "").unwrap();
    refreshed(&mut s, &thread, &mut conn, 1, "Large.").await;
    refreshed(&mut s, &thread, &mut conn, 0, "Not again.").await;
    // Listed once: too large as a listed branch, the other forgotten.
    std::fs::remove_file(&fails).unwrap();
    refreshed(&mut s, &thread, &mut conn, 1, "Listed.").await;
    std::fs::write(&fails, "").unwrap();
    refreshed(&mut s, &thread, &mut conn, 1, "Unlisted again.").await;
    refreshed(&mut s, &thread, &mut conn, 0, "Nor again.").await;
    let served = sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!((served.lists, served.exports), (1, 1), "tried again as it sleeps");
    assert!(noted(&s, &thread).is_empty());
}

/// With still no list, the branch checked out that a sleep found to fit
/// again, or to have nothing to keep, is bundled by the refreshes after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_checked_out_branch_that_fits_again_is_bundled_by_refreshes_with_no_list() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-fits-again", "Fits again").await;
    let (_, last) = conn.run_turn(&thread, "Started.").await;
    conn.serve_while_open("the first list", &s.repo, &s.node_dir, |served| served.lists == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    std::fs::write(s.node_dir.join("list-fails"), "").unwrap();
    for shrunk in ["small", "nothing"] {
        sh(&s.repo, &["checkout", "-q", "-B", "work", "main"]);
        commit_noise(&s.repo, "large.bin", pill_hub::git_handoff::CHECKPOINT_BUNDLE_MOST + (1 << 20));
        refreshed(&mut s, &thread, &mut conn, 1, "Large.").await;
        refreshed(&mut s, &thread, &mut conn, 0, "Not again.").await;
        sh(&s.repo, &["reset", "-q", "--hard", "main"]);
        if shrunk == "small" {
            commit(&s.repo, "small.txt", "small\n", "Small");
        }
        let served = sleep_listed(&s, &mut conn, Served::default()).await;
        assert_eq!((served.lists, served.exports), (1, 1), "{shrunk}: tried as it sleeps");
        s.member.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
        conn = s.sandboxd.next().await;
        s.clock.advance(31_000);
        let head = commit(&s.repo, "after.txt", &format!("after {shrunk}\n"), "After");
        let (_, last) = conn.run_turn(&thread, "On.").await;
        let links = s.hub.sandbox_links.clone();
        conn.serve_while_open("the refresh after it", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).iter().any(|cp| cp.commit == head)).await;
        s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    }
}

/// A branch the thread has no room left for is not kept, and none it has is
/// let go for it; nor is it taken for one too large, so it is kept by the
/// first refresh there is room at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_branch_with_no_room_left_is_kept_once_there_is() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-room", "No room").await;
    let (_, last) = conn.run_turn(&thread, "Started.").await;
    conn.serve_while_open("the first list", &s.repo, &s.node_dir, |served| served.lists == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    // Other folders' backups, all but 64 KiB of what it may keep.
    let handoffs = pill_hub::git_handoff::Store::of(&s.hub.config.data).unwrap();
    let project = project_of(&s, &thread).await;
    let links = pill_hub::sandbox_links::Store::open(&s.hub.config.data.join("sandbox_threads.db")).unwrap();
    let now = s.clock.now();
    for (n, bytes) in [(0, pill_hub::sandbox_links::CHECKPOINT_THREAD_BYTES_MOST - (16 << 20)), (1, (16 << 20) - (64 << 10))] {
        let id = format!("gho_01JD000000000000000000000{n}");
        let bundle = s.node_dir.join(&id);
        std::fs::write(&bundle, b"abc").unwrap();
        let h = pill_hub::git_handoff::Handoff {
            id: id.clone(),
            project: project.to_string(),
            repo: "local".into(),
            branch: "feat/other".into(),
            commit: "a".repeat(40),
            base_commit: "b".repeat(40),
            base_ref: "origin/main".into(),
            origin_url: None,
            source_thread: thread.to_string(),
            item: None,
            note: None,
            commit_count: 1,
            subjects: Vec::new(),
            files: Vec::new(),
            dirty: false,
            bundle_bytes: bytes,
            bundle_sha256: "c".repeat(64),
            created_at: now,
            expires_at: now + pill_hub::git_handoff::TTL_MS,
            auto: true,
        };
        handoffs.insert(&h, &bundle).unwrap();
        links
            .put_checkpoint(&pill_hub::sandbox_links::SandboxCheckpoint { thread: thread.clone(), project: h.project, sandbox_id: conn.sandbox.clone(), repo: h.repo, folder: format!("other-{n}"), handoff_id: id, branch: h.branch, commit: h.commit, commit_count: 1, dirty: false, saved_at: now })
            .unwrap();
    }
    sh(&s.repo, &["checkout", "-q", "-b", "wide"]);
    let wide = commit_noise(&s.repo, "wide.bin", 256 << 10);
    for words in ["No room.", "Nor now."] {
        refreshed(&mut s, &thread, &mut conn, 1, words).await;
        assert_eq!(s.hub.sandbox_links.checkpoints_of(&thread).iter().map(|cp| cp.folder.as_str()).collect::<HashSet<_>>(), HashSet::from(["other-0", "other-1"]), "{words}");
        assert_eq!(handoffs.list(project.as_str(), &pill_hub::git_handoff::Filter { limit: 10, include_auto: true, ..Default::default() }, now).unwrap().len(), 2, "{words}");
    }
    links.delete_checkpoint(&thread, &conn.sandbox, "other-1", None);
    refreshed(&mut s, &thread, &mut conn, 1, "Room.").await;
    assert_eq!(s.hub.sandbox_links.checkpoints_of(&thread).into_iter().filter(|cp| cp.folder.is_empty()).map(|cp| cp.commit).collect::<Vec<_>>(), vec![wide]);
}

/// A branch past the most a checkpoint keeps is bundled once by the
/// refreshes, and again only by a sleep; until it is kept, no earlier
/// backup is let go, for it may be all there is of its commits (here the
/// same branch, renamed since).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_branch_too_large_is_bundled_once_by_refreshes_and_lets_no_earlier_backup_go() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-large", "Grows large").await;
    sh(&s.repo, &["checkout", "-q", "-b", "small"]);
    let small = commit(&s.repo, "small.txt", "small\n", "Small");
    let (_, last) = conn.run_turn(&thread, "Small.").await;
    let links = s.hub.sandbox_links.clone();
    conn.serve_while_open("the small one", &s.repo, &s.node_dir, |_| links.checkpoints_of(&thread).len() == 1).await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    let kept = vec![("small".to_owned(), small)];

    sh(&s.repo, &["branch", "-q", "-m", "small", "large"]);
    commit_noise(&s.repo, "large.bin", pill_hub::git_handoff::CHECKPOINT_BUNDLE_MOST + (1 << 20));
    for (exports, words) in [(1, "Large."), (0, "Again.")] {
        s.clock.advance(31_000);
        s.member.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
        let (_, last) = conn.run_turn(&thread, words).await;
        let mut quiet = None;
        let served = conn
            .serve_while_open("the refresh to end", &s.repo, &s.node_dir, |served| {
                served.lists == 1 && served.exports >= exports && quiet.get_or_insert_with(std::time::Instant::now).elapsed() > Duration::from_secs(1)
            })
            .await;
        assert_eq!((served.lists, served.exports), (1, exports), "{words}");
        s.member.at_rest(thread.as_str(), last - 1, WITHIN);
        assert_eq!(noted(&s, &thread), kept, "{words}");
    }
    let served = sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!((served.lists, served.exports), (1, 1), "tried again as it sleeps");
    assert_eq!(noted(&s, &thread), kept);
}

/// A refresh its sandbox never answers holds up neither the next turn nor
/// the sleep past its budget: the sleep cuts it short and keeps the work
/// itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sleep_cuts_short_a_refresh_that_hangs_and_keeps_the_work_itself() {
    let (mut s, thread, mut conn) = lists_branches("sandbox-refresh-hang", "Hangs once").await;
    sh(&s.repo, &["checkout", "-q", "-b", "feat/kept"]);
    let head = commit(&s.repo, "kept.txt", "kept\n", "Kept");
    let (_, last) = conn.run_turn(&thread, "Done.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    // Its list is asked and left unanswered; the next turn runs all the same.
    s.member.done("thread.send", json!({ "thread": thread, "text": "And again" }));
    let (_, last) = conn.run_turn(&thread, "Again.").await;
    s.member.at_rest(thread.as_str(), last - 1, WITHIN);
    assert!(noted(&s, &thread).is_empty());
    let served = sleep_listed(&s, &mut conn, Served::default()).await;
    let waited = served.asked_after();
    assert!(waited < pill_hub::sandbox_links::CHECKPOINT_TOTAL_BUDGET / 3, "cut short at once, none of the sleep's budget spent waiting: {waited:?}");
    assert_eq!((served.lists, served.exports), (1, 1), "the sleep's own");
    assert_eq!(noted(&s, &thread), vec![("feat/kept".to_owned(), head)]);
}

/// A sandbox server from before branches were listed is asked for nothing
/// as a turn ends or by the sweep, and has its checked-out branch kept as
/// it sleeps, as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_sandbox_server_has_its_checked_out_branch_kept_at_its_sleep_alone() {
    let mut s = setup("sandbox-refresh-older").await;
    let (thread, mut conn, head) = ran_with_work(&mut s, "Older", "feat/older").await;
    sh(&s.repo, &["checkout", "-q", "-b", "feat/other"]);
    commit(&s.repo, "other.txt", "other\n", "Other");
    sh(&s.repo, &["checkout", "-q", "feat/older"]);
    s.clock.advance(40_000);
    s.hub.sandbox_links.reap_now().await;
    let served = sleep_listed(&s, &mut conn, Served::default()).await;
    assert_eq!((served.lists, served.exports), (0, 1));
    assert_eq!(noted(&s, &thread), vec![("feat/older".to_owned(), head)]);
}

async fn wait_for(what: &str, mut look: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + WITHIN;
    while !look() {
        assert!(tokio::time::Instant::now() < until, "waited for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
