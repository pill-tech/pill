//! Cloud sandboxes follow the fleet's `pill-node` release past a lagging
//! hub (`fleet::sandbox_node_target`): a hub on release N whose machines
//! passed on N+1 gives its sandboxes N+1, fetched from its signed release
//! mirror, never the hub's own; where N+1 cannot be had, or does not run in
//! the sandbox (`FINISH`'s exit 5), the hub's own N goes in instead, once,
//! and the link on it is never taken for stale again (no upgrade loop). A
//! warm base is made of the release followed, with that release's
//! `pill-node`.
//!
//! Its own test binary: the hub takes where it looks for releases from its
//! environment (`PILL_RELEASE_URL`), set once for this process to one
//! mirror every test here shares. No `config.sandbox_node_bin` anywhere:
//! that would pin every sandbox to the hub's own release.
//!
//! The `pill-node`s are real Linux programs of this machine (built here
//! with `cc`), as a release's `pill-node` must be one to be sent: each says
//! its version, or (N+2) fails its `--version` as a build that needs a
//! newer glibc would.
//!
//! Run with `cargo test -p pill-hub --test sandbox_node_follows_fleet`.
//!
//! Unix only: its stand-in programs are `/bin/sh` scripts.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::sandbox_links::EnsureOpts;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{Carries, Hello, HubFrame, NodeFrame, WIRE_VERSION};
use pill_proto::{IdGen, SandboxProvider, ThreadId, Workspace, WORKSPACE_KEY};
use pill_release::{Artifact, Manifest, ProtocolRange};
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
/// noted beside it (`created-args`, `destroyed`, `endpoints`, `saves`).
/// Beside it, `from-fails`: `create --from` fails with `not_found`;
/// `from-capacity`: with `capacity_exhausted`; `from-breaks`: a sandbox
/// made `--from` never runs; `destroy-fails`: `destroy` fails;
/// `warm-list-fails-at`: the `warm list` of that number (counted in
/// `warm-lists`) fails with `unavailable`;
/// `tools-only`: `exec`'s `PATH` is this folder's `bin` and `tools` alone
/// ([`tools_only`]).
const PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root" "$here/bases"
c="$1"; shift
gone() { echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; }
case "$c" in
describe)
  echo '{"api":1,"name":"Mock","create":["project","ttl","from","inbound","isolated"],"fields":{"live_sandboxes":true,"stop_action":true,"warm_bases":true},"capabilities":{"endpoint":true,"resume":true}}' ;;
create)
  echo "$*" >> "$here/created-args"
  from=""; prev=""; for a in "$@"; do [ "$prev" = "--from" ] && from="$a"; prev="$a"; done
  if [ -n "$from" ]; then
    [ -f "$here/from-capacity" ] && { echo '{"error":{"code":"capacity_exhausted","message":"no room"}}'; exit 1; }
    if [ -f "$here/from-fails" ] || [ ! -d "$here/bases/$from" ]; then echo '{"error":{"code":"not_found","message":"no such base"}}'; exit 1; fi
  fi
  n="sb-$$-$(od -An -N4 -tu4 /dev/urandom | tr -d ' ')"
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
  echo "{\"url\":\"http://127.0.0.1:$(cat "$here/port")/?_token=tok-$id\",\"port\":$port,\"public\":$pub}" ;;
exec) shift; id="$1"; shift; [ -d "$root/$id" ] || exit 1
  input="$(mktemp)"; cat > "$input"
  { echo "ARGS $*"; cat "$input"; echo; } >> "$here/exec-log"
  case "$*" in *'cat > "$d/sandbox-secret"'*) cp "$input" "$root/$id/secret"; rm -f "$input"; exit 0 ;; esac
  if [ -f "$here/tools-only" ]; then p="$here/bin:$here/tools"; else p="$here/bin:$PATH"; fi
  cd "$root/$id/work" && HOME="$root/$id/home" TMPDIR="$root/$id/tmp" PILL_SANDBOX_NO_LINK=1 PATH="$p" "$@" < "$input"
  rc=$?; rm -f "$input"; exit $rc ;;
