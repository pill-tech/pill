//! Wave S3: threads' sandboxes boot from a warm base the hub saves, a
//! project's fresh sandbox is seeded with its repositories with no key ever
//! leaving the hub, and a thread in a sandbox gives the member a private
//! link to a port it serves.
//!
//! The provider is a stand-in plugin (a shell script on the Pill Sandbox
//! Plugin API v1.1) that keeps each sandbox as a folder with its own home,
//! work and temporary folders, runs `exec`'s command for real in it, and
//! notes every `exec`'s arguments and stdin. The hub clones with a stand-in
//! `git` that notes how it was asked and what its askpass answered, and
//! makes a bare repository holding only its address; the sandbox's own
//! stand-in `git` makes the checkout from what it was sent. Its `endpoint`
//! points at a stand-in sandbox server in this process.
//!
//! Run with `cargo test -p pill-hub --test sandbox_links sandbox_s3::`.
//!
//! Unix only: its stand-in programs are `/bin/sh` scripts.
#![cfg(unix)]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::sandbox_links::EnsureOpts;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{Carries, Hello, HubFrame, NodeFrame, ToolCallFrame, TurnOutcome, WIRE_VERSION};
use pill_proto::{IdGen, SandboxProvider, ThreadId, Workspace, WORKSPACE_KEY};
use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const WITHIN: Duration = Duration::from_secs(30);

/// The stand-in provider. Each sandbox is a folder under `boxes/` with
/// `home`, `work` and `tmp`; `exec` runs its command there, with this
/// folder's `bin` first on its path, except the sandbox server's bootstrap
/// (the script that writes `sandbox-secret`), whose secret is kept in
/// `secret`. Every `exec`'s arguments and stdin go
/// into `exec-log`. Warm bases are folders under `bases/` holding a saved
/// sandbox's home, which a sandbox made `--from` one starts with. Calls are
/// noted beside it (`created-args`, `destroyed`, `endpoints`, `revokes`,
/// `saves`).
/// Beside it, `from-fails`: `create --from` fails with `not_found`;
/// `from-conflicts`: with `conflict`, from a base whose name begins as a line
/// of it does, though it is listed as ready;
/// `from-capacity`: with `capacity_exhausted`; `from-breaks`: a sandbox
/// made `--from` never runs; `destroy-fails`: `destroy` fails;
/// `destroy-slow`: `destroy` sleeps the seconds it holds first;
/// `warm-list-fails-at`: the `warm list` of that number (counted in
/// `warm-lists`) fails with `unavailable`;
/// `warm-delete-fails`: `warm delete` fails with `unavailable`;
/// `warm-delete-hangs`: it answers nothing until that is gone;
/// `create-awaits`: a thread's sandbox is made only once the file it names is
/// there, for 20 s at most (`create-gave-up`);
/// `create-as`: a sandbox made with `--ttl 7201` is given the id it holds,
/// another's though it be;
/// `prepare-hangs`: the workspace of the sandbox of the thread it names is
/// never made ready, nor its skills gone through: that `exec` runs nothing and
/// does not answer, once, until `prepare-held`, which takes that file's place,
/// is gone (for 60 s at most), then fails;
/// `tools-only`: `exec`'s `PATH` is this folder's `bin` and `tools` alone
/// ([`tools_only`]). Each sandbox made is noted with what it was made for
/// in `created-ids`.
const PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root" "$here/bases"
unset PILL_NODE_DATA
c="$1"; shift
gone() { echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; }
case "$c" in
describe)
  echo '{"api":1,"name":"Mock","create":["project","ttl","from","inbound","isolated"],"fields":{"live_sandboxes":true,"stop_action":true,"warm_bases":true},"capabilities":{"endpoint":true,"resume":true,"endpoint_revoke":true}}' ;;
create)
  echo "$*" >> "$here/created-args"
  from=""; prev=""; for a in "$@"; do [ "$prev" = "--from" ] && from="$a"; prev="$a"; done
  if [ -n "$from" ]; then
    if [ -f "$here/from-conflicts" ]; then while read -r p; do case "$from" in "$p"*) echo '{"error":{"code":"conflict","message":"its image was replaced"}}'; exit 1 ;; esac; done < "$here/from-conflicts"; fi
    [ -f "$here/from-capacity" ] && { echo '{"error":{"code":"capacity_exhausted","message":"no room"}}'; exit 1; }
    if [ -f "$here/from-fails" ] || [ ! -d "$here/bases/$from" ]; then echo '{"error":{"code":"not_found","message":"no such base"}}'; exit 1; fi
  fi
  n="sb-$$-$(od -An -N4 -tu4 /dev/urandom | tr -d ' ')"
  case "$*" in *"--ttl 7201"*) [ -f "$here/create-as" ] && n="$(cat "$here/create-as")" ;; esac
  if [ -f "$here/create-awaits" ]; then case "$*" in *pill-sandbox-repo-*) ;; *)
    i=0; until [ -f "$here/$(cat "$here/create-awaits")" ]; do i=$((i + 1)); [ "$i" -gt 400 ] && { : > "$here/create-gave-up"; break; }; sleep 0.05; done ;; esac; fi
  echo "$n $*" >> "$here/created-ids"
  mkdir -p "$root/$n/work" "$root/$n/home" "$root/$n/tmp"; echo running > "$root/$n/state"
  if [ -n "$from" ]; then
    cp -R "$here/bases/$from/." "$root/$n/home/"
    [ -f "$here/from-breaks" ] && echo starting > "$root/$n/state"
  fi
  echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; [ -d "$root/$1" ] || gone; echo "{\"id\":\"$1\",\"state\":\"$(cat "$root/$1/state")\"}" ;;
endpoint) shift; id="$1"; shift; [ -d "$root/$id" ] || gone
  port=""; pub=false; prev=""; for a in "$@"; do [ "$prev" = "--port" ] && port="$a"; [ "$a" = "--public" ] && pub=true; prev="$a"; done
  echo "$id $port $pub" >> "$here/endpoints"
  mkdir -p "$here/links"; : > "$here/links/$id-$port"
  echo "{\"url\":\"http://127.0.0.1:$(cat "$here/port")/?_token=tok-$id\",\"port\":$port,\"public\":$pub,\"expires_at\":4102444800000,\"lifetime\":\"until_stopped\"}" ;;
endpoint-revoke) shift; id="$1"; shift; echo "$id $*" >> "$here/revokes"
  open=false; [ -f "$here/links/$id-$2" ] && open=true; rm -f "$here/links/$id-$2"
  echo "{\"port\":$2,\"public\":false,\"revoked\":true,\"was_open\":$open}" ;;
exec) shift; id="$1"; shift; [ -d "$root/$id" ] || exit 1
  input="$(mktemp)"; cat > "$input"
  { echo "ARGS $*"; cat "$input"; echo; } >> "$here/exec-log"
  case "$*" in *pill-pruned*) if [ -f "$here/prepare-hangs" ] && grep "^$id " "$here/created-ids" | grep -qF -- "$(cat "$here/prepare-hangs")"; then
    mv "$here/prepare-hangs" "$here/prepare-held"
    i=0; while [ -f "$here/prepare-held" ] && [ "$i" -lt 1200 ]; do i=$((i + 1)); sleep 0.05; done; rm -f "$input"; exit 1; fi ;; esac
  case "$*" in *'cat > "$d/sandbox-secret"'*) cp "$input" "$root/$id/secret"; rm -f "$input"; exit 0 ;; esac
  if [ -f "$here/tools-only" ]; then p="$here/bin:$here/tools"; else p="$here/bin:$PATH"; fi
  cd "$root/$id/work" && HOME="$root/$id/home" TMPDIR="$root/$id/tmp" PILL_SANDBOX_NO_LINK=1 PATH="$p" "$@" < "$input"
  rc=$?; rm -f "$input"; exit $rc ;;
stop) shift; id="$1"; [ -d "$root/$id" ] || gone; echo stopped > "$root/$id/state"; echo "{\"id\":\"$id\",\"state\":\"stopped\"}" ;;
resume) shift; id="$1"; [ -d "$root/$id" ] || gone; echo running > "$root/$id/state"; echo "{\"id\":\"$id\",\"state\":\"running\"}" ;;
destroy) shift
  [ -f "$here/destroy-slow" ] && sleep "$(cat "$here/destroy-slow")"
  [ -f "$here/destroy-fails" ] && { echo '{"error":{"code":"unavailable","message":"down"}}'; exit 1; }
  rm -rf "$root/$1"; echo "$1" >> "$here/destroyed"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
warm)
  sub="$1"; shift
  case "$sub" in
  list)
    echo x >> "$here/warm-lists"
    if [ -f "$here/warm-list-fails-at" ] && [ "$(wc -l < "$here/warm-lists" | tr -d ' ')" = "$(cat "$here/warm-list-fails-at")" ]; then echo '{"error":{"code":"unavailable","message":"down for a moment"}}'; exit 1; fi
    items=""; for b in "$here"/bases/*/; do [ -d "$b" ] || continue; n=$(basename "$b"); items="$items${items:+,}{\"name\":\"$n\",\"state\":\"ready\"}"; done
    echo "{\"bases\":[$items],\"next\":null}" ;;
  save)
    name=""; id=""; prev=""; for a in "$@"; do [ "$prev" = "--name" ] && name="$a"; [ "$prev" = "--" ] && id="$a"; prev="$a"; done
    [ -d "$root/$id" ] || gone
    sleep 0.3; echo "$name $id" >> "$here/saves"
    rm -rf "$here/bases/$name"; mkdir -p "$here/bases/$name"; cp -R "$root/$id/home/." "$here/bases/$name/"
    echo "{\"name\":\"$name\",\"id\":\"base-$name\",\"state\":\"ready\"}" ;;
  delete) name=""; prev=""; for a in "$@"; do [ "$prev" = "--name" ] && name="$a"; prev="$a"; done
    while [ -f "$here/warm-delete-hangs" ]; do sleep 0.05; done
    [ -f "$here/warm-delete-fails" ] && { echo '{"error":{"code":"unavailable","message":"not now"}}'; exit 1; }
    rm -rf "$here/bases/$name"; echo "{\"name\":\"$name\",\"deleted\":true}" ;;
  esac ;;
list) echo '{"sandboxes":[],"next":null}' ;;
count) echo '{"active":0}' ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

/// The sandbox's stand-in `git`: what the checkout runs on what it was
/// sent. Its remote's address is kept in `.git/config`.
const SANDBOX_GIT: &str = r#"#!/bin/sh
here="$(cd "$(dirname "$0")/.." && pwd)"
echo "$*" >> "$here/sandbox-argv"
dir=""
while [ $# -gt 0 ]; do case "$1" in -c) shift 2 ;; -C) dir="$2"; shift 2 ;; *) break ;; esac; done
cmd="$1"; shift
case "$cmd" in
remote) shift; [ "$1" = "origin" ] && shift; printf '[core]\n\tbare = false\n[remote "origin"]\n\turl = %s\n' "$1" > "$dir/.git/config" ;;
config|reset) ;;
esac
"#;

/// The hub's stand-in `git`: notes its arguments (`hub-argv`) and, for a
/// clone, what its askpass answered (`hub-clones`), then makes a bare
/// repository holding its address and one file. Beside the plugin,
/// `redirect`: it asks its askpass as a redirect to another host would;
/// `hub-clone-fails`: the clone fails, saying what it was given.
const HUB_GIT: &str = r#"#!/bin/sh
here="$(cd "$(dirname "$0")/.." && pwd)"
echo "$*" >> "$here/hub-argv"
while [ $# -gt 0 ] && [ "$1" != "--" ]; do shift; done; shift
url="$1"; dest="$2"; user=""; pass=""
origin="${url#https://}"; origin="${origin%%/*}"
[ -f "$here/redirect" ] && origin="elsewhere.invalid"
if [ -n "${GIT_ASKPASS:-}" ]; then
  user=$("$GIT_ASKPASS" "Username for 'https://$origin': " || true)
  pass=$("$GIT_ASKPASS" "Password for 'https://$user@$origin': " || true)
fi
echo "$url|$user|$pass" >> "$here/hub-clones"
if [ -f "$here/hub-clone-fails" ]; then echo "fatal: could not read $url as $user:$pass" >&2; exit 128; fi
mkdir -p "$dest/objects"
echo "ref: refs/heads/main" > "$dest/HEAD"
printf '[core]\n\tbare = true\n[remote "origin"]\n\turl = %s\n' "$url" > "$dest/config"
echo "hello" > "$dest/objects/README"
"#;

fn write_program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn text(path: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned()
}

/// Every file under `dir`, read.
fn files_under(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else if let Ok(bytes) = std::fs::read(&path) {
            out.push((path, bytes));
        }
    }
    out
}

/// One connection the hub made to the stand-in sandbox server.
struct Conn {
    socket: WebSocketStream<TcpStream>,
}

impl Conn {
    async fn send(&mut self, frame: &NodeFrame) {
        self.socket.send(Message::Text(serde_json::to_string(frame).unwrap())).await.expect("sent");
    }

    /// Reads until `wanted` picks a frame, acknowledging what asks to be.
    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&HubFrame) -> Option<T>) -> T {
        loop {
            let frame = match tokio::time::timeout(WITHIN, self.socket.next()).await {
                Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<HubFrame>(&text).unwrap_or_else(|e| panic!("{what}: {e}")),
                Ok(Some(Ok(_))) => continue,
                other => panic!("waiting for {what}: {other:?}"),
            };
            if let Some(found) = wanted(&frame) {
                return found;
            }
            let id = match &frame {
                HubFrame::Settings(s) => Some(s.id.clone()),
                HubFrame::Tools(t) => Some(t.id.clone()),
                _ => None,
            };
            if let Some(id) = id {
                self.send(&NodeFrame::Applied(pill_proto::wire::Applied { id, ok: true, error: None, stopped: false, rotated: false })).await;
            }
        }
    }
}

impl Conn {
    /// Every install order the hub sends within `window`, acknowledging
    /// what asks to be.
    async fn install_orders_within(&mut self, window: Duration) -> Vec<pill_proto::wire::HarnessOrder> {
        let until = tokio::time::Instant::now() + window;
        let mut orders = Vec::new();
        loop {
            let frame = match tokio::time::timeout_at(until, self.socket.next()).await {
                Err(_) => return orders,
                Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<HubFrame>(&text).expect("a hub frame"),
                Ok(Some(Ok(_))) => continue,
                Ok(other) => panic!("the link ended: {other:?}"),
            };
            let id = match &frame {
                HubFrame::Harness(order) => {
                    orders.push(order.clone());
                    None
                }
                HubFrame::Settings(s) => Some(s.id.clone()),
                HubFrame::Tools(t) => Some(t.id.clone()),
                _ => None,
            };
            if let Some(id) = id {
                self.send(&NodeFrame::Applied(pill_proto::wire::Applied { id, ok: true, error: None, stopped: false, rotated: false })).await;
            }
        }
    }
}

/// The stand-in sandbox server: takes `/ws` only with the secret put in the
/// sandbox its key names, says hello, and hands each welcomed connection on.
/// Its hello says the version of the `pill-node` that sandbox would run, as
/// a real one does: the one put in its home (`.pill/bin`), else the image's
/// (this folder's `bin`), else the hub's own release.
async fn sandboxd(here: &Path) -> mpsc::UnboundedReceiver<Conn> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    std::fs::write(here.join("port"), listener.local_addr().unwrap().port().to_string()).unwrap();
    let (tx, conns) = mpsc::unbounded_channel();
    let here = here.to_path_buf();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let (here, tx) = (here.clone(), tx.clone());
            // What it says it carries: none, unless the test names some.
            let carries: Carries = std::fs::read_to_string(here.join("hello-carries.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
            let asked = Arc::new(std::sync::Mutex::new(String::new()));
            tokio::spawn(async move {
                let seen = asked.clone();
                let check_here = here.clone();
                // Its shape is tungstenite's: a refusal is an HTTP response.
                #[allow(clippy::result_large_err)]
                let check = move |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                    use tokio_tungstenite::tungstenite::http;
                    let sandbox = req.uri().query().and_then(|q| q.strip_prefix("_token=tok-")).unwrap_or_default().to_owned();
                    *seen.lock().unwrap() = sandbox.clone();
                    let kept = std::fs::read_to_string(here.join("boxes").join(&sandbox).join("secret")).unwrap_or_default();
                    let given = req.headers().get("x-pill-sandbox-secret").and_then(|v| v.to_str().ok()).unwrap_or_default();
                    if req.uri().path() == "/ws" && !kept.trim().is_empty() && given == kept.trim() {
                        Ok(resp)
                    } else {
                        Err(http::Response::builder().status(401).body(Some("refused".to_owned())).unwrap())
                    }
                };
                let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, check).await else { return };
                let sandbox = asked.lock().unwrap().clone();
                let version = node_version(&check_here, &sandbox);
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
                    features: vec!["gateway_tunnel".into()],
                    node: IdGen::new().id(1),
                    key: "a-sandbox-servers-own-key".into(),
                    engine: "stand-in".into(),
                    version,
                    carries,
                    live: None,
                    sends_bodies: true,
                    join: None,
                    machine: None,
                    os: None,
                });
                socket.send(Message::Text(serde_json::to_string(&hello).unwrap())).await.unwrap();
                while let Ok(Some(Ok(message))) = tokio::time::timeout(WITHIN, socket.next()).await {
                    if let Message::Text(text) = message {
                        if let Ok(HubFrame::Welcome(_)) = serde_json::from_str::<HubFrame>(&text) {
                            let _ = tx.send(Conn { socket });
                            return;
                        }
                    }
                }
            });
        }
    });
    conns
}

/// The version of the `pill-node` `sandbox` would run: the one put in its
/// home, else the image's, else (none) the hub's own release.
fn node_version(here: &Path, sandbox: &str) -> String {
    let put_in = here.join("boxes").join(sandbox).join("home/.pill/bin/pill-node");
    let image = here.join("bin").join("pill-node");
    let Some(node) = [put_in, image].into_iter().find(|p| p.exists()) else { return pill_hub::config::VERSION.to_owned() };
    let out = std::process::Command::new(&node).arg("--version").output().unwrap();
    String::from_utf8_lossy(&out.stdout).split_whitespace().nth(1).unwrap_or_default().to_owned()
}

struct S3 {
    _scratch: Scratch,
    config: Config,
    owner: String,
    here: PathBuf,
    hub: Hub,
    clock: Arc<ManualClock>,
    member: Client,
    conns: mpsc::UnboundedReceiver<Conn>,
    provider: SandboxProvider,
}

async fn setup(name: &str) -> S3 {
    setup_with(name, |_| {}).await
}

async fn setup_with(name: &str, tweak: impl FnOnce(&mut Config)) -> S3 {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let here = scratch.dir.join("plugin");
    std::fs::create_dir_all(here.join("bin")).unwrap();
    std::fs::create_dir_all(here.join("hub-bin")).unwrap();
    let program = here.join("pill-sandbox-mock");
    write_program(&program, PLUGIN);
    write_program(&here.join("bin").join("git"), SANDBOX_GIT);
    write_program(&here.join("hub-bin").join("git"), HUB_GIT);
    let conns = sandboxd(&here).await;
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.sandbox_loopback_endpoints = true;
    config.sandbox_idle_ms = 3_600_000;
    config.sandbox_check_ms = 3_600_000;
    // Where no one may make a folder: each sandbox works in its own home's.
    config.sandbox_workspace = "/proc/pill-no-workspace".into();
    config.sandbox_warm_staging = Some("echo staged > \"$HOME/staged\"".into());
    config.sandbox_seed.git = here.join("hub-bin").join("git").display().to_string();
    tweak(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Lab Sandbox" }));
    let provider = hub.record.read(|s| s.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == "Lab Sandbox").unwrap();
    S3 { _scratch: scratch, config, owner, here, hub, clock, member, conns, provider }
}

/// [`setup`] with no warm bases, for a test that counts what seeding its
/// threads' sandboxes asks and clones: the base of a project's repositories,
/// made off the threads' way once the release's is ready, asks for their
/// keys and clones them too.
async fn setup_seeding_alone(name: &str) -> S3 {
    setup_with(name, |config| config.sandbox_warm_bases = false).await
}

impl S3 {
    /// The hub stopped, and started again on what it kept.
    async fn restarted(self) -> S3 {
        let S3 { _scratch, config, owner, here, hub, clock, member, conns, provider } = self;
        drop(member);
        hub.stop().await;
        let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        S3 { _scratch, config, owner, here, hub, clock, member, conns, provider }
    }

    fn thread(&mut self, title: &str, project: Option<&str>) -> ThreadId {
        let mut made = json!({ "title": title, "harness": "a-harness" });
        if let Some(project) = project {
            made["project"] = json!(project);
        }
        let thread = self.member.created("thread.create", made);
        self.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", self.provider.id) }));
        ThreadId::parse(&thread).unwrap()
    }

    /// Makes `thread`'s sandbox and takes the hub's connection to it.
    async fn made(&mut self, thread: &ThreadId, opts: EnsureOpts) -> Conn {
        let (links, t, p) = (self.hub.sandbox_links.clone(), thread.clone(), self.provider.clone());
        let made = tokio::spawn(async move { links.ensure_ready(&t, std::slice::from_ref(&p), opts).await });
        let conn = tokio::time::timeout(WITHIN, self.conns.recv()).await.expect("dialled").expect("served");
        made.await.unwrap().unwrap();
        conn
    }

    /// Asks for `thread`'s sandbox where it cannot be made ready: why, and
    /// how many of the sandboxes made for it were destroyed (each one made
    /// for it, by its id).
    async fn unmade(&mut self, thread: &ThreadId, opts: EnsureOpts) -> (String, usize) {
        let why = self.hub.sandbox_links.ensure_ready(thread, std::slice::from_ref(&self.provider), opts).await.expect_err("never made ready");
        let made: Vec<String> = lines(&self.here.join("created-ids")).into_iter().filter(|line| line.contains(thread.as_str())).filter_map(|line| line.split_whitespace().next().map(str::to_owned)).collect();
        let destroyed = lines(&self.here.join("destroyed"));
        assert!(!made.is_empty(), "a sandbox was made for {thread}");
        (why, made.iter().filter(|id| destroyed.contains(id)).count())
    }

    fn box_of(&self, thread: &ThreadId) -> PathBuf {
        self.here.join("boxes").join(self.hub.sandbox_links.binding(thread).unwrap().sandbox_id)
    }

    /// Asks for the warm base until it is ready.
    async fn base_ready(&self) -> Option<String> {
        let (warm, places, provider) = (self.hub.sandbox_links.warm().clone(), self.hub.places.clone(), self.provider.clone());
        for _ in 0..100 {
            if let Some(base) = warm.ready_base(&places, &provider).await {
                return Some(base);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        None
    }
}

async fn wait_for(what: &str, mut look: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + WITHIN;
    while !look() {
        assert!(tokio::time::Instant::now() < until, "waited for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A warm base is made once per provider, however many threads ask at
/// once, in an isolated staging sandbox noted until it is destroyed (and
/// made to expire by itself); then every thread's sandbox boots from it,
/// and one whose base is gone is made cold instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_base_is_made_once_and_threads_boot_from_it_or_cold() {
    let mut s = setup("s3-warm").await;
    let warm = s.hub.sandbox_links.warm().clone();
    let base = warm.base().to_owned();
    assert!(base.starts_with("pill-sandbox-base-v") && base.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{base}");
    let mut asks = Vec::new();
    for _ in 0..10 {
        let (warm, places, provider) = (warm.clone(), s.hub.places.clone(), s.provider.clone());
        asks.push(tokio::spawn(async move { warm.ready_base(&places, &provider).await }));
    }
    for ask in asks {
        assert_eq!(ask.await.unwrap(), None, "no thread waits for the base: it boots cold meanwhile");
    }
    wait_for("the base to be saved", || lines(&s.here.join("saves")).len() == 1).await;
    wait_for("its staging sandbox to be destroyed", || lines(&s.here.join("destroyed")).len() == 1).await;
    let made = lines(&s.here.join("created-args"));
    assert_eq!(made.len(), 1, "one staging sandbox, never ten: {made:?}");
    assert!(made[0].contains("--isolated") && made[0].contains("--ttl 1800") && !made[0].contains("--from") && !made[0].contains("--project"), "{}", made[0]);
    let saved = lines(&s.here.join("saves"));
    assert!(saved[0].starts_with(&format!("{base} ")), "{saved:?}");
    assert!(s.here.join("bases").join(&base).join("staged").exists(), "readied by the staging command before it was saved");
    assert!(std::fs::read_dir(s.here.join("boxes")).unwrap().next().is_none(), "no staging sandbox left behind");
    wait_for("its note to go", || warm.staging_noted().is_empty()).await;
    assert_eq!(s.base_ready().await.as_deref(), Some(base.as_str()));

    // A thread's sandbox boots from it.
    let thread = s.thread("Warm start", None);
    let _conn = s.made(&thread, EnsureOpts::default()).await;
    let made = lines(&s.here.join("created-args"));
    assert!(made[1].contains(&format!("--from {base}")) && !made[1].contains("--ttl"), "{}", made[1]);
    assert!(s.box_of(&thread).join("home").join("staged").exists(), "it has what the base has");

    // One whose base is gone: made cold, at once.
    std::fs::write(s.here.join("from-fails"), "").unwrap();
    let cold = s.thread("Cold start", None);
    let _conn = s.made(&cold, EnsureOpts::default()).await;
    let made = lines(&s.here.join("created-args"));
    assert!(made[2].contains("--from") && !made[3].contains("--from"), "{made:?}");
    assert!(!s.box_of(&cold).join("home").join("staged").exists());
    assert_eq!(lines(&s.here.join("saves")).len(), 1, "never made again meanwhile");
}

/// A base that cannot be made waits before it is made again (each failure
/// said), its staging sandbox always destroyed; one whose destroy fails is
/// noted, and destroyed later; one a stopped hub left is destroyed at the
/// first sweep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_base_waits_and_no_staging_sandbox_is_left() {
    let s = setup_with("s3-warm-backoff", |config| {
        config.sandbox_warm_staging = Some("echo nope >&2; exit 1".into());
        config.sandbox_warm_backoff_ms = 1_500;
    })
    .await;
    let warm = s.hub.sandbox_links.warm().clone();
    std::fs::write(s.here.join("destroy-fails"), "").unwrap();
    assert_eq!(s.base_ready_once().await, None);
    wait_for("the first try to fail", || lines(&s.here.join("created-args")).len() == 1 && warm.cooling(&s.provider.id)).await;
    // Its staging sandbox could not be destroyed: noted, doomed.
    wait_for("the staging sandbox noted", || warm.staging_noted().len() == 1).await;
    // Asked again at once: waits, made nowhere, listed nowhere.
    let lists = lines(&s.here.join("warm-lists")).len();
    for _ in 0..5 {
        assert_eq!(s.base_ready_once().await, None);
    }
    assert_eq!(lines(&s.here.join("created-args")).len(), 1, "never made again while it waits");
    assert_eq!(lines(&s.here.join("warm-lists")).len(), lists, "not even asked about");
    // The reaper destroys what was left, once it can.
    std::fs::remove_file(s.here.join("destroy-fails")).unwrap();
    s.hub.sandbox_links.reap_now().await;
    assert!(warm.staging_noted().is_empty());
    assert!(std::fs::read_dir(s.here.join("boxes")).unwrap().next().is_none());
    // Once it has waited, made again; failed again, it waits longer.
    tokio::time::sleep(Duration::from_millis(1_700)).await;
    assert_eq!(s.base_ready_once().await, None);
    wait_for("the second try to fail", || lines(&s.here.join("created-args")).len() == 2 && warm.cooling(&s.provider.id)).await;
    wait_for("its staging sandbox destroyed", || lines(&s.here.join("destroyed")).len() == 2).await;
    tokio::time::sleep(Duration::from_millis(1_700)).await;
    assert!(warm.cooling(&s.provider.id), "the second wait is longer");

    // A staging sandbox noted and not destroyed yet: destroyed by the
    // reaper (as every one noted is at the hub's start).
    let mut fresh = setup_with("s3-warm-leftover", |_| {}).await;
    let left = fresh.thread("Left behind", None);
    let _conn = fresh.made(&left, EnsureOpts::default()).await;
    let sandbox = fresh.hub.sandbox_links.binding(&left).unwrap().sandbox_id;
    wait_for("its own base to be made", || lines(&fresh.here.join("saves")).len() == 1 && fresh.hub.sandbox_links.warm().staging_noted().is_empty()).await;
    let noted = json!([{ "provider": fresh.provider.id, "sandbox": sandbox, "job": "warm-base:x", "doomed": true }]);
    std::fs::write(fresh.hub.config.data.join("sandbox-warm-staging.json"), noted.to_string()).unwrap();
    fresh.hub.sandbox_links.reap_now().await;
    assert!(lines(&fresh.here.join("destroyed")).contains(&sandbox));
    assert!(fresh.hub.sandbox_links.warm().staging_noted().is_empty());
}

impl S3 {
    async fn base_ready_once(&self) -> Option<String> {
        self.hub.sandbox_links.warm().ready_base(&self.hub.places, &self.provider).await
    }
}

/// TEAR-W12-FU2 #2: the reaper's first sweep after the hub starts
/// destroys every staging sandbox a stopped hub left, yet never the one a
/// base is being made in now (a make may start before that first sweep),
/// at the same provider too; let go, that base is saved and its staging
/// sandbox destroyed, nothing left noted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_sweep_spares_a_staging_sandbox_in_use_and_destroys_one_left() {
    let s = setup_with("s3-warm-first-sweep", |config| {
        let gate = config.data.join("staging-gate");
        config.sandbox_warm_staging = Some(format!("while [ -e '{}' ]; do sleep 0.05; done; echo staged > \"$HOME/staged\"", gate.display()));
    })
    .await;
    let gate = s.hub.config.data.join("staging-gate");
    std::fs::write(&gate, "").unwrap();
    let links = s.hub.sandbox_links.clone();
    let warm = links.warm().clone();
    // The hub's own sweep at its start done, and owed again: the next
    // sweeps as a hub's first does.
    wait_for("the sweep at the hub's start", || links.rearm_warm_sweep_for_tests()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    // One a stopped hub left at this provider, noted and not doomed.
    let left = "sb-left-behind".to_owned();
    let boxed = |id: &str| s.here.join("boxes").join(id);
    std::fs::create_dir_all(boxed(&left).join("home")).unwrap();
    std::fs::write(boxed(&left).join("state"), "running").unwrap();
    let noted = json!([{ "provider": s.provider.id, "sandbox": left, "job": "warm-base:old" }]);
    std::fs::write(s.hub.config.data.join("sandbox-warm-staging.json"), noted.to_string()).unwrap();
    // A base being made at the same provider, its staging held.
    assert_eq!(s.base_ready_once().await, None);
    wait_for("its staging sandbox noted", || warm.staging_noted().iter().any(|n| *n != left)).await;
    let staging = warm.staging_noted().into_iter().find(|n| *n != left).unwrap();
    wait_for("its staging to run", || text(&s.here.join("exec-log")).contains("staging-gate")).await;
    assert!(warm.making_now(&s.provider.id));
    // The first sweep.
    links.reap_now().await;
    assert!(lines(&s.here.join("destroyed")).contains(&left), "the one left is destroyed");
    assert!(!boxed(&left).exists());
    assert!(!lines(&s.here.join("destroyed")).contains(&staging), "the one in use is never destroyed");
    assert!(boxed(&staging).is_dir());
    assert_eq!(warm.staging_noted(), std::slice::from_ref(&staging), "the one in use is still noted, the one left is not");
    assert!(warm.making_now(&s.provider.id));
    // Let go: saved, and its staging sandbox destroyed.
    std::fs::remove_file(&gate).unwrap();
    let base = s.base_ready().await.expect("the base is made");
    assert!(s.here.join("bases").join(&base).join("staged").exists(), "readied by its staging command");
    wait_for("its staging sandbox destroyed", || lines(&s.here.join("destroyed")).contains(&staging) && warm.staging_noted().is_empty()).await;
    assert!(!boxed(&staging).exists());
    assert_eq!(lines(&s.here.join("saves")).len(), 1);
}

/// A sandbox made from the base that never runs is let go and made cold at
/// once; the base is kept the first time, and put aside for a while at the
/// second in a row. A provider out of room is never asked again cold, and
/// keeps its base.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_base_whose_sandbox_does_not_run_is_put_aside_and_one_out_of_room_is_not() {
    let mut s = setup_with("s3-warm-broken", |config| config.sandbox_wake_ms = 1_500).await;
    let base = s.base_ready().await.expect("the base is made");
    std::fs::write(s.here.join("from-breaks"), "").unwrap();
    for n in 1..=2 {
        let thread = s.thread("Broken base", None);
        let _conn = s.made(&thread, EnsureOpts::default()).await;
        let made = lines(&s.here.join("created-args"));
        let (from, cold) = (&made[made.len() - 2], &made[made.len() - 1]);
        assert!(from.contains(&format!("--from {base}")) && !cold.contains("--from"), "{made:?}");
        assert_eq!(lines(&s.here.join("destroyed")).len(), 1 + n, "the staging sandbox, then each that never ran");
        assert_eq!(s.hub.sandbox_links.warm().cooling(&s.provider.id), n == 2);
        assert_eq!(s.base_ready_once().await, (n == 1).then(|| base.clone()), "kept once, then put aside");
    }

    let mut room = setup("s3-warm-room").await;
    let base = room.base_ready().await.expect("the base is made");
    std::fs::write(room.here.join("from-capacity"), "").unwrap();
    let thread = room.thread("No room", None);
    let (links, t, p) = (room.hub.sandbox_links.clone(), thread.clone(), room.provider.clone());
    let why = links.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("no room"), "{why}");
    let made = lines(&room.here.join("created-args"));
    assert!(made.last().unwrap().contains("--from"), "never asked again cold: {made:?}");
    assert_eq!(room.base_ready_once().await.as_deref(), Some(base.as_str()), "its base kept");
}

/// The hub's `git` where real repositories are cloned: real Git, the
/// repository `https://github.com/acme/<name>.git` being `repos/<name>`
/// beside the plugin. Each call that asks a forge is noted in `hub-ops`; with
/// `forge-refuses` beside it, each is refused.
const REAL_HUB_GIT: &str = r#"#!/bin/sh
here="$(cd "$(dirname "$0")/.." && pwd)"
for a in "$@"; do case "$a" in clone|fetch|ls-remote) echo "$a" >> "$here/hub-ops"
  if [ -f "$here/forge-refuses" ]; then echo "fatal: unable to access: The requested URL returned error: 403" >&2; exit 128; fi; break ;; esac; done
n=$#
for a in "$@"; do
  case "$a" in https://github.com/acme/*.git) r="${a##*/}"; a="file://$here/repos/${r%.git}" ;; esac
  set -- "$@" "$a"
done
shift "$n"
exec git -c protocol.file.allow=always "$@"
"#;

impl S3 {
    /// Has the hub and its sandboxes run real Git.
    fn real_git(&self) {
        write_program(&self.here.join("hub-bin").join("git"), REAL_HUB_GIT);
        write_program(&self.here.join("bin").join("git"), "#!/bin/sh\nPATH=\"${PATH#*:}\" exec git \"$@\"\n");
    }