stop) shift; id="$1"; [ -d "$root/$id" ] || gone; echo stopped > "$root/$id/state"; echo "{\"id\":\"$id\",\"state\":\"stopped\"}" ;;
resume) shift; id="$1"; [ -d "$root/$id" ] || gone; echo running > "$root/$id/state"; echo "{\"id\":\"$id\",\"state\":\"running\"}" ;;
destroy) shift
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
    rm -rf "$here/bases/$name"; echo "{\"name\":\"$name\",\"deleted\":true}" ;;
  esac ;;
list) echo '{"sandboxes":[],"next":null}' ;;
count) echo '{"active":0}' ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;


fn write_program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}


/// One connection the hub made to the stand-in sandbox server, kept open.
struct Conn {
    _socket: WebSocketStream<TcpStream>,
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
                            let _ = tx.send(Conn { _socket: socket });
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


/// The releases every test here sees: the hub's own (N), the one its
/// machines took (N+1), one that does not run in a sandbox (N+2), and one
/// published with no archive to fetch (N+3).
struct Releases {
    own: String,
    next: String,
    broken: String,
    unfetchable: String,
    /// Each one's `pill-node`, as built.
    bins: std::collections::HashMap<String, Vec<u8>>,
}

static MIRROR: OnceLock<Option<Releases>> = OnceLock::new();

/// The channel a release is published on, by its version alone.
fn channel_of(version: &str) -> &'static str {
    if version.contains("-redpill.") {
        "redpill"
    } else {
        "stable"
    }
}

/// A Linux program of this machine that says `pill-node <version>` to
/// `--version` (or, `broken`, fails it as a build for a newer glibc does)
/// and exits 0 for anything else. None where this machine cannot build one.
fn node_program_built(dir: &Path, version: &str, broken: bool) -> Option<Vec<u8>> {
    let src = dir.join(format!("node-{version}.c"));
    let out = dir.join(format!("node-{version}"));
    let body = if broken {
        "fputs(\"version `GLIBC_9.99' not found\\n\", stderr); return 1;".to_owned()
    } else {
        format!("puts(\"pill-node {version} (engine stand-in)\"); return 0;")
    };
    std::fs::write(&src, format!("#include <stdio.h>\n#include <string.h>\nint main(int argc, char **argv) {{\n  if (argc > 1 && strcmp(argv[1], \"--version\") == 0) {{ {body} }}\n  return 0;\n}}\n")).unwrap();
    let built = std::process::Command::new("cc").arg("-O0").arg("-o").arg(&out).arg(&src).output().ok()?;
    if !built.status.success() {
        eprintln!("cc failed: {}", String::from_utf8_lossy(&built.stderr));
        return None;
    }
    std::fs::read(&out).ok()
}

/// A `.tar.gz` holding `pill-node`, as a release's Linux programs are.
fn archive_of(path: &Path, node: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(node.len() as u64);
    header.set_mode(0o755);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_cksum();
    tar.append_data(&mut header, "pill-node", node).unwrap();
    tar.into_inner().unwrap().finish().unwrap();
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    pill_release::trust::hex(&sha2::Sha256::digest(bytes))
}