    /// A commit of `text` in the repository `name`, made if it is not there:
    /// its id.
    fn commit(&self, name: &str, text: &str) -> String {
        let src = self.here.join("repos").join(name);
        if !src.exists() {
            std::fs::create_dir_all(&src).unwrap();
            git(&src, &["init", "-q", "-b", "main"]);
        }
        std::fs::write(src.join("README.md"), text).unwrap();
        git(&src, &["add", "README.md"]);
        git(&src, &["commit", "-q", "-m", "a commit"]);
        git(&src, &["rev-parse", "HEAD"])
    }

    /// A thread of `project` (none: outside any) with its sandbox made: how
    /// that went, the base it was asked for from, and its workspace.
    async fn worked(&mut self, project: Option<&str>, contact: bool) -> (pill_hub::sandbox_links::SandboxTiming, Option<String>, PathBuf) {
        let thread = self.thread("Work", project);
        let _conn = self.made(&thread, EnsureOpts { contact, project: project.map(str::to_owned), image: None }).await;
        let timing = self.hub.sandbox_links.timings().pop().unwrap();
        assert_eq!((&timing.thread, timing.outcome), (&thread, "ready"));
        let from = lines(&self.here.join("created-ids")).into_iter().rfind(|line| line.contains(thread.as_str())).and_then(|line| line.split_once("--from ").map(|(_, rest)| rest.split(' ').next().unwrap().to_owned()));
        (timing, from, self.box_of(&thread).join("home").join("workspace"))
    }

    /// The bases of projects' repositories the provider keeps, once no other
    /// is being made there nor its staging sandbox left.
    async fn repo_bases(&self) -> Vec<String> {
        let (warm, id) = (self.hub.sandbox_links.warm().clone(), self.provider.id.clone());
        wait_for("no base being made", || !warm.repos_pending_at(&id) && !warm.making_now(&id) && !warm.pending_in_background(&id) && warm.staging_noted().is_empty()).await;
        let mut names: Vec<String> = std::fs::read_dir(self.here.join("bases")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with(pill_hub::sandbox_warm::REPO_PREFIX)).collect();
        names.sort();
        names
    }
}

/// Runs real Git in `dir` with no one's settings: what it said.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t.invalid"]).args(args).current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A project's first thread boots from the release's base, never held up,
/// and a base with its repositories in it is made after, from that one. The
/// next boots from it: sent nothing while the forge has nothing new, else
/// only what changed, worked out on the hub. The base keeps no key and no
/// person's identity; the thread's checkout is given its own. No other
/// project's thread boots from it, though its repositories are the same, nor
/// one outside any project, nor a contact's; nor the project's own once its
/// repositories are others, whose base takes its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_threads_boot_from_a_base_with_its_repositories_and_no_others_do() {
    let mut s = setup("s3-repo-base").await;
    s.real_git();
    let first = s.commit("site", "one\n");
    s.commit("api", "api\n");
    let key = "ghp_s3cretKeyNeverOnDisk";
    s.hub.keys.put_secret("git:repo-key", key, now_ms()).unwrap();
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:repo-key" } }));
    let project = |s: &mut S3, name: &str| {
        let project = s.member.created("project.create", json!({ "name": name }));
        s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
        project
    };
    let (ours, theirs) = (project(&mut s, "Ours"), project(&mut s, "Theirs"));
    let release = s.base_ready().await.expect("the release's base");

    let (timing, from, at) = s.worked(Some(&ours), false).await;
    assert_eq!((from.as_deref(), timing.warm_base_hit, timing.repo_delta_hit), (Some(release.as_str()), true, false), "not held up for one of its own");
    assert_eq!(git(&at, &["rev-parse", "HEAD"]), first);
    let [base] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
    assert!(base.len() <= 63 && base.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'), "{base}");
    let staged = lines(&s.here.join("created-args")).into_iter().find(|line| line.contains(&base)).unwrap();
    assert!(staged.contains(&format!("--from {release}")) && staged.contains("--isolated") && staged.contains("--ttl 1800") && !staged.contains("--project"), "{staged}");
    // Nothing of a key or a person in it.
    let kept = s.here.join("bases").join(&base);
    let config = text(&kept.join("workspace").join(".git").join("config"));
    assert!(config.contains("url = https://github.com/acme/site.git\n") && !config.contains("[user]") && !config.contains('@'), "{config}");
    assert!(!kept.join(".pill").join("seed").exists());
    for (path, bytes) in files_under(&kept) {
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(key) && !text.contains("noreply"), "{}", path.display());
    }

    // Nothing new at the forge: nothing sent.
    let _ = std::fs::remove_file(s.here.join("hub-ops"));
    let (timing, from, at) = s.worked(Some(&ours), false).await;
    assert_eq!((from.as_deref(), timing.repo_delta_hit, timing.git_send_ms), (Some(base.as_str()), true, 0));
    assert_eq!(lines(&s.here.join("hub-ops")), ["ls-remote"]);
    assert_eq!((git(&at, &["rev-parse", "HEAD"]), git(&at, &["status", "--short", "--branch"])), (first, "## main...origin/main".to_owned()));
    assert_eq!(git(&at, &["config", "--local", "--get", "user.email"]), "octo@users.noreply.github.com", "its own person's, given to it alone");
    // A commit since: that alone is asked of the forge, and sent.
    let second = s.commit("site", "two\n");
    let _ = std::fs::remove_file(s.here.join("hub-ops"));
    let (timing, from, at) = s.worked(Some(&ours), false).await;
    assert_eq!((from.as_deref(), timing.repo_delta_hit), (Some(base.as_str()), true));
    assert_eq!(lines(&s.here.join("hub-ops")), ["ls-remote", "fetch"]);
    assert_eq!((git(&at, &["rev-parse", "HEAD"]), text(&at.join("README.md"))), (second, "two\n".to_owned()));
    git(&at, &["fsck", "--connectivity-only"]);
    assert_eq!(s.repo_bases().await, std::slice::from_ref(&base), "not behind enough to be made anew");

    // No one else's thread.
    for (project, contact) in [(None, false), (Some(ours.as_str()), true), (Some(theirs.as_str()), false)] {
        let (_, from, _) = s.worked(project, contact).await;
        assert_eq!(from.as_deref(), Some(release.as_str()), "{project:?} {contact}");
    }
    let both = s.repo_bases().await;
    assert_eq!((both.len(), both.contains(&base)), (2, true), "the other project's own, beside it");
    let (_, from, _) = s.worked(Some(&theirs), false).await;
    assert!(from.is_some_and(|from| from != base && both.contains(&from)));

    // Its repositories others now.
    s.member.done("project.set_repos", json!({ "project": ours, "repos": [{ "repo": "acme/site", "git_account": account }, { "repo": "acme/api", "git_account": account }] }));
    let (_, from, at) = s.worked(Some(&ours), false).await;
    assert_eq!(from.as_deref(), Some(release.as_str()));
    assert!(at.join("site").join("README.md").exists() && at.join("api").join("README.md").exists() && !at.join("README.md").exists());
    let now = s.repo_bases().await;
    assert!(now.len() == 2 && !now.contains(&base), "in place of its last: {now:?}");
    let (timing, from, _) = s.worked(Some(&ours), false).await;
    assert!(timing.repo_delta_hit && from.is_some_and(|from| now.contains(&from)));
}

/// The skills kept under `home`, as a node there keeps them: the title of
/// each one's text.
fn skills_in(home: &Path) -> Vec<String> {
    let kept = std::fs::read_dir(home.join(".pill").join("node").join("skill_cache")).into_iter().flatten().map(|entry| entry.unwrap().path());
    let mut titles: Vec<String> = kept.map(|at| text(&at.join("SKILL.md")).trim_start_matches("# ").trim_end().to_owned()).collect();
    titles.sort();
    titles
}

impl S3 {
    /// A project working in the repository `acme/site`.
    fn on_site(&mut self, name: &str) -> String {
        let account = self.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:none" } }));
        let project = self.member.created("project.create", json!({ "name": name }));
        self.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
        project
    }

    /// A skill whose text is its name, for the work `access` says: its id.
    fn skill(&mut self, name: &str, access: serde_json::Value) -> String {
        self.member.created("skill.create", json!({ "slug": name, "name": name, "access": access, "files": [{ "path": "SKILL.md", "utf8": format!("# {name}\n") }] }))
    }

    /// Makes `thread`'s sandbox, asked for as one of `project`'s: the base it
    /// was asked for from, and the skills its disk holds before any turn.
    async fn booted(&mut self, thread: &ThreadId, project: &str) -> (Option<String>, Vec<String>) {
        let _conn = self.made(thread, EnsureOpts { contact: false, project: Some(project.to_owned()), image: None }).await;
        let from = lines(&self.here.join("created-ids")).into_iter().rfind(|line| line.contains(thread.as_str())).and_then(|line| line.split_once("--from ").map(|(_, rest)| rest.split(' ').next().unwrap().to_owned()));
        (from, skills_in(&self.box_of(thread).join("home")))
    }
}

/// A policy for the work of `project` alone.
fn only_for(project: &str) -> serde_json::Value {
    json!({ "audience": { "kind": "scoped", "projects": [project] } })
}

/// A project's base holds the skills that project is given, whichever thread
/// it is made for: one moved to another project since it was asked for puts
/// none of the other's in it. Each thread that boots from it starts with those
/// it is given itself, by every side of its work as the record says then: one
/// moved away, one under a thread of another project, and one under a thread
/// in a sealed compartment are left no other. None of these is a reason to
/// make the base anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_base_holds_its_own_skills_and_each_thread_starts_with_those_it_is_given() {
    let mut s = setup("s3-repo-base-skills").await;
    s.real_git();
    s.commit("site", "one\n");
    let ours = s.on_site("Ours");
    let theirs = s.member.created("project.create", json!({ "name": "Theirs" }));
    let closed = s.member.created("project.create", json!({ "name": "Closed" }));
    let wall = s.member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    s.member.done("project.set_compartment", json!({ "project": closed, "compartment": wall }));
    s.skill("everyones", json!({}));
    s.skill("ours", only_for(&ours));
    s.skill("theirs", only_for(&theirs));
    s.skill("closeds", only_for(&closed));
    let release = s.base_ready().await.expect("the release's base");

    // Theirs by the record, as its sandbox is asked for as one of ours.
    let moved = |s: &mut S3| {
        let thread = s.thread("Moved", Some(&ours));
        s.member.done("thread.move", json!({ "thread": thread, "project": theirs }));
        thread
    };
    let first = moved(&mut s);
    assert_eq!(s.booted(&first, &ours).await, (Some(release), Vec::new()));
    let [base] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
    let in_base = |s: &S3| skills_in(&s.here.join("bases").join(&base));
    assert_eq!(in_base(&s), ["everyones", "ours"], "never another project's");

    let under = |s: &mut S3, project: &str| {
        let parent = s.thread("Parent", Some(project));
        let child = s.member.created("thread.create", json!({ "title": "Child", "harness": "a-harness", "project": ours, "parent": { "thread": parent, "as": "helper" } }));
        s.member.done("thread.set_target", json!({ "thread": child, "target": format!("sandbox:{}", s.provider.id) }));
        ThreadId::parse(&child).unwrap()
    };
    let (own, away, across, sealed) = (s.thread("Ours", Some(&ours)), moved(&mut s), under(&mut s, &theirs), under(&mut s, &closed));
    for (thread, given) in [(&own, vec!["everyones", "ours"]), (&away, vec!["everyones"]), (&across, vec!["everyones"]), (&sealed, Vec::new())] {
        let (from, held) = s.booted(thread, &ours).await;
        assert_eq!(from.as_deref(), Some(base.as_str()), "{given:?}");
        assert_eq!(held, given);
    }
    assert_eq!(s.repo_bases().await, std::slice::from_ref(&base), "its project is given them still: never made anew for these");
    assert_eq!(in_base(&s), ["everyones", "ours"]);
}

/// A skill switched off, deleted or given to other work alone since a
/// project's base was made is on no disk a thread starts with, from the very
/// next one; and that base is made anew without it, at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_skill_revoked_since_a_projects_base_was_made_is_gone_before_its_next_thread_starts() {
    let mut s = setup("s3-repo-base-revoked").await;
    s.real_git();
    s.commit("site", "one\n");
    let ours = s.on_site("Ours");
    let theirs = s.member.created("project.create", json!({ "name": "Theirs" }));
    s.skill("kept", json!({}));
    let (off, deleted, narrowed) = (s.skill("off", json!({})), s.skill("deleted", only_for(&ours)), s.skill("narrowed", json!({})));
    s.base_ready().await.expect("the release's base");
    let thread = s.thread("First", Some(&ours));
    s.booted(&thread, &ours).await;
    let [mut base] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
    let mut given = vec!["deleted", "kept", "narrowed", "off"];
    assert_eq!(skills_in(&s.here.join("bases").join(&base)), given);

    for (command, args, gone) in [
        ("skill.update", json!({ "id": off, "on": false }), "off"),
        ("skill.delete", json!({ "id": deleted }), "deleted"),
        ("skill.set_access", json!({ "id": narrowed, "access": only_for(&theirs) }), "narrowed"),
    ] {
        s.member.done(command, args);
        given.retain(|name| *name != gone);
        let thread = s.thread("Next", Some(&ours));
        let (from, held) = s.booted(&thread, &ours).await;
        assert_eq!(from.as_deref(), Some(base.as_str()), "{command}");
        assert_eq!(held, given, "{command}");
        let [anew] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
        assert_ne!(anew, base, "{command}: another in its place");
        assert_eq!(skills_in(&s.here.join("bases").join(&anew)), given, "{command}");
        base = anew;
    }
    let thread = s.thread("Last", Some(&ours));
    assert_eq!(s.booted(&thread, &ours).await, (Some(base.clone()), vec!["kept".to_owned()]));
    assert_eq!(s.repo_bases().await, [base], "nothing in it revoked: kept");
}

/// A hub stopped between a sandbox's `create` from a project's base and its
/// skills gone through, its thread's turn waiting, never takes that one up
/// again once started: a skill switched off since the base was made is on its
/// disk still. It is let go, its server never dialled again, and the turn runs
/// in a fresh one, with no skill its thread is not given.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_left_part_made_by_a_stopped_hub_runs_no_turn_beside_a_skill_revoked_since() {
    let mut s = setup("s3-repo-base-stopped").await;
    s.real_git();
    s.commit("site", "one\n");
    let ours = s.on_site("Ours");
    s.skill("kept", json!({}));
    let off = s.skill("off", json!({}));
    s.base_ready().await.expect("the release's base");
    let first = s.thread("First", Some(&ours));
    s.booted(&first, &ours).await;
    let [base] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
    assert_eq!(skills_in(&s.here.join("bases").join(&base)), ["kept", "off"]);
    s.member.done("skill.update", json!({ "id": off, "on": false }));

    let thread = s.thread("Next", Some(&ours));
    std::fs::write(s.here.join("prepare-hangs"), thread.as_str()).unwrap();
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    wait_for("its workspace asked for", || s.here.join("prepare-held").exists()).await;
    // Its server is up, and dialled, meanwhile. Kept, so nothing of the
    // stopping hub's races what the next one does.
    let _left = tokio::time::timeout(WITHIN, s.conns.recv()).await.expect("dialled").expect("served");
    let half = s.hub.sandbox_links.binding(&thread).unwrap();
    assert_eq!((half.state, half.workspace.as_str()), (pill_hub::sandbox_links::BindingState::Creating, ""), "the premise: part made");
    assert_eq!(skills_in(&s.box_of(&thread).join("home")), ["kept", "off"], "the premise: as its base has them");
    let dialled = |s: &S3| lines(&s.here.join("endpoints")).iter().filter(|line| line.starts_with(&format!("{} ", half.sandbox_id))).count();
    let before = dialled(&s);

    let mut s = s.restarted().await;
    let clock = s.clock.clone();
    let _tick = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            clock.advance(1_000);
        }
    });
    let mut conn = tokio::time::timeout(WITHIN, s.conns.recv()).await.expect("dialled").expect("served");
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    assert_eq!((&turn.thread, turn.message.text.as_str()), (&thread, "Go"));
    let now = s.hub.sandbox_links.binding(&thread).unwrap();
    assert_ne!(now.sandbox_id, half.sandbox_id, "never the one part made");
    assert_eq!(now.state, pill_hub::sandbox_links::BindingState::Running);
    assert!(s.hub.sandbox_links.workspace_of(&thread).is_some());
    assert_eq!(skills_in(&s.box_of(&thread).join("home")), ["kept"]);
    let made = lines(&s.here.join("created-ids")).into_iter().find(|line| line.starts_with(&format!("{} ", now.sandbox_id))).unwrap();
    assert!(made.contains(&format!("--from {base}")), "gone through, not made without: {made}");
    assert!(lines(&s.here.join("destroyed")).contains(&half.sandbox_id), "let go");
    assert_eq!(dialled(&s), before, "never dialled again");
}

/// A project whose repositories could be put in no thread's sandbox (too much
/// for its line in a thread's time, say) has its base made all the same: the
/// next thread boots from it, and is sent only what changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_none_of_whose_threads_could_be_seeded_has_its_base_made_all_the_same() {
    let mut s = setup("s3-repo-base-unseeded").await;
    s.real_git();
    let head = s.commit("site", "one\n");
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:none" } }));
    let ours = s.member.created("project.create", json!({ "name": "Ours" }));
    s.member.done("project.set_repos", json!({ "project": ours, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    s.base_ready().await.expect("the release's base");
    // No checkout can be made but in the staging sandbox of a project's base.
    let only_staging = r#"#!/bin/sh
here="$(cd "$(dirname "$0")/.." && pwd)"
id="$(basename "$(dirname "$HOME")")"
grep "^$id " "$here/created-ids" | grep -q pill-sandbox-repo- || { echo "fatal: no room for it" >&2; exit 1; }
PATH="${PATH#*:}" exec git "$@"
"#;
    write_program(&s.here.join("bin").join("git"), only_staging);
    let thread = s.thread("Too slow", Some(&ours));
    let (why, _) = s.unmade(&thread, EnsureOpts { contact: false, project: Some(ours.clone()), image: None }).await;
    assert!(why.contains("acme/site.git could not be seeded"), "{why}");
    let [base] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
    s.real_git();
    let (timing, from, at) = s.worked(Some(&ours), false).await;
    assert_eq!((from.as_deref(), timing.repo_delta_hit), (Some(base.as_str()), true));
    assert_eq!(git(&at, &["rev-parse", "HEAD"]), head);
}

/// The hub's copies of a thread's repositories are brought to the forge's
/// `HEAD` while its sandbox is made, not once it runs: a slow forge is not
/// waited for after a provider slower still.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_repositories_are_fetched_while_its_sandbox_is_made() {
    let mut s = setup("s3-fetched-ahead").await;
    s.real_git();
    let head = s.commit("site", "one\n");
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:none" } }));
    let ours = s.member.created("project.create", json!({ "name": "Ours" }));
    s.member.done("project.set_repos", json!({ "project": ours, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    s.base_ready().await.expect("the release's base");
    // Its `create` ends only once the forge was asked.
    std::fs::write(s.here.join("create-awaits"), "hub-ops").unwrap();
    let (_, _, at) = s.worked(Some(&ours), false).await;
    assert_eq!(git(&at, &["rev-parse", "HEAD"]), head);
    assert!(!s.here.join("create-gave-up").exists(), "asked while it was made");
    std::fs::remove_file(s.here.join("create-awaits")).unwrap();
    s.repo_bases().await;
}

/// A project's base its provider boots nothing from (gone, or its image
/// replaced: `conflict`) is let go: its thread boots from the release's at
/// once, and another is made after. The release's refused so too, though
/// listed as ready still, the thread boots cold, and that is deleted and
/// made anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_base_refused_falls_back_to_the_releases_then_cold_and_is_made_anew() {
    let mut s = setup("s3-repo-base-refused").await;
    s.real_git();
    let head = s.commit("site", "one\n");
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:none" } }));
    let ours = s.member.created("project.create", json!({ "name": "Ours" }));
    s.member.done("project.set_repos", json!({ "project": ours, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let release = s.base_ready().await.expect("the release's base");
    s.worked(Some(&ours), false).await;
    let [mut base] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();

    let asked = |s: &S3, since: usize| lines(&s.here.join("created-args")).split_off(since).into_iter().filter(|line| !line.contains("--ttl 1800")).map(|line| line.split_once("--from ").map(|(_, rest)| rest.split(' ').next().unwrap().to_owned())).collect::<Vec<_>>();
    for conflict in [true, false] {
        let since = lines(&s.here.join("created-args")).len();
        if conflict {
            std::fs::write(s.here.join("from-conflicts"), format!("{base}\n")).unwrap();
        } else {
            std::fs::remove_dir_all(s.here.join("bases").join(&base)).unwrap();
        }
        let (timing, from, at) = s.worked(Some(&ours), false).await;
        assert_eq!((from.as_deref(), timing.warm_base_hit, timing.repo_delta_hit), (Some(release.as_str()), true, false), "{conflict}");
        assert_eq!(git(&at, &["rev-parse", "HEAD"]), head);
        let [anew] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
        assert_ne!(anew, base, "{conflict}: let go, and another made");
        assert_eq!(asked(&s, since)[..2], [Some(base.clone()), Some(release.clone())], "{conflict}");
        base = anew;
        let (timing, from, _) = s.worked(Some(&ours), false).await;
        assert_eq!((from.as_deref(), timing.repo_delta_hit), (Some(base.as_str()), true), "{conflict}");
    }

    let (since, saves) = (lines(&s.here.join("created-args")).len(), lines(&s.here.join("saves")).len());
    std::fs::write(s.here.join("from-conflicts"), "pill-sandbox-\n").unwrap();
    let (timing, from, at) = s.worked(Some(&ours), false).await;
    assert_eq!((from, timing.warm_base_hit), (None, false), "cold");
    assert_eq!(git(&at, &["rev-parse", "HEAD"]), head);
    assert_eq!(asked(&s, since)[..3], [Some(base.clone()), Some(release.clone()), None]);
    wait_for("the release's base saved again", || lines(&s.here.join("saves")).split_off(saves).iter().any(|line| line.starts_with(&format!("{release} ")))).await;
    let bases = s.here.join("bases");
    wait_for("the project's that boots nothing deleted", || !bases.join(&base).exists()).await;
    assert!(s.repo_bases().await.is_empty());
    std::fs::remove_file(s.here.join("from-conflicts")).unwrap();
    assert_eq!(s.base_ready().await.as_deref(), Some(release.as_str()));
    assert_eq!(s.worked(Some(&ours), false).await.1.as_deref(), Some(release.as_str()));
    assert_eq!(s.repo_bases().await.len(), 1);
}

/// A repository whose checkout never reads as unchanged (a file its commit
/// holds with the line ends its attributes say to change) is in its project's
/// base as any other is, alone or beside another: a base's checkouts are taken
/// at their word, so each thread from it is sent what changed alone, and starts
/// at the forge's `HEAD`, never at the base's commit. Nor is the base made anew
/// for it each time; and once the forge refuses the repository, no thread is
/// handed the base's copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repository_that_reads_as_changed_is_never_left_at_its_bases_commit() {
    let mut s = setup("s3-repo-base-crlf").await;
    s.real_git();
    s.commit("site", "one\n");
    let src = s.here.join("repos").join("site");
    for (file, text) in [("words.txt", "one\r\ntwo\r\n"), (".gitattributes", "*.txt text\n")] {
        std::fs::write(src.join(file), text).unwrap();
        git(&src, &["add", file]);
        git(&src, &["commit", "-q", "-m", file]);
    }
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:none" } }));
    let release = s.base_ready().await.expect("the release's base");
    let alone = s.member.created("project.create", json!({ "name": "Alone" }));
    s.member.done("project.set_repos", json!({ "project": alone, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    assert_eq!(s.worked(Some(&alone), false).await.1.as_deref(), Some(release.as_str()));
    let [only] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
    let (timing, from, _) = s.worked(Some(&alone), false).await;
    assert_eq!((from.as_deref(), timing.repo_delta_hit), (Some(only.as_str()), true), "of use to it alone");
    assert_eq!(s.repo_bases().await, std::slice::from_ref(&only));
    let tried = lines(&s.here.join("created-args")).iter().filter(|line| line.contains(pill_hub::sandbox_warm::REPO_PREFIX) && line.contains("--ttl 1800")).count();
    assert_eq!(tried, 1, "nor made again for each thread");

    s.commit("api", "api\n");
    let ours = s.member.created("project.create", json!({ "name": "Ours" }));
    s.member.done("project.set_repos", json!({ "project": ours, "repos": [{ "repo": "acme/site", "git_account": account }, { "repo": "acme/api", "git_account": account }] }));
    s.worked(Some(&ours), false).await;
    let base = s.repo_bases().await.into_iter().find(|name| *name != only).expect("its own base");
    let both = s.repo_bases().await;

    for text in ["two\n", "three\n"] {
        let head = s.commit("site", text);
        let (timing, from, at) = s.worked(Some(&ours), false).await;
        let at = at.join("site");
        assert_eq!((from.as_deref(), timing.repo_delta_hit), (Some(base.as_str()), true));
        assert_eq!(timing.git_pack_ms, 0, "never packed whole");
        assert_eq!((git(&at, &["rev-parse", "HEAD"]), std::fs::read_to_string(at.join("README.md")).unwrap()), (head, text.to_owned()));
        assert_eq!(std::fs::read_to_string(at.join("words.txt")).unwrap().replace("\r\n", "\n"), "one\ntwo\n");
        assert_eq!(s.repo_bases().await, both, "not made anew for it");
    }

    std::fs::write(s.here.join("forge-refuses"), "").unwrap();
    let thread = s.thread("No more", Some(&ours));
    let (why, destroyed) = s.unmade(&thread, EnsureOpts { contact: false, project: Some(ours.clone()), image: None }).await;
    assert!(why.contains("https://github.com/acme/site.git could not be seeded") && why.contains("403"), "{why}");
    assert!(destroyed >= 1 && s.hub.sandbox_links.binding(&thread).is_none(), "its sandbox let go, the base's copy with it");
}

/// A provider removed with no thread's sandbox left there has its projects'
/// bases deleted first; what could not be is deleted by a later sweep, the
/// provider kept for it, and then nothing of them is noted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_provider_removed_takes_its_projects_bases_with_it() {
    for fails in [false, true] {
        let mut s = setup(if fails { "s3-repo-base-removed-late" } else { "s3-repo-base-removed" }).await;
        s.real_git();
        s.commit("site", "one\n");
        let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:none" } }));
        let ours = s.member.created("project.create", json!({ "name": "Ours" }));
        s.member.done("project.set_repos", json!({ "project": ours, "repos": [{ "repo": "acme/site", "git_account": account }] }));
        s.base_ready().await.expect("the release's base");
        let thread = s.thread("Work", Some(&ours));
        let _conn = s.made(&thread, EnsureOpts { contact: false, project: Some(ours.clone()), image: None }).await;
        assert_eq!(s.repo_bases().await.len(), 1);
        s.hub.sandbox_links.teardown(&thread, None).await;
        assert!(s.hub.sandbox_links.binding(&thread).is_none(), "the premise: no thread's left there");
        let notes = s.hub.config.data.join("sandbox-repo-bases.json");
        let noted = || serde_json::from_str::<serde_json::Value>(&text(&notes)).unwrap().as_array().unwrap().len();
        assert_eq!(noted(), 1);

        if fails {
            std::fs::write(s.here.join("warm-delete-fails"), "").unwrap();
        }
        s.member.done("sandbox_provider.remove", json!({ "provider": s.provider.id }));
        assert_eq!((s.repo_bases().await.len(), noted()), if fails { (1, 1) } else { (0, 0) });
        if fails {
            s.hub.sandbox_links.reap_now().await;
            s.hub.sandbox_links.cleared_for_tests().await;
            assert_eq!((s.repo_bases().await.len(), noted()), (1, 1), "tried, and kept noted");
            // One that answers nothing holds up no sweep, nor the next.
            std::fs::write(s.here.join("warm-delete-hangs"), "").unwrap();
            for _ in 0..2 {
                tokio::time::timeout(Duration::from_secs(10), s.hub.sandbox_links.reap_now()).await.expect("never waited for");
            }
            assert_eq!(noted(), 1);
            std::fs::remove_file(s.here.join("warm-delete-hangs")).unwrap();
            s.hub.sandbox_links.cleared_for_tests().await;
            std::fs::remove_file(s.here.join("warm-delete-fails")).unwrap();
            s.hub.sandbox_links.reap_now().await;
            s.hub.sandbox_links.cleared_for_tests().await;
            assert_eq!((s.repo_bases().await.len(), noted()), (0, 0));
        }
    }
}

/// A project's thread starts in its sandbox's workspace with the project's
/// repository there, cloned on the hub: its key given to the hub's Git
/// alone, through an askpass for its own forge, redirects off; nothing of
/// it in what the sandbox is sent, runs or keeps. A key never goes with an
/// address on another forge, nor to a redirect. A contact's conversation in
/// a project gets an empty workspace; a helper works in its parent's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_sandbox_is_seeded_with_no_key_ever_leaving_the_hub() {
    let mut s = setup_seeding_alone("s3-git").await;
    let key = "ghp_s3cretKeyNeverOnDisk";
    s.hub.keys.put_secret("git:repo-key", key, now_ms()).unwrap();
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:repo-key" } }));
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let thread = s.thread("Build the site", Some(&project));
    let mut conn = s.made(&thread, EnsureOpts { contact: false, project: Some(project.clone()), image: None }).await;

    let at = s.box_of(&thread);
    let workspace = at.join("home").join("workspace");
    assert_eq!(s.hub.sandbox_links.workspace_of(&thread).as_deref(), Some(std::fs::canonicalize(&workspace).unwrap().to_str().unwrap()));
    assert_eq!(lines(&s.here.join("hub-clones")), vec![format!("https://github.com/acme/site.git|octo|{key}")], "the hub's Git got the key");
    let argv = text(&s.here.join("hub-argv"));
    assert!(argv.contains("http.followRedirects=false") && argv.contains("--bare") && argv.contains("--depth=1") && !argv.contains(key), "{argv}");
    assert!(workspace.join(".git").join("objects").join("README").exists(), "checked out from what was sent");
    let remote = text(&workspace.join(".git").join("config"));
    assert!(remote.contains("url = https://github.com/acme/site.git") && !remote.contains(key), "{remote}");
    assert!(!text(&s.here.join("exec-log")).contains(key), "never in what the sandbox was sent or ran");
    assert!(!text(&s.here.join("sandbox-argv")).contains(key));
    for (path, bytes) in files_under(&at) {
        assert!(!String::from_utf8_lossy(&bytes).contains(key), "the key is in {}", path.display());
    }
    assert!(files_under(&at.join("home").join(".pill").join("seed")).is_empty(), "what was sent is gone");

    // A helper of the thread, started in its turn, works in its workspace.
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;
    wait_for("the turn to be open", || s.hub.transcripts.view(&thread).is_some_and(|v| v.turn_open)).await;
    let helper: ThreadId = IdGen::new().id(now_ms());
    conn.send(&NodeFrame::Helper(pill_proto::wire::HelperFrame { thread: helper.clone(), parent: thread.clone(), title: "Look".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None })).await;
    conn.until("the helper's leave", |f| matches!(f, HubFrame::HelperGranted(g) if g.helper == helper || g.thread == helper).then_some(())).await;
    assert_eq!(s.hub.sandbox_links.workspace_of(&helper), s.hub.sandbox_links.workspace_of(&thread));

    // A contact's conversation in the same project: an empty workspace.
    let guest = s.thread("A guest's", Some(&project));
    let _conn = s.made(&guest, EnsureOpts { contact: true, project: Some(project.clone()), image: None }).await;
    let guest_at = s.box_of(&guest).join("home").join("workspace");
    assert!(guest_at.is_dir() && std::fs::read_dir(&guest_at).unwrap().next().is_none(), "an empty workspace");
    assert_eq!(lines(&s.here.join("hub-clones")).len(), 1, "nothing cloned for a contact");

    // An address on another forge, beside one on its own: the foreign one
    // is never cloned on the hub (nor given a key), the other goes into a
    // folder of its own.
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/api", "git_account": account }, { "repo": "https://elsewhere.invalid/acme/site", "git_account": account }] }));
    let both = s.thread("Both", Some(&project));
    let _conn = s.made(&both, EnsureOpts { contact: false, project: Some(project.clone()), image: None }).await;
    let both_at = s.box_of(&both).join("home").join("workspace");
    assert!(both_at.join("api").join(".git").exists() && !both_at.join("site").exists());
    let clones = lines(&s.here.join("hub-clones"));
    assert!(clones.contains(&format!("https://github.com/acme/api.git|octo|{key}")), "{clones:?}");
    assert!(!clones.iter().any(|c| c.contains("elsewhere.invalid")), "never reached from the hub: {clones:?}");
    assert!(!text(&s.here.join("hub-argv")).contains("elsewhere.invalid"));

    // Redirected elsewhere: the askpass gives nothing.
    std::fs::write(s.here.join("redirect"), "").unwrap();
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let moved = s.thread("Redirected", Some(&project));
    let _conn = s.made(&moved, EnsureOpts { contact: false, project: Some(project.clone()), image: None }).await;
    assert_eq!(lines(&s.here.join("hub-clones")).last().unwrap(), "https://github.com/acme/site.git||", "nothing for another host");
    std::fs::remove_file(s.here.join("redirect")).unwrap();

    // A clone of the thread's own repository that fails: its fresh sandbox
    // is let go at once, never one the thread starts in without it, and
    // why is said, its key hidden.
    std::fs::write(s.here.join("hub-clone-fails"), "").unwrap();
    let failing = s.thread("Clone fails", Some(&project));
    let (why, destroyed) = s.unmade(&failing, EnsureOpts { contact: false, project: Some(project), image: None }).await;
    assert!(why.contains("https://github.com/acme/site.git could not be seeded"), "{why}");
    assert!(!why.contains(key), "{why}");
    assert_eq!(destroyed, 1, "the fresh sandbox is destroyed, never left billed");
    assert!(s.hub.sandbox_links.binding(&failing).is_none_or(|b| b.state == pill_hub::sandbox_links::BindingState::Expired || b.sandbox_id.is_empty()), "nothing left bound");
    assert!(!text(&s.here.join("exec-log")).contains(key));
}

/// A stand-in machine with the forge's CLI signed in: answers each `token`
/// call with what `answer` holds (as `gh auth status --json hosts
/// --show-token` reads), noting each call it is asked.
struct CliNode {
    id: String,
    asked: Arc<std::sync::Mutex<Vec<pill_proto::wire::ForgeOrder>>>,
    answer: Arc<std::sync::Mutex<serde_json::Value>>,
    task: tokio::task::JoinHandle<()>,
}

impl CliNode {
    async fn pair(s: &mut S3, name: &str, answer: serde_json::Value) -> CliNode {
        let id: pill_proto::NodeId = IdGen::new().id(now_ms());
        let key = format!("the-key-of-{name}");
        s.member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&key) }));
        let (mut node, _) = StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), id.as_str(), &key).await;
        let asked: Arc<std::sync::Mutex<Vec<pill_proto::wire::ForgeOrder>>> = Arc::default();
        let answer = Arc::new(std::sync::Mutex::new(answer));
        let task = tokio::spawn({
            let (asked, answer) = (asked.clone(), answer.clone());
            async move {
                loop {
                    let frame = match node.next(Duration::from_secs(3600)).await {
                        Ok(frame) => frame,
                        Err(why) if why.starts_with("closed") => return,
                        Err(_) => continue,
                    };
                    match frame {
                        HubFrame::ForgeCall(order) => {
                            asked.lock().unwrap().push(order.clone());
                            let said = answer.lock().unwrap().clone();
                            // A machine that never answers.
                            if said.get("silent").is_some() {
                                continue;
                            }
                            let items = match said.get("items") {
                                Some(items) => serde_json::from_value(items.clone()).unwrap(),
                                None => vec![serde_json::from_value(json!({ "hosts": said["hosts"] })).unwrap()],
                            };
                            let error = said.get("error").and_then(|e| e.as_str()).map(str::to_owned);
                            node.send(&NodeFrame::Forge(pill_proto::wire::ForgeFrame { id: order.id.clone(), items, error })).await;
                        }
                        HubFrame::Settings(settings) => node.applied(&settings.id).await,
                        HubFrame::Tools(tools) => node.applied(&tools.id).await,
                        HubFrame::CreateThread(create) => node.applied(&create.id).await,
                        _ => {}
                    }
                }
            }
        });
        CliNode { id: id.to_string(), asked, answer, task }
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn answer(&self, answer: serde_json::Value) {
        *self.answer.lock().unwrap() = answer;
    }
}

/// What `gh` says of the accounts signed in to github.com.
fn signed_in(login: &str, state: &str, token: &str) -> serde_json::Value {
    json!({ "hosts": { "github.com": [{ "state": state, "active": true, "host": "github.com", "login": login, "token": token }] } })
}

/// Nothing anywhere the sandbox was sent, ran or keeps, nor anything the
/// hub keeps (its files, and each secret it keeps, opened), holds the key.
fn nowhere_but_the_clone(s: &S3, at: &Path, key: &str) {
    assert!(!s.hub.keeps_secret_holding(key), "the key is among the hub's secrets");
    assert!(!text(&s.here.join("exec-log")).contains(key), "never in what the sandbox was sent or ran");
    assert!(!text(&s.here.join("sandbox-argv")).contains(key));
    assert!(!text(&s.here.join("hub-argv")).contains(key), "never on the hub's command line");
    for (path, bytes) in files_under(at).into_iter().chain(files_under(&s.hub.config.data)) {
        assert!(!String::from_utf8_lossy(&bytes).contains(key), "the key is in {}", path.display());
    }
}

/// A project's repositories on a Git account signed in with a CLI on a
/// machine: the hub asks that CLI for a token once per seeding however many
/// repositories it has, clones each with it through its askpass for its
/// own forge alone, and keeps it nowhere: not in what the sandbox is sent,
/// runs or keeps, not on a command line, not in the hub's own files. A
/// contact's conversation asks nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cli_accounts_private_repositories_are_seeded_with_a_token_its_machine_gives() {
    let mut s = setup_seeding_alone("s3-cli-git").await;
    let key = "gho_cliMintedNeverKept42";
    let laptop = CliNode::pair(&mut s, "the laptop", signed_in("octo", "success", key)).await;
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": laptop.id, "program": "gh" } }));
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }, { "repo": "acme/api", "git_account": account }] }));
    let thread = s.thread("Build the site", Some(&project));
    let _conn = s.made(&thread, EnsureOpts { contact: false, project: Some(project.clone()), image: None }).await;

    assert_eq!(laptop.asked(), 1, "one ask for both repositories");
    let order = laptop.asked.lock().unwrap()[0].clone();
    assert_eq!((order.call.as_str(), order.host.as_deref(), order.repo.as_str(), order.pr.as_str()), ("token", Some("github.com"), "", ""));
    let mut clones = lines(&s.here.join("hub-clones"));
    clones.sort();
    assert_eq!(clones, vec![format!("https://github.com/acme/api.git|octo|{key}"), format!("https://github.com/acme/site.git|octo|{key}")], "the hub's Git got the key");
    let at = s.box_of(&thread);
    let workspace = at.join("home").join("workspace");
    for dir in ["site", "api"] {
        assert!(workspace.join(dir).join(".git").join("objects").join("README").exists(), "{dir} checked out");
        let remote = text(&workspace.join(dir).join(".git").join("config"));
        assert!(remote.contains(&format!("url = https://github.com/acme/{dir}.git")) && !remote.contains(key), "{remote}");
    }
    nowhere_but_the_clone(&s, &at, key);
    // The check of the hub's secrets opens them: one kept is found.
    s.hub.keys.put_secret("git:control", "control-secret-value", now_ms()).unwrap();
    assert!(s.hub.keeps_secret_holding("control-secret-value"));
    assert!(files_under(&s.hub.config.data.join("seeding")).is_empty(), "no clone nor key's file left on the hub");

    // A fresh seeding asks again: nothing was kept from the last.
    let again = s.thread("Again", Some(&project));
    let _conn = s.made(&again, EnsureOpts { contact: false, project: Some(project.clone()), image: None }).await;
    assert_eq!(laptop.asked(), 2);

    // A contact's conversation in the same project: nothing asked, nothing cloned.
    let cloned = lines(&s.here.join("hub-clones")).len();
    let guest = s.thread("A guest's", Some(&project));
    let _conn = s.made(&guest, EnsureOpts { contact: true, project: Some(project.clone()), image: None }).await;
    let guest_at = s.box_of(&guest).join("home").join("workspace");
    assert!(guest_at.is_dir() && std::fs::read_dir(&guest_at).unwrap().next().is_none(), "an empty workspace");
    assert_eq!(laptop.asked(), 2, "no token asked for a contact");
    assert_eq!(lines(&s.here.join("hub-clones")).len(), cloned);
    laptop.task.abort();
}