/// Writes a signed release of `version` with its Linux program for this
/// machine into `mirror`; `archive: false` leaves the archive out, so it
/// cannot be fetched.
fn publish(mirror: &Path, version: &str, seq: u64, node: &[u8], archive: bool) {
    let arch = std::env::consts::ARCH;
    let channel = channel_of(version);
    let name = pill_release::manifest::tarball_name(version, "linux", arch);
    let dir = mirror.join(format!("v{version}"));
    std::fs::create_dir_all(&dir).unwrap();
    let tgz = dir.join(&name);
    archive_of(&tgz, node);
    let bytes = std::fs::read(&tgz).unwrap();
    if !archive {
        std::fs::remove_file(&tgz).unwrap();
    }
    let now = now_ms() as u64 / 1000;
    let manifest = Manifest {
        schema: 1,
        channel: channel.into(),
        version: version.into(),
        manifest_seq: seq,
        published_at: now,
        expires_at: now + 30 * 86_400,
        root_version: 1,
        commit: "0".repeat(40),
        protocol_range: ProtocolRange { min: 1, max: WIRE_VERSION },
        min_node_version: String::new(),
        min_native_version: None,
        interrupts_threads: None,
        node_version: String::new(),
        schema_version: 0,
        notes: format!("{version} for the test"),
        installers: Default::default(),
        artifacts: vec![Artifact {
            name: name.clone(),
            os: "linux".into(),
            arch: arch.into(),
            kind: "cli".into(),
            sha256: sha256_hex(&bytes),
            size: bytes.len() as u64,
            url: format!("file://{}", tgz.display()),
            mirrors: Vec::new(),
        }],
    };
    let text = manifest.render();
    let key = if channel == "redpill" { pill_release::keys::test::redpill_primary() } else { pill_release::keys::test::primary() };
    let sig = pill_release::sshsig::sign_ed25519(&key, text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
    std::fs::write(dir.join("manifest.json"), &text).unwrap();
    std::fs::write(dir.join("manifest.json.sig"), &sig).unwrap();
}

/// The mirror, made once for this process and named in its environment
/// before any hub starts. None where this machine cannot build a
/// `pill-node` (no `cc`, or not Linux): the tests say so and pass.
fn mirror() -> Option<&'static Releases> {
    MIRROR
        .get_or_init(|| {
            if !cfg!(target_os = "linux") {
                return None;
            }
            let root = std::env::temp_dir().join(format!("pill-follow-mirror-{}-{}", std::process::id(), now_ms()));
            let (mirror, build) = (root.join("mirror"), root.join("build"));
            std::fs::create_dir_all(&build).unwrap();
            let own = pill_hub::sandbox_bin::hub_release();
            let next = pill_hub::sandbox_bin::newer_release(&own);
            let broken = pill_hub::sandbox_bin::newer_release(&next);
            let unfetchable = pill_hub::sandbox_bin::newer_release(&broken);
            let mut bins = std::collections::HashMap::new();
            for (seq, (version, bad, archive)) in [(&own, false, true), (&next, false, true), (&broken, true, true), (&unfetchable, false, false)].into_iter().enumerate() {
                let node = node_program_built(&build, version, bad)?;
                publish(&mirror, version, seq as u64 + 1, &node, archive);
                bins.insert(version.clone(), node);
            }
            std::env::set_var("PILL_RELEASE_URL", format!("file://{}", mirror.display()));
            std::env::set_var("PILL_RELEASE_GITHUB", "off");
            Some(Releases { own, next, broken, unfetchable, bins })
        })
        .as_ref()
}

/// A hub on its own release whose fleet book says a persistent machine
/// is done on `target`, with the stand-in provider added.
struct Follow {
    _scratch: Scratch,
    here: PathBuf,
    hub: Hub,
    member: Client,
    conns: mpsc::UnboundedReceiver<Conn>,
    provider: SandboxProvider,
}

async fn setup(name: &str, target: &str, warm: bool) -> Follow {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    pill_release::keys::test::seed_trust(&data).unwrap();
    // The rollout of `target`: the Mac done on it, the hub's own turn not
    // come (or stalled).
    let book = json!({
        "target": target,
        "started_at": 1,
        "nodes": { "nod_01JD0000000000000000000MAC": { "name": "mac", "state": "done", "wave": 0, "version": target, "tried": true, "connected": true } },
    });
    std::fs::write(data.join("fleet.json"), serde_json::to_vec_pretty(&book).unwrap()).unwrap();
    let here = scratch.dir.join("plugin");
    std::fs::create_dir_all(here.join("bin")).unwrap();
    let program = here.join("pill-sandbox-mock");
    write_program(&program, PLUGIN);
    let conns = sandboxd(&here).await;
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.sandbox_loopback_endpoints = true;
    config.sandbox_idle_ms = 3_600_000;
    config.sandbox_check_ms = 3_600_000;
    config.sandbox_workspace = "/proc/pill-no-workspace".into();
    config.sandbox_warm_bases = warm;
    // The hub's own staging: the base's release's `pill-node` put in.
    config.sandbox_warm_staging = None;
    assert!(config.sandbox_node_bin.is_none(), "nothing named: the sandboxes' release decides");
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Lab Sandbox" }));
    let provider = hub.record.read(|s| s.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == "Lab Sandbox").unwrap();
    Follow { _scratch: scratch, here, hub, member, conns, provider }
}

impl Follow {
    fn thread(&mut self, title: &str) -> ThreadId {
        let thread = self.member.created("thread.create", json!({ "title": title, "harness": "a-harness" }));
        self.member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", self.provider.id) }));
        ThreadId::parse(&thread).unwrap()
    }

    /// Makes `thread`'s sandbox and takes the hub's connection to it.
    async fn made(&mut self, thread: &ThreadId) -> Conn {
        let (links, t, p) = (self.hub.sandbox_links.clone(), thread.clone(), self.provider.clone());
        let made = tokio::spawn(async move { links.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
        let conn = tokio::time::timeout(WITHIN, self.conns.recv()).await.expect("dialled").expect("served");
        made.await.unwrap().unwrap();
        conn
    }

    /// Asks for `thread`'s sandbox again, as its next turn does.
    async fn again(&self, thread: &ThreadId) {
        self.hub.sandbox_links.ensure_ready(thread, std::slice::from_ref(&self.provider), EnsureOpts::default()).await.expect("ready again");
    }

    fn box_node(&self, thread: &ThreadId) -> Vec<u8> {
        let sandbox = self.hub.sandbox_links.binding(thread).unwrap().sandbox_id;
        std::fs::read(self.here.join("boxes").join(sandbox).join("home/.pill/bin/pill-node")).expect("a pill-node put in")
    }

    /// The provider's image has a `pill-node` older than the hub's: a
    /// sandbox made now needs one put in.
    fn older_image(&self) {
        write_program(&self.here.join("bin").join("pill-node"), "#!/bin/sh\ncase \"$1\" in --version) echo \"pill-node 0.0.1\" ;; esac\nexit 0\n");
    }

    /// How many times a `pill-node` was put in place (`FINISH` run).
    fn put_ins(&self) -> usize {
        text(&self.here.join("exec-log")).matches("the pill-node sent does not run here").count()
    }

    fn fetches_of(&self, version: &str) -> u64 {
        let name = pill_release::manifest::tarball_name(version, "linux", std::env::consts::ARCH);
        self.hub.places.fleet.get().unwrap().releases.fetches().get(&name).copied().unwrap_or(0)
    }
}

fn text(path: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned()
}

async fn wait_for(what: &str, mut look: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + WITHIN;
    while !look() {
        assert!(tokio::time::Instant::now() < until, "waited for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// (a) The hub runs N; a persistent machine is done on N+1: a fresh
/// sandbox is given N+1, fetched and checked from the mirror, never the
/// hub's own, and its link matches the sandboxes' release. Its next turn
/// upgrades nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_boots_the_release_the_machines_took_while_the_hub_lags() {
    let Some(r) = mirror() else {
        eprintln!("skipped: this machine cannot build a Linux pill-node (cc)");
        return;
    };
    let mut f = setup("follow-next", &r.next, false).await;
    assert_eq!(pill_hub::sandbox_bin::sandbox_release(&f.hub.places), r.next, "the sandboxes' release, not the hub's {}", r.own);
    let thread = f.thread("Follows the machines");
    let _conn = f.made(&thread).await;
    assert_eq!(f.box_node(&thread), r.bins[&r.next], "N+1's pill-node, from the mirror");
    assert_eq!(f.fetches_of(&r.next), 1);
    assert_eq!(f.fetches_of(&r.own), 0, "the hub's own never fetched");
    let said = f.hub.sandbox_links.node_versions();
    assert_eq!((&said["hub_release"], &said["sandbox_release"]), (&json!(r.own), &json!(r.next)), "{said}");
    assert_eq!(said["mismatched"], 0, "{said}");
    let put = f.put_ins();
    assert_eq!(put, 1, "put in once");
    f.again(&thread).await;
    assert_eq!(f.put_ins(), put, "nothing upgraded at its next turn");
}

/// (b) N+3 cannot be fetched (its archive is gone from the mirror): the
/// hub's own N goes in, with a warning, and its sandboxes are given N
/// while that fetch cools. Its link on N is never taken for stale: its
/// next turns upgrade nothing, and nothing is fetched again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_release_that_cannot_be_fetched_gives_way_to_the_hubs_own_with_no_upgrade_loop() {
    let Some(r) = mirror() else {
        eprintln!("skipped: this machine cannot build a Linux pill-node (cc)");
        return;
    };
    let mut f = setup("follow-unfetchable", &r.unfetchable, false).await;
    let thread = f.thread("Cannot fetch");
    let _conn = f.made(&thread).await;
    assert_eq!(f.box_node(&thread), r.bins[&r.own], "the hub's own N in its place");
    assert_eq!(pill_hub::sandbox_bin::effective_sandbox_release(&f.hub.places, &f.provider.id), r.own, "held to the hub's own meanwhile");
    assert_eq!(f.hub.sandbox_links.node_versions()["mismatched"], 0);
    let (put, fetched) = (f.put_ins(), f.fetches_of(&r.own));
    for _ in 0..3 {
        f.again(&thread).await;
    }
    assert_eq!(f.put_ins(), put, "never upgraded again and again");
    assert_eq!(f.fetches_of(&r.own), fetched);
    // Another sandbox meanwhile, its image's pill-node older: the hub's
    // own at once, N+3 not tried.
    f.older_image();
    let other = f.thread("Another");
    let _other = f.made(&other).await;
    assert_eq!(f.box_node(&other), r.bins[&r.own]);
    assert_eq!(f.put_ins(), put + 1, "one push, of the hub's own");
}

/// (b) N+2 is fetched but does not run in the sandbox (`FINISH`'s exit
/// 5, as a build needing a newer glibc): the hub's own N goes in under the
/// same push, and the provider is given N for as long as N+2 is the
/// sandboxes' release. Its next turns upgrade nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_release_that_does_not_run_in_the_sandbox_gives_way_to_the_hubs_own_with_no_upgrade_loop() {
    let Some(r) = mirror() else {
        eprintln!("skipped: this machine cannot build a Linux pill-node (cc)");
        return;
    };
    let mut f = setup("follow-broken", &r.broken, false).await;
    let thread = f.thread("Does not run");
    let _conn = f.made(&thread).await;
    assert_eq!(f.box_node(&thread), r.bins[&r.own], "the hub's own N in its place");
    assert_eq!(f.fetches_of(&r.broken), 1, "fetched once");
    assert_eq!(pill_hub::sandbox_bin::effective_sandbox_release(&f.hub.places, &f.provider.id), r.own);
    assert!(f.hub.places.fleet.get().unwrap().sandbox_marks.refused(&f.provider.id, &r.broken));
    let put = f.put_ins();
    assert_eq!(put, 2, "N+2 refused, then N put in, in one push");
    for _ in 0..3 {
        f.again(&thread).await;
    }
    assert_eq!(f.put_ins(), put, "never upgraded again and again");
    f.older_image();
    let other = f.thread("Another");
    let _other = f.made(&other).await;
    assert_eq!(f.box_node(&other), r.bins[&r.own]);
    assert_eq!(f.fetches_of(&r.broken), 1, "never fetched again");
    assert_eq!(f.put_ins(), put + 1, "the hub's own at once");
}

/// (c) A provider whose sandboxes follow N+1 has its warm base made of
/// N+1 (named for it, its staging given N+1's `pill-node`), never with the
/// hub's own; a base of the hub's release is never booted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_base_is_made_of_the_release_the_sandboxes_follow() {
    let Some(r) = mirror() else {
        eprintln!("skipped: this machine cannot build a Linux pill-node (cc)");
        return;
    };
    let mut f = setup("follow-warm", &r.next, true).await;
    let warm = f.hub.sandbox_links.warm().clone();
    let own_base = warm.base().to_owned();
    // The first thread boots cold and asks for the base, followed first.
    let thread = f.thread("Asks for the base");
    let _conn = f.made(&thread).await;
    let target = warm.target(&f.provider.id);
    assert_eq!(target.version, r.next);
    assert_ne!(target.base, own_base, "a base of its own");
    let kept = f.here.join("bases").join(&target.base).join(".pill/bin/pill-node");
    wait_for("the base of N+1 to be saved", || kept.exists()).await;
    assert_eq!(std::fs::read(&kept).unwrap(), r.bins[&r.next], "N+1's pill-node, never the hub's own");
    assert!(!f.here.join("bases").join(&own_base).exists(), "the hub's release's base is never made");
    assert!(!warm.cooling(&f.provider.id));
    let (places, provider) = (f.hub.places.clone(), f.provider.clone());
    let mut ready = None;
    for _ in 0..100 {
        ready = warm.ready_base(&places, &provider).await;
        if ready.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(ready.as_deref(), Some(target.base.as_str()));
    // A thread boots from it, on N+1 with nothing put in.
    let put = f.put_ins();
    let next = f.thread("Boots warm");
    let _next = f.made(&next).await;
    assert_eq!(f.box_node(&next), r.bins[&r.next]);
    assert_eq!(f.put_ins(), put, "booted from the base: nothing put in");
}