/// The base of a project's repositories is seeded with a token of its own:
/// the thread's is dropped once its sandbox is seeded, so a CLI account's
/// machine is asked once more as that base is made, and no more after but
/// for each thread's own seeding. The base keeps no key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_base_asks_a_cli_account_for_a_token_of_its_own_once() {
    let mut s = setup("s3-cli-repo-base").await;
    s.real_git();
    s.commit("site", "one\n");
    let key = "gho_cliBaseNeverKept42";
    let laptop = CliNode::pair(&mut s, "the laptop", signed_in("octo", "success", key)).await;
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": laptop.id, "program": "gh" } }));
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let release = s.base_ready().await.expect("the release's base");

    let (_, from, _) = s.worked(Some(&project), false).await;
    assert_eq!(from.as_deref(), Some(release.as_str()));
    let [base] = <[String; 1]>::try_from(s.repo_bases().await).unwrap();
    assert_eq!(laptop.asked(), 2, "once for the thread, once for the base");
    nowhere_but_the_clone(&s, &s.here.join("bases"), key);

    let (_, from, _) = s.worked(Some(&project), false).await;
    assert_eq!(from.as_deref(), Some(base.as_str()));
    assert_eq!(s.repo_bases().await, [base], "none made again");
    assert_eq!(laptop.asked(), 3, "the thread's own seeding alone");
    laptop.task.abort();
}

/// A CLI account out of the project's reach is never asked, and its
/// repository is cloned with no key; one signed in as someone else, or
/// failing, or a machine away gives none: a public repository is still
/// cloned, a private one is left out with the workspace there, and no key
/// is said anywhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cli_account_out_of_reach_or_unable_gives_no_token_and_the_workspace_is_made() {
    let mut s = setup_seeding_alone("s3-cli-git-none").await;
    let key = "gho_wrongPlaceNeverUsed7";
    let laptop = CliNode::pair(&mut s, "the laptop", signed_in("octo", "success", key)).await;
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": laptop.id, "program": "gh" } }));
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    // The record refuses to narrow an account past the repositories that
    // use it: one kept so from before is rewritten as it is kept.
    let reach = |s: &S3, projects: serde_json::Value| {
        let db = rusqlite::Connection::open(s.hub.config.record_path()).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let body: String = db.query_row("SELECT body FROM r_git_account WHERE id = ?1", [&account], |row| row.get(0)).unwrap();
        let mut row: serde_json::Value = serde_json::from_str(&body).unwrap();
        row["reach"] = json!({ "projects": projects });
        db.execute("UPDATE r_git_account SET body = ?1 WHERE id = ?2", rusqlite::params![row.to_string(), account]).unwrap();
    };
    let mut made = 0;
    let mut seed = |s: &mut S3| {
        made += 1;
        let thread = s.thread(&format!("Seeding {made}"), Some(&project));
        (thread, EnsureOpts { contact: false, project: Some(project.clone()), image: None })
    };

    // Out of reach: its machine is never asked; cloned with no key.
    reach(&s, json!({ "kind": "none" }));
    let (thread, opts) = seed(&mut s);
    let _conn = s.made(&thread, opts).await;
    assert_eq!(laptop.asked(), 0, "never asked out of reach");
    assert_eq!(lines(&s.here.join("hub-clones")).last().unwrap(), "https://github.com/acme/site.git||");
    assert!(s.box_of(&thread).join("home").join("workspace").join(".git").exists(), "a public repository is still cloned");

    // Signed in as someone else: no key goes.
    reach(&s, json!({ "kind": "all" }));
    laptop.answer(signed_in("mallory", "success", key));
    let (thread, opts) = seed(&mut s);
    let _conn = s.made(&thread, opts).await;
    assert_eq!(laptop.asked(), 1);
    assert_eq!(lines(&s.here.join("hub-clones")).last().unwrap(), "https://github.com/acme/site.git||");
    nowhere_but_the_clone(&s, &s.box_of(&thread), key);

    // Failing there, and the repository private: the thread's own
    // repository cannot be seeded, so its fresh sandbox is let go and why
    // said, the failing account's token said nowhere.
    laptop.answer(json!({ "hosts": { "github.com": [{ "state": "error", "active": true, "login": "octo", "token": key, "error": "the token in the keyring is invalid" }] }, "error": "exit status 1" }));
    std::fs::write(s.here.join("hub-clone-fails"), "").unwrap();
    let (thread, opts) = seed(&mut s);
    let (why, destroyed) = s.unmade(&thread, opts).await;
    assert_eq!(laptop.asked(), 2);
    assert!(why.contains("acme/site.git could not be seeded") && !why.contains(key), "{why}");
    assert_eq!(destroyed, 1, "let go, never left billed");
    assert!(!lines(&s.here.join("hub-clones")).iter().any(|c| c.contains(key)));
    nowhere_but_the_clone(&s, &s.here.join("boxes"), key);

    // Its machine away: not waited on; a public repository still cloned.
    std::fs::remove_file(s.here.join("hub-clone-fails")).unwrap();
    laptop.task.abort();
    let before = tokio::time::Instant::now();
    let (thread, opts) = seed(&mut s);
    let _conn = s.made(&thread, opts).await;
    assert!(before.elapsed() < Duration::from_secs(25), "never waited on past its bound");
    assert_eq!(lines(&s.here.join("hub-clones")).last().unwrap(), "https://github.com/acme/site.git||");
    assert!(s.box_of(&thread).join("home").join("workspace").join(".git").exists());
}

/// Asking a CLI for its token and cloning share the seeding's one
/// deadline: a machine that never answers takes it all, so nothing is
/// cloned after, and the sandbox (without the thread's own repository) is
/// let go, why said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_silent_cli_machine_never_stretches_seeding_past_its_deadline() {
    let total = Duration::from_secs(3);
    let mut s = setup_with("s3-cli-git-deadline", |config| config.sandbox_seed.total = total).await;
    let laptop = CliNode::pair(&mut s, "the laptop", json!({ "silent": true })).await;
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": laptop.id, "program": "gh" } }));
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let thread = s.thread("Silent", Some(&project));
    let before = tokio::time::Instant::now();
    let (why, destroyed) = s.unmade(&thread, EnsureOpts { contact: false, project: Some(project.clone()), image: None }).await;
    let took = before.elapsed();
    assert_eq!(laptop.asked(), 1, "asked once: a wait spent whole is never asked again");
    assert!(lines(&s.here.join("hub-clones")).is_empty(), "the deadline was spent asking: nothing cloned after it");
    assert!(took >= total, "waited on the silent machine up to the deadline: {took:?}");
    assert!(took < total + Duration::from_secs(12), "never a second deadline for the clones: {took:?}");
    assert!(why.contains("acme/site.git could not be seeded") && why.contains("ran out of time"), "{why}");
    assert_eq!(destroyed, 1, "its own sandbox let go, never left billed");
    assert!(s.hub.sandbox_links.binding(&thread).is_none_or(|b| b.state == pill_hub::sandbox_links::BindingState::Expired), "nothing left bound");
    laptop.task.abort();
}

/// A thread in a cloud sandbox is offered a private link to a port it
/// serves, of its own sandbox alone, never public and never the sandbox
/// server's own port.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_sandbox_gets_a_private_link_to_its_own_port_alone() {
    let mut s = setup("s3-preview").await;
    let thread = s.thread("A web app", None);
    let mut conn = s.made(&thread, EnsureOpts::default()).await;
    let sandbox = s.hub.sandbox_links.binding(&thread).unwrap().sandbox_id;
    let other = s.thread("Another", None);
    let _other_conn = s.made(&other, EnsureOpts::default()).await;

    // Its list of tools has it; a thread on no sandbox's is not listed it
    // (it finds it with `tool_find`, for a sandbox its job kept).
    let (_, offered) = s.hub.tools.list_for(&thread).await;
    assert!(offered.iter().any(|t| t.name == "sandbox_preview"));
    // And the owner's files on other machines, read, browsed, found and
    // searched at once (RF-1), never through `tool_find` first.
    for files in pill_hub::tools::SANDBOX_FILES_LISTED {
        assert!(offered.iter().any(|t| t.name == *files), "{files}");
    }
    let plain = ThreadId::parse(&s.member.created("thread.create", json!({ "title": "On no sandbox", "harness": "a-harness" }))).unwrap();
    let (_, offered) = s.hub.tools.list_for(&plain).await;
    assert!(!offered.iter().any(|t| t.name == "sandbox_preview"));

    let call = |n: u32, args: serde_json::Value| ToolCallFrame { call: format!("c{n}"), thread: thread.clone(), tool: "sandbox_preview".into(), arguments: args, at: now_ms() };
    conn.send(&NodeFrame::ToolCall(call(1, json!({ "port": 3000 })))).await;
    let answer = conn.until("the link", |f| if let HubFrame::ToolResult(r) = f { (r.call == "c1").then(|| r.clone()) } else { None }).await;
    assert!(answer.error.is_none(), "{answer:?}");
    let link: serde_json::Value = serde_json::from_str(&answer.content).unwrap();
    assert_eq!(link["public"], false);
    assert!(link["url"].as_str().unwrap().contains(&format!("_token=tok-{sandbox}")), "{link}");
    assert!(lines(&s.here.join("endpoints")).contains(&format!("{sandbox} 3000 false")), "asked private");

    for (n, args, why) in [
        (2, json!({ "port": s.hub.config.sandbox_port }), "own"),
        (3, json!({ "port": 0 }), "1 to 65535"),
        (4, json!({ "port": 3000, "thread": other }), "its own sandbox alone"),
    ] {
        conn.send(&NodeFrame::ToolCall(call(n, args))).await;
        let id = format!("c{n}");
        let refused = conn.until("a refusal", |f| if let HubFrame::ToolResult(r) = f { (r.call == id).then(|| r.clone()) } else { None }).await;
        let said = format!("{} {}", refused.content, refused.error.unwrap_or_default());
        assert!(said.contains(why), "{n}: {said}");
    }
    assert!(!lines(&s.here.join("endpoints")).iter().any(|l| l.ends_with("true")), "never public");
    // The member names the thread.
    let read = s.member.get("read", json!({ "name": "sandbox.preview", "args": { "port": 8080, "thread": thread } }));
    assert_eq!(read["public"], false, "{read}");
}

/// The links into a port of a thread's sandbox are ended early by the
/// thread itself, its project's Hive or the member; never by a peer nor
/// another project's, and never the sandbox server's own, which the hub
/// runs the thread over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_previews_links_are_revoked_by_its_thread_its_hive_or_the_member_alone() {
    let mut s = setup("s3-preview-revoke").await;
    let project = s.member.created("project.create", json!({ "name": "Web" }));
    let hive = s.thread("Hive", Some(&project));
    let roles = s.hub.record.read(|store| store.all::<pill_proto::Role>()).await.unwrap();
    let workhorse = roles.into_iter().find(|r| r.project_role == Some(pill_proto::ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project: of } if of.as_str() == project)).unwrap().id;
    let mut workers = Vec::new();
    for title in ["Leaks a link", "A peer"] {
        // A project's workers are its Hive's to start, never the member's.
        let create = pill_proto::Command::ThreadCreate(serde_json::from_value(json!({ "title": title, "harness": "a-harness", "project": project, "role": workhorse })).unwrap());
        let made = s.hub.record.apply(pill_proto::Envelope::new(format!("worker: {title}"), pill_proto::Actor::Thread { thread: hive.clone() }, create)).await.unwrap();
        let pill_proto::Output::Created { row } = made.output else { panic!("{made:?}") };
        let id = row.id;
        s.member.done("thread.set_target", json!({ "thread": id, "target": format!("sandbox:{}", s.provider.id) }));
        workers.push(ThreadId::parse(&id).unwrap());
    }
    let (worker, peer) = (workers[0].clone(), workers[1].clone());
    let other = s.thread("Another project's", None);
    let opts = || EnsureOpts { contact: false, project: Some(project.clone()), image: None };
    let mut hive_conn = s.made(&hive, opts()).await;
    let mut worker_conn = s.made(&worker, opts()).await;
    let mut peer_conn = s.made(&peer, opts()).await;
    let mut other_conn = s.made(&other, EnsureOpts::default()).await;
    let sandbox = s.hub.sandbox_links.binding(&worker).unwrap().sandbox_id;
    let revokes = |s: &S3| if s.here.join("revokes").exists() { lines(&s.here.join("revokes")) } else { Vec::new() };
    let said = |r: &pill_proto::wire::ToolResult| -> serde_json::Value {
        assert!(r.error.is_none(), "{r:?}");
        serde_json::from_str(&r.content).unwrap()
    };

    let link = said(&tool_call(&mut worker_conn, &worker, 1, "sandbox_preview", json!({ "port": 3000 })).await);
    assert_eq!((&link["revocable"], &link["expires_at"], &link["lifetime"]), (&json!(true), &json!(4_102_444_800_000_i64), &json!("until_stopped")), "{link}");
    // A peer, or a thread elsewhere, never; nor any one the server's port.
    let own = s.hub.config.sandbox_port;
    for (n, by, args, why) in [
        (2, &peer, json!({ "port": 3000, "thread": worker }), "its own sandbox's links alone"),
        (3, &other, json!({ "port": 3000, "thread": worker }), "its own sandbox's links alone"),
        (4, &worker, json!({ "port": own }), "never revoked"),
        (5, &hive, json!({ "port": own, "thread": worker }), "never revoked"),
        (6, &worker, json!({ "port": 0 }), "1 to 65535"),
        (7, &worker, json!({ "port": own, "sandbox": sandbox }), "no sandbox a job of yours kept"),
    ] {
        let conn = match by {
            by if *by == peer => &mut peer_conn,
            by if *by == other => &mut other_conn,
            by if *by == hive => &mut hive_conn,
            _ => &mut worker_conn,
        };
        let refused = tool_call(conn, by, n, "sandbox_preview_revoke", args).await;
        assert!(refused.error.as_deref().unwrap_or_default().contains(why), "{n}: {refused:?}");
    }
    let refused = s.member.try_get("read", json!({ "name": "sandbox.preview_revoke", "args": { "port": own, "thread": worker } })).unwrap_err();
    assert!(refused.to_string().contains("never revoked"), "{refused}");
    let refused = s.member.try_get("read", json!({ "name": "sandbox.preview_revoke", "args": { "port": 3000 } })).unwrap_err();
    assert!(refused.to_string().contains("name the `thread`"), "{refused}");
    assert!(revokes(&s).is_empty(), "the provider was never asked: {:?}", revokes(&s));

    // The worker's Hive ends the leaked link; the worker's own ask then
    // finds none open, and says so.
    let ended = said(&tool_call(&mut hive_conn, &hive, 8, "sandbox_preview_revoke", json!({ "port": 3000, "thread": worker })).await);
    assert_eq!(ended, json!({ "port": 3000, "public": false, "revoked": true, "was_open": true }));
    assert_eq!(revokes(&s), [format!("{sandbox} --port 3000")], "the worker's sandbox, never asked public");
    for (n, args) in [(9, json!({ "port": 3000 })), (10, json!({ "port": 3000, "thread": worker }))] {
        let again = said(&tool_call(&mut worker_conn, &worker, n, "sandbox_preview_revoke", args).await);
        assert_eq!(again, json!({ "port": 3000, "public": false, "revoked": true, "was_open": false }));
    }
    // A new link, ended by the member.
    said(&tool_call(&mut worker_conn, &worker, 11, "sandbox_preview", json!({ "port": 3000 })).await);
    let ended = s.member.get("read", json!({ "name": "sandbox.preview_revoke", "args": { "port": 3000, "thread": worker } }));
    assert_eq!((&ended["revoked"], &ended["was_open"]), (&json!(true), &json!(true)), "{ended}");
    let asked = revokes(&s).len();

    // Found with `tool_find`, listed to none; the preview's own listing is as it was.
    let (_, offered) = s.hub.tools.list_for(&worker).await;
    assert!(offered.iter().any(|t| t.name == "sandbox_preview") && !offered.iter().any(|t| t.name == "sandbox_preview_revoke"));

    // A Hive that only reads ends no one's links, its own sandbox's neither.
    let of = hive.clone();
    let hive_role = s.hub.record.read(move |store| store.find::<pill_proto::Thread>(of.as_str())).await.unwrap().unwrap().role.unwrap();
    s.member.done("role.update", json!({ "role": hive_role, "reads_only": true }));
    for (n, args) in [(12, json!({ "port": 3000, "thread": worker })), (13, json!({ "port": 3000 }))] {
        let refused = tool_call(&mut hive_conn, &hive, n, "sandbox_preview_revoke", args).await;
        assert!(refused.error.as_deref().unwrap_or_default().contains("only reads"), "{n}: {refused:?}");
    }
    assert_eq!(revokes(&s).len(), asked, "never asked of the provider");
}

/// The stand-in's `exec` with this machine's basic programs alone on its
/// `PATH` (no `systemctl`, no `pill-node`) and a `uname` that says Linux on
/// x86_64.
fn tools_only(here: &Path) {
    let tools = here.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    for name in ["sh", "cat", "chmod", "mkdir", "rm", "mv", "cp", "gzip", "base64", "sha256sum", "ln", "grep", "printf", "id", "mktemp"] {
        if let Some(found) = std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()) {
            let _ = std::os::unix::fs::symlink(found, tools.join(name));
        }
    }
    write_program(&tools.join("uname"), "#!/bin/sh\ncase \"$1\" in -m) echo x86_64 ;; *) echo Linux ;; esac\n");
    std::fs::write(here.join("tools-only"), "").unwrap();
}

/// A stand-in `pill-node` that says it is `version`.
fn node_program(path: &Path, version: &str) {
    write_program(path, &format!("#!/bin/sh\ncase \"$1\" in --version) echo \"pill-node {version}\" ;; esac\nexit 0\n"));
}

/// A provider whose image has no `pill-node`, or one of another release:
/// the hub's own staging says so, the hub puts its own `pill-node` into the
/// staging sandbox, stages it again and saves the base with it; the
/// staging sandbox is destroyed, and threads boot from the base.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_base_is_given_the_hubs_pill_node_when_its_image_has_none_or_another_release() {
    for old in [None, Some("0.0.1-old")] {
        let name = if old.is_some() { "s3-warm-node-old" } else { "s3-warm-node-none" };
        let mut s = setup_with(name, |config| {
            config.sandbox_warm_staging = None;
            config.sandbox_node_bin = Some(config.data.parent().unwrap().join("pill-node-to-send"));
        })
        .await;
        tools_only(&s.here);
        let to_send = s.here.parent().unwrap().join("pill-node-to-send");
        node_program(&to_send, pill_hub::config::VERSION);
        if let Some(old) = old {
            node_program(&s.here.join("bin").join("pill-node"), old);
        }
        let warm = s.hub.sandbox_links.warm().clone();
        let base = warm.base().to_owned();
        assert_eq!(s.base_ready_once().await, None, "made off the thread's way");
        wait_for("the base to be saved", || lines(&s.here.join("saves")).len() == 1).await;
        wait_for("its staging sandbox to be destroyed", || lines(&s.here.join("destroyed")).len() == 1).await;
        let kept = s.here.join("bases").join(&base).join(".pill/bin/pill-node");
        assert_eq!(std::fs::read(&kept).unwrap(), std::fs::read(&to_send).unwrap(), "{name}: the base has the hub's pill-node");
        let log = text(&s.here.join("exec-log"));
        assert_eq!(log.matches("uname -s").count(), 1, "{name}: asked what it is once");
        assert_eq!(log.matches("sha256sum -c").count(), 1, "{name}: put in once");
        assert!(std::fs::read_dir(s.here.join("boxes")).unwrap().next().is_none(), "{name}: no staging sandbox left behind");
        wait_for("its note to go", || warm.staging_noted().is_empty()).await;
        assert!(!warm.cooling(&s.provider.id), "{name}: never put aside");
        assert_eq!(s.base_ready().await.as_deref(), Some(base.as_str()));

        // A thread's sandbox boots from it, with the hub's pill-node.
        let thread = s.thread("Warm start", None);
        let _conn = s.made(&thread, EnsureOpts::default()).await;
        let made = lines(&s.here.join("created-args"));
        assert!(made[1].contains(&format!("--from {base}")), "{name}: {}", made[1]);
        assert!(s.box_of(&thread).join("home/.pill/bin/pill-node").exists());
    }
}

/// The hub's own staging finds no `pill-node` and the hub has none to put
/// in: the base is not made, its staging sandbox is destroyed all the same,
/// and the provider waits out the failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_base_that_cannot_be_given_a_pill_node_is_put_aside_and_its_staging_sandbox_destroyed() {
    let s = setup_with("s3-warm-node-unsendable", |config| {
        config.sandbox_warm_staging = None;
        config.sandbox_node_bin = Some(config.data.parent().unwrap().join("pill-node-to-send"));
    })
    .await;
    tools_only(&s.here);
    let warm = s.hub.sandbox_links.warm().clone();
    assert_eq!(s.base_ready_once().await, None);
    wait_for("the base to fail", || warm.cooling(&s.provider.id)).await;
    wait_for("its staging sandbox to be destroyed", || lines(&s.here.join("destroyed")).len() == 1).await;
    assert!(lines(&s.here.join("saves")).is_empty(), "never saved");
    assert!(std::fs::read_dir(s.here.join("boxes")).unwrap().next().is_none(), "no staging sandbox left behind");
    wait_for("its note to go", || warm.staging_noted().is_empty()).await;
    assert_eq!(text(&s.here.join("exec-log")).matches("uname -s").count(), 1, "asked what it is, then nothing sent");
}

/// The provider's network fails while the hub's own staging installs the
/// harnesses: the hollow base is not saved, its staging sandbox is
/// destroyed, the provider waits out the failure, and the older base there
/// before is kept. Once the network is back, the base is made and the older
/// one is retired.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hollow_warm_base_is_not_saved_and_the_one_before_it_is_kept() {
    let s = setup_with("s3-warm-hollow", |config| {
        config.sandbox_warm_staging = None;
        config.sandbox_warm_backoff_ms = 1_500;
    })
    .await;
    tools_only(&s.here);
    let offline = s.here.join("offline");
    std::fs::write(&offline, "").unwrap();
    let version = pill_hub::config::VERSION;
    write_program(&s.here.join("bin").join("pill-node"), &format!("#!/bin/sh\ncase \"$1\" in\n--version) echo \"pill-node {version}\" ;;\ninstall-harness) [ ! -f '{}' ] || exit 124 ;;\nesac\nexit 0\n", offline.display()));
    // Named as hubs named them before staging was in the name, of an older
    // release: retired once this release's own is ready.
    let older = s.here.join("bases").join("pill-sandbox-base-v0-0-1");
    std::fs::create_dir_all(&older).unwrap();
    let warm = s.hub.sandbox_links.warm().clone();
    assert_eq!(s.base_ready_once().await, None);
    wait_for("the hollow base to be refused", || warm.cooling(&s.provider.id)).await;
    wait_for("its staging sandbox to be destroyed", || lines(&s.here.join("destroyed")).len() == 1 && warm.staging_noted().is_empty()).await;
    assert_eq!(text(&s.here.join("exec-log")).matches("ARGS sh -c").count(), 1 + 2 * 7, "readied, then each harness tried and cleaned up after");
    assert!(lines(&s.here.join("saves")).is_empty(), "never saved");
    assert!(older.is_dir() && !warm.retired_at(&s.provider.id), "the base before it is kept");

    std::fs::remove_file(&offline).unwrap();
    // Asked for until it has waited out the failure and is made.
    let mut ready = None;
    for _ in 0..6 {
        ready = s.base_ready().await;
        if ready.is_some() {
            break;
        }
    }
    assert_eq!(ready.as_deref(), Some(warm.base()));
    assert_eq!(lines(&s.here.join("saves")).len(), 1);
    wait_for("the older base to be retired", || !older.exists()).await;
}

/// A thread that already ran, given a fresh sandbox from the warm base whose
/// `pill-node` is too old to go on with it (here, even put in place anew):
/// let go, the base put aside, and the cold one let go too; none left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_base_too_old_to_go_on_with_a_thread_is_put_aside_and_nothing_left() {
    let mut s = setup_with("s3-warm-too-old", |config| {
        config.sandbox_node_bin = Some(config.data.parent().unwrap().join("pill-node-to-send"));
        config.sandbox_wake_ms = 4_000;
    })
    .await;
    tools_only(&s.here);
    node_program(&s.here.parent().unwrap().join("pill-node-to-send"), pill_hub::config::VERSION);
    let base = s.base_ready().await.expect("the base is made");
    let thread = s.thread("Ran before", None);
    let mut conn = s.made(&thread, EnsureOpts::default()).await;
    assert!(lines(&s.here.join("created-args")).last().unwrap().contains(&format!("--from {base}")));
    s.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let turn = conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    conn.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;
    conn.send(&NodeFrame::Entry(mark_piece(&thread, 2, ended(TurnOutcome::Completed)))).await;
    wait_for("the turn to end", || s.hub.transcripts.view(&thread).is_some_and(|v| !v.turn_open && v.last_seq >= 2)).await;

    // Its sandbox lost: the next one, from the base, cannot go on with it.
    let lost = s.hub.sandbox_links.binding(&thread).unwrap().sandbox_id;
    std::fs::remove_dir_all(s.here.join("boxes").join(&lost)).unwrap();
    drop(conn);
    let links = s.hub.sandbox_links.clone();
    wait_for("the lost link to be seen", || links.live(&thread).is_none()).await;
    let why = links.ensure_ready(&thread, std::slice::from_ref(&s.provider), EnsureOpts::default()).await.unwrap_err();
    assert!(why.contains("too old to go on") && why.contains("still so once upgraded in place"), "{why}");
    let made = lines(&s.here.join("created-args"));
    let (from, cold) = (&made[made.len() - 2], &made[made.len() - 1]);
    assert!(from.contains(&format!("--from {base}")) && !cold.contains("--from"), "{made:?}");
    assert!(links.warm().cooling(&s.provider.id), "the base put aside");
    assert!(std::fs::read_dir(s.here.join("boxes")).unwrap().next().is_none(), "none left");
    assert!(links.binding(&thread).is_none());
    assert_eq!(text(&s.here.join("exec-log")).matches("sha256sum -c").count(), 2, "an upgrade in place tried in each, once");
}

/// A thread's sandbox is never ordered to install a harness: not when its
/// link connects saying a harness of the workspace's is missing, and not
/// when it says so later. It installs what a turn needs as that turn
/// starts. A machine saying the same is still ordered to install it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandboxs_link_is_never_ordered_to_install_a_harness_and_a_machine_still_is() {
    use pill_proto::wire::HarnessState;
    let mut s = setup("s3-no-install-orders").await;
    let missing = Carries { harnesses: vec![HarnessState { name: "a-harness".into(), installed: false, version: None }], ..Carries::default() };
    std::fs::write(s.here.join("hello-carries.json"), serde_json::to_string(&missing).unwrap()).unwrap();
    let thread = s.thread("In a sandbox", None);
    let mut conn = s.made(&thread, EnsureOpts::default()).await;
    let link = s.hub.sandbox_links.binding(&thread).expect("bound").link;
    assert!(s.hub.nodes.outbox().is_sandbox_link(&link));

    // A machine that says it lacks the same harness is ordered to install it.
    let node_id: pill_proto::NodeId = IdGen::new().id(7);
    let key = "the-machines-own-key";
    s.member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let (mut machine, _) = StandIn::welcomed(&format!("ws://{}", s.hub.node_address()), node_id.as_str(), key).await;
    conn.send(&NodeFrame::Carries(missing.clone())).await;
    machine.send(&NodeFrame::Carries(missing.clone())).await;
    let order = machine.until("the machine's order to install", |f| if let HubFrame::Harness(order) = f { Some(order.clone()) } else { None }).await;
    assert_eq!(order.harness, "a-harness");

    // The sandbox's link, at its connect and at what it said it carries: none.
    let orders = conn.install_orders_within(Duration::from_secs(2)).await;
    assert!(orders.is_empty(), "a sandbox is never ordered to install a harness: {orders:?}");
    machine.close().await;
}

/// Regression (stale sandbox `pill-node`): a hub at release N whose
/// provider boots threads from a warm base made by N-1 (its `pill-node`,
/// and the image's, of N-1) never serves a turn on N-1. On a real
/// provider BOOTSTRAP catches the N-1 `pill-node` first (exit 2), before
/// any server starts. This stand-in only takes the bootstrap's secret and
/// never runs it, so here the N-1 server's hello is what is caught: refused
/// before its welcome (`SANDBOX_STALE`), the hub's release's put in its
/// place, and the thread's first link welcomed at N, its status saying so.
/// A base of an older release, as hubs named them before, is retired once
/// this release's is ready; a base no hub made is left alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_at_n_gets_a_sandbox_at_n_before_the_first_turn_from_a_base_made_by_n_minus_1() {
    let mut s = setup_with("stale-base", |config| {
        config.sandbox_node_bin = Some(config.data.parent().unwrap().join("pill-node-to-send"));
    })
    .await;
    tools_only(&s.here);
    let to_send = s.here.parent().unwrap().join("pill-node-to-send");
    node_program(&to_send, pill_hub::config::VERSION);
    let older = "0.0.1-redpill.1";
    // The image's own pill-node is N-1, and so is the base's: made by a hub
    // of N-1 under the name a hub of N boots from.
    node_program(&s.here.join("bin").join("pill-node"), older);
    let base = s.hub.sandbox_links.warm().base().to_owned();
    let kept = s.here.join("bases").join(&base).join(".pill/bin");
    std::fs::create_dir_all(&kept).unwrap();
    node_program(&kept.join("pill-node"), older);
    // Bases of an older release, as hubs named them before, and one some
    // other tool made.
    let legacy = s.here.join("bases").join("pill-sandbox-base-v0-0-1-redpill-1");
    std::fs::create_dir_all(&legacy).unwrap();
    let foreign = s.here.join("bases").join("someone-elses-base");
    std::fs::create_dir_all(&foreign).unwrap();
    assert_eq!(s.base_ready().await.as_deref(), Some(base.as_str()));

    let thread = s.thread("Stale base", None);
    let _conn = s.made(&thread, EnsureOpts::default()).await;
    let created = text(&s.here.join("created-args"));
    assert!(created.contains(&format!("--from {base}")), "booted from the base: {created}");
    // Its pill-node is the hub's now, and its link said so when welcomed.
    let sandbox = s.box_of(&thread);
    assert_eq!(std::fs::read(sandbox.join("home/.pill/bin/pill-node")).unwrap(), std::fs::read(&to_send).unwrap(), "the hub's release's is put in before the first turn");
    assert_eq!(node_version(&s.here, sandbox.file_name().unwrap().to_str().unwrap()), pill_hub::config::VERSION);
    let said = s.hub.sandbox_links.node_versions();
    assert_eq!(said["mismatched"], 0, "{said}");
    let link = said["links"].as_array().unwrap().iter().find(|l| l["thread"] == thread.to_string()).cloned().unwrap_or_else(|| panic!("{said}"));
    assert_eq!(link["version"], pill_hub::config::VERSION);
    assert_eq!(link["matches"], true);
    // The N-1 link was refused before its welcome: only the N one was
    // ever welcomed, so no turn could reach N-1.
    assert!(s.conns.try_recv().is_err(), "no other link was welcomed");
    assert_eq!(text(&s.here.join("exec-log")).matches("sha256sum -c").count(), 1, "the hub's put in once");

    // The older base the hub would never boot is retired; none other is.
    let retired = s.hub.sandbox_links.warm().retire_older_now(s.hub.sandbox_links.sandboxes(), &s.provider).await;
    assert!(!legacy.exists(), "an older release's base is retired: {retired:?}");
    assert!(foreign.exists(), "a base not made by a hub is left alone");
    assert!(s.here.join("bases").join(&base).exists(), "the hub's own base is kept");
}

/// R3: a provider's older bases whose listing failed once (the
/// retirement taken back out of `retired`) are retired at a later look at
/// the base cached as ready, not only after the hub restarts; once
/// retired, not listed for it again. (The retirement started as the base
/// is found ready reads the list that look just made, kept fresh a while,
/// so here its failing listing is driven past that, as a list no longer
/// fresh would be.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn older_bases_not_listed_once_are_retired_from_the_cached_ready_base() {
    let s = setup("s3-warm-retire-retry").await;
    let warm = s.hub.sandbox_links.warm().clone();
    let sandboxes = s.hub.sandbox_links.sandboxes();
    let bases = s.here.join("bases");
    let base = warm.base().to_owned();
    std::fs::create_dir_all(bases.join(&base)).unwrap();
    // Found ready: an older base retired as before, off the look's way.
    let first = bases.join("pill-sandbox-base-v0-0-1-redpill-1");
    std::fs::create_dir_all(&first).unwrap();
    assert_eq!(s.base_ready_once().await.as_deref(), Some(base.as_str()));
    wait_for("the first older base to be retired", || !first.exists()).await;
    assert!(warm.retired_at(&s.provider.id));

    // A retirement whose listing fails (the list no longer fresh, the
    // provider down a moment): taken back out of `retired`.
    sandboxes.warm_delete(&s.provider, "pill-sandbox-base-v0-0-0-none", false).await.unwrap();
    let lists = lines(&s.here.join("warm-lists")).len();
    std::fs::write(s.here.join("warm-list-fails-at"), format!("{}", lists + 1)).unwrap();
    assert!(warm.retire_older_now(sandboxes, &s.provider).await.is_empty());
    assert_eq!(lines(&s.here.join("warm-lists")).len(), lists + 1, "listed, and it failed");
    assert!(!warm.retired_at(&s.provider.id), "to be tried again");

    // An older base left meanwhile; the next look finds the base cached as
    // ready, and tries the retirement again.
    let second = bases.join("pill-sandbox-base-v0-0-2-redpill-1");
    std::fs::create_dir_all(&second).unwrap();
    assert_eq!(s.base_ready_once().await.as_deref(), Some(base.as_str()));
    wait_for("the older base to be retired from the cached look", || !second.exists()).await;
    assert!(warm.retired_at(&s.provider.id));
    assert!(bases.join(&base).exists(), "the hub's own base is kept");
    let lists = lines(&s.here.join("warm-lists")).len();
    assert_eq!(s.base_ready_once().await.as_deref(), Some(base.as_str()));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(lines(&s.here.join("warm-lists")).len(), lists, "once retired, not listed again");
}

/// `places.targets` as `thread` reads it.
async fn targets_as(hub: &Hub, thread: &ThreadId) -> serde_json::Value {
    let actor = pill_proto::Actor::Thread { thread: thread.clone() };
    targets_by(hub, &actor).await
}

/// `places.targets` as `actor` reads it.
async fn targets_by(hub: &Hub, actor: &pill_proto::Actor) -> serde_json::Value {
    pill_hub::targets::read(&hub.record, Some(hub.places.as_ref()), actor, json!({})).await.unwrap()
}

/// What `places.targets` tells a thread of sandboxes' servers is its own
/// link's alone: another thread's link, kept on an older server for the
/// turn open on it, is never named to it, nor counted in what it is told is
/// mismatched. The member sees every link.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_is_told_only_its_own_sandboxs_server_release() {
    let mut s = setup("s3-node-versions-scope").await;
    let mine = s.thread("Mine", None);
    let _mine_conn = s.made(&mine, EnsureOpts::default()).await;
    let other = s.thread("Another's", None);
    let mut other_conn = s.made(&other, EnsureOpts::default()).await;

    // The other thread's turn is open when its link drops, and its sandbox
    // now runs an older server: dialled again for the open turn and kept,
    // mismatched.
    s.member.done("thread.send", json!({ "thread": other, "text": "Go" }));
    let turn = other_conn.until("the turn", |f| if let HubFrame::StartTurn(t) = f { Some(t.clone()) } else { None }).await;
    other_conn.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    other_conn.send(&NodeFrame::Entry(mark_piece(&other, 1, started()))).await;
    wait_for("its turn to be open", || s.hub.transcripts.view(&other).is_some_and(|v| v.turn_open)).await;
    let bin = s.box_of(&other).join("home/.pill/bin");
    std::fs::create_dir_all(&bin).unwrap();
    node_program(&bin.join("pill-node"), "0.0.1-redpill.1");
    drop(other_conn);
    let _other_again = tokio::time::timeout(WITHIN, s.conns.recv()).await.expect("dialled again for its open turn").expect("served");
    // Its version is noted once the hub has welcomed it, just after the
    // server is handed here.
    wait_for("the older link to be noted", || s.hub.sandbox_links.node_versions()["mismatched"] == 1).await;
    let all = s.hub.sandbox_links.node_versions();
    assert_eq!(all["mismatched"], 1, "{all}");

    let told = targets_as(&s.hub, &mine).await;
    let text = told.to_string();
    assert!(!text.contains(other.as_str()), "another thread's id is never told: {}", told["sandbox_node"]);
    assert!(!text.contains("sandbox_node_mismatch"), "nor its mismatch: {}", told["sandbox_node"]);
    assert_eq!(told["sandbox_node"]["mismatched"], 0, "{}", told["sandbox_node"]);
    let links = told["sandbox_node"]["links"].as_array().unwrap();
    assert_eq!(links.len(), 1, "{links:?}");
    assert_eq!(links[0]["thread"], mine.to_string());

    // The other thread is told of its own, mismatched.
    let theirs = targets_as(&s.hub, &other).await;
    assert!(!theirs.to_string().contains(mine.as_str()), "{}", theirs["sandbox_node"]);
    assert_eq!(theirs["sandbox_node"]["mismatched"], 1, "{}", theirs["sandbox_node"]);
    assert_eq!(theirs["sandbox_node"]["links"][0]["matches"], false);

    // The member sees both.
    let read = s.member.get("read", json!({ "name": "places.targets", "args": {} }));
    assert_eq!(read["sandbox_node"]["mismatched"], 1, "{}", read["sandbox_node"]);
    assert_eq!(read["sandbox_node"]["links"].as_array().unwrap().len(), 2, "{}", read["sandbox_node"]);

    // R5: a routine's run, or an outside caller, whose grants reach
    // `places.targets`, is told of no sandbox's link: no thread's id, no
    // mismatch; the hub's release still said.
    let mut ids = IdGen::new();
    for actor in [pill_proto::Actor::Routine { routine: ids.id(now_ms()) }, pill_proto::Actor::Outside { name: "an-outside-tool".into() }] {
        let told = targets_by(&s.hub, &actor).await;
        let text = told.to_string();
        assert!(!text.contains(mine.as_str()) && !text.contains(other.as_str()), "{actor:?} is told no thread's id: {}", told["sandbox_node"]);
        assert!(!text.contains("sandbox_node_mismatch"), "{actor:?}: {}", told["sandbox_node"]);
        assert_eq!(told["sandbox_node"]["mismatched"], 0, "{actor:?}: {}", told["sandbox_node"]);
        assert!(told["sandbox_node"]["links"].as_array().unwrap().is_empty(), "{actor:?}: {}", told["sandbox_node"]);
        assert_eq!(told["sandbox_node"]["hub_release"], read["sandbox_node"]["hub_release"]);
    }
    // The hub itself, as its status does, sees both.
    let hub_view = targets_by(&s.hub, &pill_proto::Actor::Hub).await;
    assert_eq!(hub_view["sandbox_node"]["links"].as_array().unwrap().len(), 2, "{}", hub_view["sandbox_node"]);
}

/// A tool call `n` of `thread` over its sandbox's connection, and its answer.
async fn tool_call(conn: &mut Conn, thread: &ThreadId, n: u32, tool: &str, args: serde_json::Value) -> pill_proto::wire::ToolResult {
    let id = format!("kept-{n}");
    conn.send(&NodeFrame::ToolCall(ToolCallFrame { call: id.clone(), thread: thread.clone(), tool: tool.into(), arguments: args, at: now_ms() })).await;
    conn.until("the tool's answer", |f| if let HubFrame::ToolResult(r) = f { (r.call == id).then(|| r.clone()) } else { None }).await
}

/// P2-4: a sandbox a job kept, through the hub. The job records which
/// sandbox it keeps (made isolated, with the time to live it asked); the
/// member previews it through the provider's private address; its owner's
/// thread previews and destroys it by tool, another thread is told it is
/// not there, and a thread's own cloud sandbox is never destroyed so. The
/// provider is asked to destroy it every time (again harmlessly), the
/// record says it is destroyed, and it is never previewed again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_a_job_kept_is_previewed_and_destroyed_by_its_owner_alone() {
    let mut s = setup("s3-kept-job").await;
    let owner = s.thread("Keeps a sandbox", None);
    let mut owner_conn = s.made(&owner, EnsureOpts::default()).await;
    let other = s.thread("Another", None);
    let mut other_conn = s.made(&other, EnsureOpts::default()).await;
    let thread_box = s.hub.sandbox_links.binding(&owner).unwrap().sandbox_id;

    let job = pill_proto::JobId::parse(&s.member.created("job.start", json!({ "thread": owner, "command": "true", "sandbox": { "provider": s.provider.id, "keep": true, "ttl_s": 7200, "upload": false } }))).unwrap();
    let mut row = None;
    for _ in 0..400 {
        let of = job.clone();
        let now = s.hub.record.read(move |store| store.find::<pill_proto::Job>(of.as_str())).await.unwrap().unwrap();
        if now.state.ended() {
            row = Some(now);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let row = row.expect("the job ended");
    assert_eq!(row.state, pill_proto::JobState::Done, "{row:?}");
    let kept = row.sandbox_id.clone().expect("the record says which sandbox the job keeps");
    assert_ne!(kept, thread_box);
    let made = lines(&s.here.join("created-args"));
    assert!(made.iter().any(|args| args.contains("--isolated") && args.contains("--ttl 7200")), "{made:?}");
    // Other sandboxes come and go beside it (a warm base's staging one):
    // what is destroyed is told apart by its id.
    let destroyed_of = |id: &str| lines(&s.here.join("destroyed")).iter().filter(|l| *l == id).count();
    assert_eq!(destroyed_of(&kept), 0, "kept, never destroyed for its job");

    // The member previews it, through the provider's private address.
    let link = s.member.get("read", json!({ "name": "sandbox.preview", "args": { "port": 3000, "sandbox": kept } }));
    assert!(link["url"].as_str().unwrap().contains(&format!("_token=tok-{kept}")), "{link}");
    assert_eq!(link["public"], false);
    assert!(lines(&s.here.join("endpoints")).contains(&format!("{kept} 3000 false")));

    // Its owner's thread previews it; another thread is told nothing of it.
    let seen = tool_call(&mut owner_conn, &owner, 1, "sandbox_preview", json!({ "port": 3001, "sandbox": kept })).await;
    assert!(seen.error.is_none(), "{seen:?}");
    // It works no longer than its sandbox, which ends before the link's own time.
    let link: serde_json::Value = serde_json::from_str(&seen.content).unwrap();
    assert_eq!((link["expires_at"].as_i64(), &link["lifetime"], &link["revocable"]), (row.sandbox_expires_at(), &json!("ttl"), &json!(true)), "{link}");
    // Its links are ended by whoever may open them.
    let ended = tool_call(&mut owner_conn, &owner, 6, "sandbox_preview_revoke", json!({ "port": 3001, "sandbox": kept })).await;
    let ended: serde_json::Value = serde_json::from_str(&ended.content).unwrap_or_else(|_| panic!("{ended:?}"));
    assert_eq!(ended, json!({ "port": 3001, "public": false, "sandbox": kept, "job": job, "revoked": true, "was_open": true }));
    let ended = s.member.get("read", json!({ "name": "sandbox.preview_revoke", "args": { "port": 3000, "sandbox": kept } }));
    assert_eq!(ended["was_open"], true, "{ended}");
    assert_eq!(lines(&s.here.join("revokes")), [format!("{kept} --port 3001"), format!("{kept} --port 3000")]);
    let refused = s.member.try_get("read", json!({ "name": "sandbox.preview_revoke", "args": { "port": 0, "sandbox": kept } })).unwrap_err();
    assert!(refused.to_string().contains("1 to 65535"), "{refused}");
    for (n, tool) in [(2, "sandbox_preview"), (3, "sandbox_destroy"), (7, "sandbox_preview_revoke")] {
        let refused = tool_call(&mut other_conn, &other, n, tool, json!({ "port": 3001, "sandbox": kept })).await;
        assert!(refused.error.as_deref().unwrap_or_default().contains(&format!("no sandbox a job of yours kept is `{kept}`")), "{tool}: {refused:?}");
    }
    // A thread's own cloud sandbox is no job's to destroy.
    let refused = tool_call(&mut owner_conn, &owner, 4, "sandbox_destroy", json!({ "sandbox": thread_box })).await;
    assert!(refused.error.is_some(), "{refused:?}");
    assert_eq!((destroyed_of(&thread_box), destroyed_of(&kept)), (0, 0));

    // Its owner destroys it: the provider is asked, the record says so.
    let gone = tool_call(&mut owner_conn, &owner, 5, "sandbox_destroy", json!({ "sandbox": kept })).await;
    assert!(gone.error.is_none(), "{gone:?}");
    assert_eq!(destroyed_of(&kept), 1);
    let of = job.clone();
    let row = s.hub.record.read(move |store| store.find::<pill_proto::Job>(of.as_str())).await.unwrap().unwrap();
    assert!(row.sandbox_destroyed && row.state == pill_proto::JobState::Done, "{row:?}");
    // Again, by the member: the provider asked again, harmlessly.
    let again = s.member.get("read", json!({ "name": "sandbox.destroy", "args": { "sandbox": kept } }));
    assert_eq!(again["destroyed"], true, "{again}");
    assert_eq!(destroyed_of(&kept), 2);
    // Destroyed: never previewed again.
    let refused = s.member.try_get("read", json!({ "name": "sandbox.preview", "args": { "port": 3000, "sandbox": kept } })).unwrap_err();
    assert!(refused.to_string().contains("was destroyed"), "{refused}");
    let refused = s.member.try_get("read", json!({ "name": "sandbox.preview_revoke", "args": { "port": 3000, "sandbox": kept } })).unwrap_err();
    assert!(refused.to_string().contains("was destroyed"), "{refused}");
}

/// A provider that gives a job a sandbox of a thread's own id: the job is
/// said to keep it, and still no link into it is revoked by naming the
/// `sandbox`, by anyone, whatever the port. That way knows nothing of the
/// port the hub runs the thread over; naming the `thread` does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_own_sandbox_is_never_revoked_as_one_a_job_kept() {
    let mut s = setup("s3-revoke-bound").await;
    let owner = s.thread("Runs in it", None);
    let mut conn = s.made(&owner, EnsureOpts::default()).await;
    let thread_box = s.hub.sandbox_links.binding(&owner).unwrap().sandbox_id;
    std::fs::write(s.here.join("create-as"), &thread_box).unwrap();
    let job = pill_proto::JobId::parse(&s.member.created("job.start", json!({ "thread": owner, "command": "true", "sandbox": { "provider": s.provider.id, "keep": true, "ttl_s": 7201, "upload": false } }))).unwrap();
    let row = job_when(&s, &job, "the job's end", |row| row.state.ended()).await;
    assert_eq!((row.sandbox_id.as_deref(), row.sandbox_destroyed), (Some(thread_box.as_str()), false), "the premise: {row:?}");
    assert_eq!(s.hub.sandbox_links.bound_thread(&s.provider.id, &thread_box), Some(owner.clone()), "the premise");

    let own = s.hub.config.sandbox_port;
    for (n, port) in [(1, own), (2, 3000)] {
        let refused = tool_call(&mut conn, &owner, n, "sandbox_preview_revoke", json!({ "port": port, "sandbox": thread_box })).await;
        assert!(refused.error.as_deref().unwrap_or_default().contains("is a thread's own cloud sandbox: name its `thread`"), "{port}: {refused:?}");
        let refused = s.member.try_get("read", json!({ "name": "sandbox.preview_revoke", "args": { "port": port, "sandbox": thread_box } })).unwrap_err();
        assert!(refused.to_string().contains("is a thread's own cloud sandbox"), "{port}: {refused}");
    }
    assert!(!s.here.join("revokes").exists(), "the provider was never asked");
    let done = tool_call(&mut conn, &owner, 3, "sandbox_preview_revoke", json!({ "port": 3000 })).await;
    assert!(done.error.is_none(), "by its thread: {done:?}");
}

/// The job `job` once `done` says of it, as the record has it.
async fn job_when(s: &S3, job: &pill_proto::JobId, what: &str, done: impl Fn(&pill_proto::Job) -> bool) -> pill_proto::Job {
    let until = tokio::time::Instant::now() + WITHIN;
    loop {
        let of = job.clone();
        let row = s.hub.record.read(move |store| store.find::<pill_proto::Job>(of.as_str())).await.unwrap().unwrap();
        if done(&row) {
            return row;
        }
        assert!(tokio::time::Instant::now() < until, "waited for {what}: {row:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A sandbox a job kept is never destroyed from under a job in it, through
/// the hub's own `sandbox.destroy`: refused while a job runs in it, for the
/// member and its owner's thread alike, naming the job, its provider never
/// asked; destroyed once that job ended. Its provider refusing to destroy
/// it leaves it to be run in again at once. While its provider destroys it
/// (marked `hub.sandbox_destroying` before it is asked), no job starts in
/// it, nor does a second destroy; and once destroyed, no job ever does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_sandbox_is_never_destroyed_from_under_a_job_through_the_hub() {
    let mut s = setup("s3-kept-guard").await;
    let owner = s.thread("Keeps a sandbox", None);
    let mut owner_conn = s.made(&owner, EnsureOpts::default()).await;
    let keeper = pill_proto::JobId::parse(&s.member.created("job.start", json!({ "thread": owner, "command": "true", "sandbox": { "provider": s.provider.id, "keep": true, "ttl_s": 7200, "upload": false } }))).unwrap();
    let row = job_when(&s, &keeper, "the keeping job's end", |row| row.state.ended()).await;
    assert_eq!(row.state, pill_proto::JobState::Done, "{row:?}");
    let kept = row.sandbox_id.clone().expect("the record says which sandbox the job keeps");
    let destroyed_of = |s: &S3, id: &str| lines(&s.here.join("destroyed")).iter().filter(|l| *l == id).count();
    let destroy = |s: &mut S3| s.member.try_get("read", json!({ "name": "sandbox.destroy", "args": { "sandbox": kept } }));

    // A job runs in it: refused, by the member and its owner's thread.
    let busy = pill_proto::JobId::parse(&s.member.created("job.start", json!({ "thread": owner, "command": "sleep 15", "sandbox": { "sandbox": kept, "upload": false } }))).unwrap();
    job_when(&s, &busy, "the job in it running", |row| row.state == pill_proto::JobState::Running).await;
    let refused = destroy(&mut s).expect_err("refused while a job runs in it").to_string();
    assert!(refused.contains(&format!("`{kept}` is in use")) && refused.contains(busy.as_str()) && refused.contains("job_stop"), "{refused}");
    let refused = tool_call(&mut owner_conn, &owner, 1, "sandbox_destroy", json!({ "sandbox": kept })).await;
    assert!(refused.error.as_deref().unwrap_or_default().contains(busy.as_str()), "{refused:?}");
    assert_eq!(destroyed_of(&s, &kept), 0, "its provider never asked");
    assert_eq!(job_when(&s, &keeper, "the keeper", |_| true).await.sandbox_destroying, None, "never marked");
    s.member.done("job.stop", json!({ "job": busy }));
    job_when(&s, &busy, "the stopped job's end", |row| row.state.ended()).await;

    // Its provider refuses: the mark is cleared, and it is run in again.
    std::fs::write(s.here.join("destroy-fails"), "").unwrap();
    let refused = destroy(&mut s).expect_err("its provider refused").to_string();
    assert!(refused.contains(&format!("could not destroy `{kept}`")), "{refused}");
    let row = job_when(&s, &keeper, "the keeper", |_| true).await;
    assert!(row.sandbox_destroying.is_none() && !row.sandbox_destroyed, "{row:?}");
    std::fs::remove_file(s.here.join("destroy-fails")).unwrap();
    let again = pill_proto::JobId::parse(&s.member.created("job.start", json!({ "thread": owner, "command": "true", "sandbox": { "sandbox": kept, "upload": false } }))).unwrap();
    job_when(&s, &again, "the job run in it again", |row| row.state.ended()).await;

    // While its provider destroys it, no job starts in it.
    std::fs::write(s.here.join("destroy-slow"), "5").unwrap();
    let call = "kept-destroying".to_owned();
    owner_conn.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: owner.clone(), tool: "sandbox_destroy".into(), arguments: json!({ "sandbox": kept }), at: now_ms() })).await;
    job_when(&s, &keeper, "the sandbox marked being destroyed", |row| row.sandbox_destroying.is_some()).await;
    let refused = s.member.cmd("job.start", json!({ "thread": owner, "command": "true", "sandbox": { "sandbox": kept, "upload": false } })).expect_err("never started in a sandbox being destroyed");
    assert!(refused.to_string().contains(&format!("`{kept}` is being destroyed")), "{refused}");
    // Nor is it destroyed twice at once.
    let refused = destroy(&mut s).expect_err("one destroy at a time").to_string();
    assert!(refused.contains("being destroyed already"), "{refused}");
    let gone = owner_conn.until("the destroy's answer", |f| if let HubFrame::ToolResult(r) = f { (r.call == call).then(|| r.clone()) } else { None }).await;
    assert!(gone.error.is_none(), "{gone:?}");
    assert_eq!(destroyed_of(&s, &kept), 1);
    let row = job_when(&s, &keeper, "the keeper", |_| true).await;
    assert!(row.sandbox_destroyed && row.sandbox_destroying.is_none(), "{row:?}");
    let refused = s.member.cmd("job.start", json!({ "thread": owner, "command": "true", "sandbox": { "sandbox": kept, "upload": false } })).expect_err("never run in once destroyed");
    assert!(refused.to_string().contains("already destroyed"), "{refused}");
}

/// The stand-in provider on v1.7 of the plugin API: [`PLUGIN`] beside it (as
/// `pill-sandbox-inner`, which it asks what it does not do itself), staying
/// running as a daemon, that unpacks archives and gives a sandbox's address as
/// it is made; it keeps no warm bases. Each daemon started is noted in
/// `started` (its pid), each request to it in `asked`, each command run by
/// itself in `cli`, and each archive's folder in `tars`. The server's bootstrap
/// is refused, as a real one is, where the sandbox has no `pill-node`.
/// Beside it, `endpoint-fails`: no address is given as a sandbox is made,
/// saying why; `tar-says`: each archive is refused with the code it holds.
const PLUGIN_V17: &str = r##"#!/usr/bin/env python3
import base64, json, os, subprocess, sys, threading
here = os.path.dirname(os.path.abspath(__file__))
at = lambda *name: os.path.join(here, *name)
def read(name):
    with open(at(name)) as f: return f.read().strip()
def note(name, text):
    with open(at(name), "a") as f: f.write(str(text) + "\n")
def inner(args, stdin=b""): return subprocess.run([at("pill-sandbox-inner")] + args, input=stdin, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
def failed(code, message): return {"error": {"code": code, "message": message}}
def said(args):
    out = inner(args)
    return json.loads(out.stdout.decode().strip().splitlines()[-1])
def describe():
    out = said(["describe"])
    del out["fields"]["warm_bases"]
    out["create"].append("endpoint_port")
    out["capabilities"].update(daemon=True, upload_tar=True)
    return out
def execute(id, command, stdin):
    if any('cat > "$d/sandbox-secret"' in part for part in command) and not os.path.exists(at("boxes", id, "home/.pill/bin/pill-node")):
        return 127, b"", b"pill-node is not installed in this sandbox\n"
    out = inner(["exec", "--", id] + command, stdin)
    return out.returncode, out.stdout, out.stderr
def do(method, p):
    if method == "ping": return {}
    if method == "create":
        port = p.pop("endpoint_port", None)
        args = []
        for name, value in p.items(): args += ["--" + name.replace("_", "-")] + ([] if value is True else [str(value)])
        out = said(["create"] + args)
        if "error" in out: return out
        out["state"] = "running"
        if port and os.path.exists(at("endpoint-fails")): out["endpoint_error"] = {"code": "network", "message": "it could not be opened"}
        elif port: out["endpoint"] = {"url": "http://127.0.0.1:%s/?_token=tok-%s" % (read("port"), out["id"]), "port": port, "public": False}
        return out
    if method == "upload_tar":
        note("tars", p["dest"])
        if os.path.exists(at("tar-says")): return failed(read("tar-says"), "not this one")
        os.makedirs(p["dest"], exist_ok=True)
        subprocess.run(["tar", "-xzof" if p["compression"] == "gzip" else "-xof", p["source_path"], "-C", p["dest"]], check=True)
        return {"bytes_uploaded": os.path.getsize(p["source_path"]), "extract_ms": 1}
    if method in ("status", "stop", "resume", "destroy"): return said([method, "--", p["sandbox_id"]])
    if method == "endpoint": return said(["endpoint", "--", p["sandbox_id"], "--port", str(p["port"])])
    if method in ("list", "count"): return said([method])
    return failed("unsupported", "no")
def answer(asked, lock):
    p = asked["params"]
    if asked["method"] == "exec":
        code, out, err = execute(p["sandbox_id"], p["command"], base64.b64decode(p.get("stdin_b64", "")))
        frame = {"ok": True, "result": {"exit_code": code, "stdout_b64": base64.b64encode(out).decode(), "stderr_b64": base64.b64encode(err).decode()}}
    else:
        out = do(asked["method"], p)
        frame = {"ok": False, "error": out["error"]} if "error" in out else {"ok": True, "result": out}
    with lock:
        sys.stdout.write(json.dumps(dict(frame, id=asked["id"])) + "\n"); sys.stdout.flush()
args = sys.argv[1:]
if args == ["describe"]: print(json.dumps(describe())); sys.exit(0)
if args == ["daemon"]:
    note("started", os.getpid())
    print(json.dumps({"ready": True, "api": 1, "protocol": "1.7"})); sys.stdout.flush()
    lock = threading.Lock()
    for line in sys.stdin:
        asked = json.loads(line)
        if asked["method"] == "cancel": continue
        note("asked", asked["method"])
        threading.Thread(target=answer, args=(asked, lock), daemon=True).start()
    os._exit(0)
note("cli", args[0])
if args[0] == "exec":
    code, out, err = execute(args[2], args[3:], sys.stdin.buffer.read())
    sys.stdout.buffer.write(out); sys.stderr.buffer.write(err); sys.exit(code)
out = inner(args); sys.stdout.buffer.write(out.stdout); sys.exit(out.returncode)
"##;

/// A hub whose provider is [`PLUGIN_V17`], a `pill-node` to put in its
/// sandboxes, and a project with one repository, reached with `key`: with its
/// program and the project.
async fn setup_v17(name: &str, key: &str) -> (S3, PathBuf, String) {
    let mut s = setup_with(name, |config| {
        let beside = config.data.parent().unwrap().to_path_buf();
        let program = beside.join("plugin").join("pill-sandbox-mock");
        std::fs::rename(&program, program.with_file_name("pill-sandbox-inner")).unwrap();
        write_program(&program, PLUGIN_V17);
        node_program(&beside.join("pill-node-to-send"), pill_hub::config::VERSION);
        config.sandbox_node_bin = Some(beside.join("pill-node-to-send"));
    })
    .await;
    s.real_git();
    s.commit("site", "one\n");
    s.hub.keys.put_secret("git:repo-key", key, now_ms()).unwrap();
    let account = s.member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:repo-key" } }));
    let project = s.member.created("project.create", json!({ "name": "Site" }));
    s.member.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let to_send = s.here.parent().unwrap().join("pill-node-to-send");
    (s, to_send, project)
}

/// What a sandbox made through [`PLUGIN_V17`] is to have, however it came
/// there: the hub's `pill-node`, and the project's repository at its `HEAD`;
/// and nothing left of how they were sent, nor of `key`.
fn has_all(s: &S3, to_send: &Path, workspace: &Path, key: &str, case: &str) {
    let home = workspace.parent().unwrap();
    assert_eq!(std::fs::read(home.join(".pill/bin/pill-node")).unwrap(), std::fs::read(to_send).unwrap(), "{case}");
    assert_eq!(git(workspace, &["rev-parse", "HEAD"]), git(&s.here.join("repos").join("site"), &["rev-parse", "HEAD"]), "{case}");
    assert_eq!(git(workspace, &["status", "--short", "--branch"]), "## main...origin/main", "{case}");
    let mut bin: Vec<String> = std::fs::read_dir(home.join(".pill/bin")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    bin.sort();
    assert_eq!(bin, [".pill-node.sent", "pill-node"], "{case}");
    assert!(files_under(&home.join(".pill/seed")).is_empty(), "{case}");
    for (path, bytes) in files_under(home) {
        assert!(!String::from_utf8_lossy(&bytes).contains(key), "{case}: {}", path.display());
    }
}

/// On v1.7, a thread's sandbox is dialled at the address its `create` gave,
/// with none asked for after; its `pill-node` and its project's repository each
/// go there in one call, and nothing in pieces over `exec`; all of it is asked
/// of one daemon, which is ended as the provider is removed.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_v17_plugins_sandbox_is_given_all_it_needs_in_whole_calls() {
    let key = "ghp_s3cretKeyNeverSent";
    let (mut s, to_send, project) = setup_v17("s3-v17", key).await;
    let (timing, _, workspace) = s.worked(Some(&project), false).await;
    has_all(&s, &to_send, &workspace, key, "whole");
    assert_eq!((lines(&s.here.join("endpoints")), timing.endpoint_ms), (Vec::<String>::new(), 0), "its address came as it was made");
    let asked = lines(&s.here.join("asked"));
    assert!(!asked.iter().any(|method| method == "endpoint" || method == "status"), "{asked:?}");
    assert_eq!(asked.iter().filter(|method| *method == "upload_tar").count(), 2, "{asked:?}");
    let pill = workspace.parent().unwrap().join(".pill").display().to_string();
    let mut tars = lines(&s.here.join("tars"));
    tars.sort();
    assert!(tars.len() == 2 && tars[0].starts_with(&format!("{pill}/bin/.pill-node.tar.")) && tars[1].starts_with(&format!("{pill}/seed/repo-0-")), "{tars:?}");
    assert!(!text(&s.here.join("exec-log")).contains("base64 -d"), "nothing over `exec` in pieces");
    let started = lines(&s.here.join("started"));
    assert_eq!((started.len(), lines(&s.here.join("cli"))), (1, Vec::<String>::new()), "one daemon, asked everything");

    // Removed, its sandboxes are destroyed and its daemon ended at once.
    let runs = |pid: &str| std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with(['Z', 'X']));
    assert!(runs(&started[0]));
    s.member.done("sandbox_provider.remove", json!({ "provider": s.provider.id }));
    wait_for("its daemon to end", || !runs(&started[0])).await;
    assert_eq!(lines(&s.here.join("destroyed")).len(), 1);
    assert_eq!(lines(&s.here.join("started")).len(), 1, "none started again");
}

/// Where an archive is refused, or the way to unpack it fails, the same goes in
/// pieces over `exec`, once each was tried whole; and where a sandbox's address
/// could not be given as it was made, it is asked for after, and the sandbox
/// kept.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_v17_plugin_refuses_is_done_as_before_it() {
    let key = "ghp_s3cretKeyNeverSent";
    let (mut s, to_send, project) = setup_v17("s3-v17-refused", key).await;
    for (n, says) in ["unsafe_archive", "unsupported", "network"].into_iter().enumerate() {
        for name in ["exec-log", "tars"] {
            let _ = std::fs::remove_file(s.here.join(name));
        }
        std::fs::write(s.here.join("tar-says"), says).unwrap();
        let (_, _, workspace) = s.worked(Some(&project), false).await;
        has_all(&s, &to_send, &workspace, key, says);
        assert_eq!(lines(&s.here.join("tars")).len(), 2, "{says}: each tried whole once");
        assert_eq!(text(&s.here.join("exec-log")).matches("base64 -d >").count(), 2, "{says}: then each in its one piece");
        assert!(lines(&s.here.join("endpoints")).is_empty(), "{says}");
        assert_eq!(lines(&s.here.join("created-ids")).len(), n + 1, "{says}: none made again for it");
    }

    std::fs::remove_file(s.here.join("tar-says")).unwrap();
    std::fs::write(s.here.join("endpoint-fails"), "").unwrap();
    let (_, _, workspace) = s.worked(Some(&project), false).await;
    has_all(&s, &to_send, &workspace, key, "endpoint");
    assert_eq!((lines(&s.here.join("endpoints")).len(), lines(&s.here.join("created-ids")).len()), (1, 4), "asked for once, of the one made");
    assert!(lines(&s.here.join("destroyed")).is_empty());
}
