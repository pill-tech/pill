//! Agent-Managed nodes: servers an agent made through a Cloud/VPS
//! integration and attached to its project (`agent_node.attach`,
//! `architecture/agent-managed-cloud-nodes`).
//!
//! The record holds what makes a node Agent-Managed (`Node::agent_managed`,
//! stamped from the join token `agent_node.attach` made) and keeps it out of
//! every target picker, `sandbox:auto`, heavy-job pool and place. This is the
//! hub's half:
//!
//! - **SSH tunnel (the default).** The hub dials the server over SSH with
//!   the key it keeps for the attaching thread's project alone
//!   (`<data>/agent_managed/<project>/id_ed25519`, made once; only its public
//!   half is ever shown, and only to that project), never the hub user's own
//!   SSH setup (`-F /dev/null`, no agent, no forwarding of its own, no
//!   control socket). The host is resolved here and dialled only at a public
//!   address, held to the host key given (else to the first one seen) under
//!   an alias of its own. It puts in a `pill-node` of its release
//!   (`sandbox_bin::ensure_over`, as a cloud sandbox is given one), opens a
//!   reverse forward from the server's loopback to the hub's nodes port (and
//!   a second to the hub's gateway, which that node is told to reach models
//!   by), waits until the server listens on it, and starts `pill-node join`
//!   there with the one-use token on standard input: the server's node dials
//!   the hub back through the tunnel. No port is opened on the hub, no
//!   tailnet is needed, and the token is never in a process's arguments, a
//!   file the hub keeps or the record.
//! - **Outbound join.** The answer carries the join command and a
//!   cloud-init snippet (`places::Places::after`); nothing is dialled.
//! - **Kept up.** Each tunnel's address (never a key) is kept in
//!   `<data>/agent_managed/tunnels.json`, by its node once it joined. On each
//!   round ([`AgentNodes::tick`]) a tunnel that ended is opened again while
//!   its node's row is attached, so it comes back after the hub restarts; a
//!   node that stays away with its tunnel up is started again on its server
//!   (as after the server restarted).
//! - **Let go.** Detached or revoked, a node's tunnel is closed and its
//!   address and host key forgotten; one whose attaching thread is archived
//!   goes too, unless it was attached to be kept (`persistent`).
//!
//! The SSH program is `ssh` (`PILL_HUB_SSH` names another, for tests); keys
//! are made with `ssh-keygen` (`PILL_HUB_SSH_KEYGEN`). `PILL_HUB_ALLOW_LOOPBACK_SSH=1`
//! lets a test dial a private or loopback address; nothing else does.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use pill_proto::command::{AgentNodeDetach, AgentNodeSsh};
use pill_proto::{Actor, AgentManagedNode, AgentManagedTransport, Command, Enrollment, EnrollmentId, Millis, Node, NodeId, ProjectId, Thread, ThreadId, ThreadState, Workspace, WORKSPACE_KEY};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::places::Places;
use crate::record::Record;

/// How long a dial may take to connect.
const CONNECT_TIMEOUT_S: u32 = 15;
/// How long the tunnel may wait to hear its server, and how often.
const ALIVE_INTERVAL_S: u32 = 15;
const ALIVE_COUNT: u32 = 3;
/// How long the join and start scripts may take.
const JOIN_WITHIN: Duration = Duration::from_secs(60);
/// How long a tunnel that ends as it opens is given to say so.
const TUNNEL_SETTLES: Duration = Duration::from_millis(1500);
/// How long the server is given to listen on the tunnel's port.
const LISTEN_WITHIN: Duration = Duration::from_secs(30);
/// How long one look at whether it listens may take.
const LISTEN_LOOK: Duration = Duration::from_secs(15);
/// The ports a tunnel's server end is chosen among.
const REMOTE_PORTS: std::ops::Range<u16> = 20_000..60_000;
/// How many ports are tried before an attach gives up.
const PORT_TRIES: usize = 4;
/// How many rounds due ([`UPKEEP_EVERY`]) a node may stay away, its tunnel
/// up, before it is started again on its server.
const AWAY_ROUNDS: u32 = 2;
/// How long a server is given to be tidied once its node is let go.
const TIDY_WITHIN: Duration = Duration::from_secs(30);
/// The stage an attach fails at when `pill-node` could not be put on its
/// server, and what an SSH key refusal says: a server another project holds
/// fails as one that refused this project's key ([`AgentNodes::attach_now`]).
const INSTALL_FAILED: &str = "pill-node could not be put on the server";
const KEY_REFUSED: &str = "Permission denied (publickey)";

/// How often one project's attaches may dial one server (its address and
/// port): the same for every server, so it tells a thread nothing of whose
/// a server is. A thread retrying, or naming another project's server again
/// and again, never makes the hub a source of failed logins the server
/// shuts out (OpenSSH's `PerSourcePenalties`, on by default from 9.8): the
/// owning project's tunnel, restarts and tidies would be refused with it.
const ATTACH_DIAL_EVERY: Millis = 60_000;
/// Why an attach that would dial its server again too soon failed.
pub const DIALLED_TOO_SOON: &str = "this project's attaches dialled that server less than a minute ago: attach it again in a minute";

/// Why an attach whose token expired before its node joined failed.
pub const NEVER_JOINED: &str = "its node never joined: its token expired before the server's node reached the hub through the tunnel";
/// Why an attach the hub lost as it stopped failed.
pub const LOST: &str = "the hub stopped before it reached the server, and the attach's one-use token went with it: attach the server again";
/// How often the Agent-Managed nodes are looked after.
pub const UPKEEP_EVERY: Duration = Duration::from_secs(30);
/// How long a round, or an attach, waits for the hub's gateway to say it
/// listens, where it is starting: a tunnel opened before it does leads to
/// no gateway, and is opened anew once it does ([`AgentNodes::gateway_ready`]).
/// One still not up by then
/// is led to no more ([`AgentNodes::plan`]).
const GATEWAY_WITHIN: Duration = Duration::from_secs(10);

/// The shell lines every script on a server begins with: Pill's folder
/// there (`$d`), the Agent-Managed node's (`$a`), its `pill-node` (`$n`:
/// the one put in first, else the first on its `PATH`), a quoting helper
/// (`q`), and `own`, whether a pid is this node's `pill-node`.
macro_rules! server_prelude {
    () => {
        r#"set -e
umask 077
d="${PILL_SANDBOX_HOME:-$HOME/.pill}"
a="$d/agent-managed"
mkdir -p "$a"
if [ -x "$d/bin/pill-node" ]; then n="$d/bin/pill-node"; else n="$(command -v pill-node 2>/dev/null || true)"; fi
q() { printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"; }
own() {
  case "$1" in ''|*[!0-9]*) return 1;; esac
  if [ -r "/proc/$1/cmdline" ]; then tr '\0' ' ' < "/proc/$1/cmdline" | grep -q 'pill-node'; return $?; fi
  ps -o args= -p "$1" 2>/dev/null | grep -q 'pill-node'
}
"#
    };
}

/// Writes the node's start script (`$a/start`, the hub's address through
/// the tunnel as `$1`): it keeps its own pid in `$a/pill-node.pid`, then
/// becomes `pill-node run`. What a reboot (its crontab line) and
/// [`RESTART`] start, so the node's own process alone is ever ended.
macro_rules! write_start {
    () => {
        r#"nd="${PILL_NODE_DATA:-$HOME/.pill/node}"
{
  echo '#!/bin/sh'
  echo "echo \$\$ > $(q "$a/pill-node.pid")"
  echo "PILL_HUB=$(q "$1") PILL_NODE_DATA=$(q "$nd") exec $(q "$n") run >> $(q "$a/pill-node.log") 2>&1 < /dev/null"
} > "$a/start"
chmod 700 "$a/start"
"#
    };
}

/// Ends this node's `pill-node` alone: the pid it kept, when that pid is a
/// `pill-node` still; never another node's on the same server.
macro_rules! stop_own {
    () => {
        r#"p="$(cat "$a/pill-node.pid" 2>/dev/null || true)"
if own "$p"; then kill "$p" > /dev/null 2>&1 || true; fi
"#
    };
}

/// The crontab line's mark: one line of the hub's per server user.
macro_rules! cron_mark {
    () => {
        "# pill-agent-managed"
    };
}

/// The script that starts the server's node, with the token on its stdin
/// and the hub's address through the tunnel as `$1`. The token is read
/// into a file only it may read, opened, then the file removed before the
/// node starts, so it reads the token from a file that no longer has a
/// name; the node's pid is kept. Where the server keeps a crontab, its
/// node is started again at boot by its start script (the hub opens the
/// tunnel again on its own).
pub const JOIN: &str = concat!(
    server_prelude!(),
    r#"if [ -z "$n" ]; then
  echo "pill-node is not installed on this server" >&2
  exit 127
fi
"#,
    write_start!(),
    r#"f="$a/join-token"
cat > "$f"
s=""
if command -v setsid >/dev/null 2>&1; then s=setsid; fi
( exec 3<"$f"; rm -f "$f"; PILL_NODE_DATA="$nd" $s nohup "$n" join --join-stdin --hub "$1" <&3 > "$a/pill-node.log" 2>&1 & echo $! > "$a/pill-node.pid" ) > /dev/null 2>&1 < /dev/null
if command -v crontab >/dev/null 2>&1; then
  ( crontab -l 2>/dev/null | grep -v '"#,
    cron_mark!(),
    r#"' || true; echo "@reboot sh $(q "$a/start") "#,
    cron_mark!(),
    r#"" ) | crontab - > /dev/null 2>&1 || true
fi
exit 0
"#
);

/// The script that starts the server's node again (`pill-node run`, its
/// identity kept since it joined), the hub's address through the tunnel as
/// `$1`: its own process, should it hang on, is ended first; no other
/// `pill-node` on the server is touched.
pub const RESTART: &str = concat!(
    server_prelude!(),
    r#"if [ -z "$n" ]; then
  echo "pill-node is not installed on this server" >&2
  exit 127
fi
"#,
    write_start!(),
    stop_own!(),
    r#"s=""
if command -v setsid >/dev/null 2>&1; then s=setsid; fi
( $s nohup sh "$a/start" > /dev/null 2>&1 < /dev/null & ) > /dev/null 2>&1 < /dev/null
exit 0
"#
);

/// The script that tidies a server its node was detached from: its node's
/// own process ended, its crontab line and start script removed. Best
/// effort: the server may be gone already.
pub const CLEANUP: &str = concat!(
    server_prelude!(),
    stop_own!(),
    r#"if command -v crontab >/dev/null 2>&1 && crontab -l > /dev/null 2>&1; then
  ( crontab -l 2>/dev/null | grep -v '"#,
    cron_mark!(),
    r#"' || true ) | crontab - > /dev/null 2>&1 || true
fi
rm -f "$a/start" "$a/pill-node.pid"
exit 0
"#
);

/// Whether the server listens on the tunnel's port (`$1`) yet: 0 yes, 1
/// not yet, 0 too where it has neither `ss` nor `nc` to tell.
pub const LISTENS: &str = r#"p="$1"
if command -v ss >/dev/null 2>&1; then
  ss -ltn 2>/dev/null | grep -q "127.0.0.1:$p " && exit 0
  exit 1
fi
if command -v nc >/dev/null 2>&1; then
  nc -z 127.0.0.1 "$p" > /dev/null 2>&1 && exit 0
  exit 1
fi
exit 0
"#;

/// Where the hub dials one server, as kept: no key, no token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelSpec {
    /// The token's enrollment: its host key's alias, and how its node is
    /// found until it joined.
    pub enrollment: EnrollmentId,
    /// Its node, once it joined: what it is kept by from then on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The project whose key it is dialled with.
    pub project: ProjectId,
    /// The host as it was named.
    pub host: String,
    /// The public address it resolved to, the one dialled.
    pub dial: String,
    pub port: u16,
    pub user: String,
    /// The host key it is held to, when one was given (`<type> <key>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_key: Option<String>,
    /// The port on the server's loopback that leads to the hub's nodes port.
    pub remote_port: u16,
    /// The port on the server's loopback that leads to the hub's gateway,
    /// where the hub keeps one on its loopback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_port: Option<u16>,
}

impl TunnelSpec {
    /// Whether it names the server at `dial` (an IPv4 address however
    /// written, a kept one included) or named as `host`.
    fn is_at(&self, dial: IpAddr, host: &str) -> bool {
        let dial = dial.to_canonical();
        self.dial.parse::<IpAddr>().ok().map(|kept| kept.to_canonical()) == Some(dial) || self.dial == dial.to_string() || self.host.eq_ignore_ascii_case(host)
    }

    /// The server's known-hosts file: its own, so one server's key never
    /// stands for another's.
    fn known_hosts(&self, dir: &Path) -> PathBuf {
        dir.join("known_hosts").join(self.enrollment.as_str())
    }

    /// Its project's private key.
    fn key_path(&self, dir: &Path) -> PathBuf {
        key_of(dir, &self.project)
    }

    /// The options every dial takes: no configuration file of the hub
    /// user's, batch mode (never a prompt), short timeouts, its project's key
    /// alone and no agent, its own known hosts under an alias of its own, no
    /// forwarding but the tunnel's and no control socket.
    pub fn options(&self, dir: &Path) -> Vec<String> {
        let checking = if self.host_key.is_some() { "yes" } else { "accept-new" };
        let mut args: Vec<String> = vec!["-F".into(), "/dev/null".into()];
        for option in [
            "BatchMode=yes".to_owned(),
            format!("ConnectTimeout={CONNECT_TIMEOUT_S}"),
            format!("ServerAliveInterval={ALIVE_INTERVAL_S}"),
            format!("ServerAliveCountMax={ALIVE_COUNT}"),
            format!("StrictHostKeyChecking={checking}"),
            format!("UserKnownHostsFile={}", config_quoted(&self.known_hosts(dir))),
            "GlobalKnownHostsFile=/dev/null".to_owned(),
            format!("HostKeyAlias={}", self.enrollment),
            "UpdateHostKeys=no".to_owned(),
            "IdentitiesOnly=yes".to_owned(),
            "IdentityAgent=none".to_owned(),
            format!("IdentityFile={}", config_quoted(&self.key_path(dir))),
            "PasswordAuthentication=no".to_owned(),
            "KbdInteractiveAuthentication=no".to_owned(),
            "ForwardAgent=no".to_owned(),
            "ForwardX11=no".to_owned(),
            "PermitLocalCommand=no".to_owned(),
            "ControlMaster=no".to_owned(),
            "ControlPath=none".to_owned(),
            "LogLevel=ERROR".to_owned(),
        ] {
            args.push("-o".into());
            args.push(option);
        }
        args.extend(["-p".into(), self.port.to_string(), "-l".into(), self.user.clone()]);
        args
    }

    /// A command run on the server: `sh -c <script> pill <args...>`, each
    /// word quoted for its shell.
    pub fn exec_args(&self, dir: &Path, script: &str, args: &[&str]) -> Vec<String> {
        let mut remote = format!("sh -c {} pill", quote(script));
        for arg in args {
            remote.push(' ');
            remote.push_str(&quote(arg));
        }
        let mut all = self.options(dir);
        all.extend(["-T".into(), "--".into(), self.dial.clone(), remote]);
        all
    }

    /// The tunnel: nothing run, the server's loopback `remote_port` led to
    /// the hub's nodes port (`to`) and, with one, `gateway_port` to the
    /// hub's gateway (`gateway`); ended if either cannot be.
    pub fn tunnel_args(&self, dir: &Path, to: &str, gateway: Option<&str>) -> Vec<String> {
        let mut all = self.options(dir);
        all.extend(["-N".into(), "-o".into(), "ExitOnForwardFailure=yes".into(), "-R".into(), format!("127.0.0.1:{}:{to}", self.remote_port)]);
        if let (Some(port), Some(gateway)) = (self.gateway_port, gateway) {
            all.extend(["-R".into(), format!("127.0.0.1:{port}:{gateway}")]);
        }
        all.extend(["--".into(), self.dial.clone()]);
        all
    }

    /// The hub as the server's node reaches it, through the tunnel.
    pub fn hub_address(&self) -> String {
        format!("ws://127.0.0.1:{}", self.remote_port)
    }

    /// The gateway as the server's node reaches it, through the tunnel.
    pub fn gateway_address(&self) -> Option<String> {
        self.gateway_port.map(|port| format!("http://127.0.0.1:{port}"))
    }

    /// The gateway its tunnel leads through to while the hub's is at
    /// `gateway`: none where it has no port for one.
    fn leads_to<'a>(&self, gateway: Option<&'a str>) -> Option<&'a str> {
        gateway.filter(|_| self.gateway_port.is_some())
    }
}

/// A path as an `-o` value takes it: in double quotes, so one with spaces
/// is one value.
fn config_quoted(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

/// A word as a POSIX shell reads it back unchanged: in single quotes, each
/// of its own single quotes closed, escaped and opened again.
pub fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The private key the hub keeps for `project`'s servers.
fn key_of(dir: &Path, project: &ProjectId) -> PathBuf {
    dir.join(project.as_str()).join("id_ed25519")
}

/// The program dialled with.
fn ssh_program() -> String {
    std::env::var("PILL_HUB_SSH").ok().filter(|p| !p.trim().is_empty()).unwrap_or_else(|| "ssh".into())
}

fn keygen_program() -> String {
    std::env::var("PILL_HUB_SSH_KEYGEN").ok().filter(|p| !p.trim().is_empty()).unwrap_or_else(|| "ssh-keygen".into())
}

/// Whether a test lets the hub dial a loopback or private address.
fn loopback_allowed() -> bool {
    std::env::var("PILL_HUB_ALLOW_LOOPBACK_SSH").is_ok_and(|v| v.trim() == "1")
}

/// A server's port on its loopback for an enrollment: the same each time
/// for one, another for each `try_` (and another again for its gateway).
pub fn remote_port(enrollment: &EnrollmentId, try_: usize, what: &str) -> u16 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{enrollment}:{what}:{try_}").as_bytes());
    let n = u16::from_be_bytes([digest[0], digest[1]]);
    REMOTE_PORTS.start + n % (REMOTE_PORTS.end - REMOTE_PORTS.start)
}

/// The hub's nodes port as a server's tunnel reaches it: on this machine's
/// loopback when the hub listens on every address.
pub fn tunnel_target(nodes_at: std::net::SocketAddr) -> String {
    match nodes_at.ip() {
        ip if ip.is_unspecified() && ip.is_ipv6() => format!("[::1]:{}", nodes_at.port()),
        ip if ip.is_unspecified() => format!("127.0.0.1:{}", nodes_at.port()),
        IpAddr::V6(v6) => format!("[{v6}]:{}", nodes_at.port()),
        IpAddr::V4(v4) => format!("{v4}:{}", nodes_at.port()),
    }
}

/// The `host:port` of the hub's gateway on its loopback, from its base
/// (`http://127.0.0.1:7802`).
pub fn gateway_target(base: &str) -> Option<String> {
    let rest = base.trim().strip_prefix("http://")?;
    let hostport = rest.split('/').next()?;
    hostport.contains(':').then(|| hostport.to_owned())
}

/// Whether the hub may dial an address: a public one, never its own
/// loopback, an unspecified, private, shared (CGNAT), link-local,
/// multicast, broadcast or reserved one.
pub fn dialable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || a == 0
                || (a == 100 && (b & 0xc0) == 64)
                || (a == 198 && (b & 0xfe) == 18)
                || a >= 240)
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => dialable(IpAddr::V4(v4)),
            None => {
                let first = v6.segments()[0];
                !(v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80)
            }
        },
    }
}

/// What a thread is told when a host gives no address the hub dials: the
/// same whether it resolved to none at all or to none public, so a thread
/// never learns which names the hub's own network knows.
pub const NOT_DIALLED: &str = "its host has no public address the hub can dial: name the server's public address or a name that resolves to one";

/// The address the hub dials for `host`: the first public one it resolves
/// to. Raw words on failure, for the hub's log alone ([`NOT_DIALLED`] is
/// what a thread is told).
async fn resolve(host: &str, port: u16) -> Result<IpAddr, String> {
    let found: Vec<IpAddr> = match tokio::time::timeout(Duration::from_secs(10), tokio::net::lookup_host((host, port))).await {
        Ok(Ok(found)) => found.map(|at| at.ip()).collect(),
        _ => return Err(format!("{host} could not be resolved")),
    };
    let allow = loopback_allowed();
    // An IPv4 address however it came (`::ffff:a.b.c.d` too) is one server.
    found.into_iter().map(|ip| ip.to_canonical()).find(|ip| allow || dialable(*ip)).ok_or_else(|| format!("{host} resolves to no public address"))
}

/// What an SSH run said, cut and with nothing that reads as a token: for
/// the hub's own log alone.
fn said(text: &str) -> String {
    crate::sandboxes::redact_token(text.trim()).chars().take(400).collect()
}

/// What a thread is told of a failed SSH run: its kind alone, never what
/// the hub's machine said (which could tell of its files or its network).
pub fn why_class(raw: &str) -> &'static str {
    let raw = raw.to_ascii_lowercase();
    if raw.contains("host key verification failed") || raw.contains("remote host identification has changed") || raw.contains("host key for") {
        "the server's host key is not the one it is held to"
    } else if raw.contains("permission denied") || raw.contains("too many authentication failures") {
        "the server did not let the project's key in: add `hub_ssh_public_key` from `agent_node_list` to its authorized keys"
    } else if raw.contains("connection refused") || raw.contains("timed out") || raw.contains("no route") || raw.contains("could not resolve") || raw.contains("network is unreachable") || raw.contains("connection closed") || raw.contains("connection reset") {
        "the hub could not reach the server over SSH"
    } else if raw.contains("remote port forwarding failed") || raw.contains("forwarding failed") {
        "the server would not open the tunnel's port"
    } else if raw.contains("pill-node is not installed") {
        "pill-node is not installed on the server"
    } else {
        "the hub's SSH session with the server failed"
    }
}

/// Runs scripts on a server over SSH, for `sandbox_bin::ensure_over` and
/// [`JOIN`].
struct OverSsh<'a> {
    spec: &'a TunnelSpec,
    dir: &'a Path,
}

impl crate::sandbox_bin::Exec for OverSsh<'_> {
    async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String> {
        use tokio::io::AsyncWriteExt;
        let mut child = tokio::process::Command::new(ssh_program())
            .args(self.spec.exec_args(self.dir, script, args))
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| format!("ssh could not be started: {err}"))?;
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(&bytes).await.map_err(|err| format!("the server took no input: {err}"))?;
            drop(pipe);
        }
        match tokio::time::timeout(within, child.wait_with_output()).await {
            Ok(Ok(out)) => Ok((out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())),
            Ok(Err(err)) => Err(format!("ssh failed: {err}")),
            Err(_) => Err(format!("the server did not answer within {} s", within.as_secs())),
        }
    }
}

/// How an attach over SSH stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Connecting,
    Installing,
    Tunneling,
    /// Its node was started; it joins through the tunnel.
    Joining,
    Failed,
}

/// One attach over SSH, as `agent_node_list` shows it until its node joins.
#[derive(Clone, Debug, Serialize)]
pub struct Attaching {
    pub enrollment: EnrollmentId,
    pub label: String,
    pub integration_id: String,
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub stage: Stage,
    /// Why it failed, in words that say only its kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    pub at: Millis,
}

/// Unix modes: a folder only its owner enters, a file only its owner reads.
fn private_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    Ok(())
}

fn private_file(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|err| format!("{}: {err}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Writes a file only its owner reads, whole or not at all.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).map_err(|err| format!("{}: {err}", tmp.display()))?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|err| format!("{}: {err}", tmp.display()))?;
    drop(file);
    private_file(&tmp)?;
    std::fs::rename(&tmp, path).map_err(|err| format!("{}: {err}", path.display()))
}

/// A tunnel open now: its `ssh`, and the hub's gateway it leads through too,
/// as [`gateway_target`] gave it (opened while the hub kept one, with a port
/// for it).
struct OpenTunnel {
    child: tokio::process::Child,
    gateway: Option<String>,
}

/// The tunnels open now, by enrollment.
type Open = HashMap<EnrollmentId, OpenTunnel>;

/// The hub's Agent-Managed nodes: their attaches over SSH and tunnels.
pub struct AgentNodes {
    dir: PathBuf,
    places: Weak<Places>,
    attaching: Mutex<BTreeMap<EnrollmentId, Attaching>>,
    open: tokio::sync::Mutex<Open>,
    /// One write of the kept tunnels at a time.
    kept: Mutex<()>,
    /// One key made at a time.
    keys: Mutex<()>,
    /// One round of upkeep, or one letting go, at a time: a node let go
    /// never has its tunnel opened again by a round that read it before.
    upkeep: tokio::sync::Mutex<()>,
    /// One round at a time, what it carries out too: two that open the same
    /// tunnel would each keep the other from its ports.
    round: tokio::sync::Mutex<()>,
    /// How many rounds due each node has been away with its tunnel up.
    away: Mutex<HashMap<NodeId, u32>>,
    /// Attaches over SSH seen lost one round ([`AgentNodes::note_lost`]).
    suspect: Mutex<HashSet<EnrollmentId>>,
    /// When each project's attaches last dialled each server (its address
    /// and port): [`AgentNodes::may_dial`].
    dialled: Mutex<HashMap<(ProjectId, IpAddr, u16), Millis>>,
    /// Told when the hub's gateway is moved to another port
    /// ([`AgentNodes::gateway_moved`]).
    moved: tokio::sync::Notify,
    /// Told when the hub's gateway says it listens on loopback
    /// ([`AgentNodes::gateway_ready`]).
    ready: tokio::sync::Notify,
    /// Told when a machine joined with a token ([`AgentNodes::node_joined`]).
    joined: tokio::sync::Notify,
    /// Told when a round is wanted before the next is due.
    wanted: tokio::sync::Notify,
    /// Tests only: how many rounds were planned, due or not.
    #[cfg(test)]
    rounds: std::sync::atomic::AtomicU32,
}

/// The folder in the hub's data its projects' Agent-Managed servers' SSH
/// keys, host keys and tunnels are kept in: never read by a thread
/// (`crate::files`).
pub(crate) const AGENT_MANAGED_DIR: &str = "agent_managed";

impl AgentNodes {
    pub fn new(data: &Path, places: Weak<Places>) -> Arc<AgentNodes> {
        Arc::new(AgentNodes {
            dir: data.join(AGENT_MANAGED_DIR),
            places,
            attaching: Mutex::new(BTreeMap::new()),
            open: tokio::sync::Mutex::new(HashMap::new()),
            kept: Mutex::new(()),
            keys: Mutex::new(()),
            upkeep: tokio::sync::Mutex::new(()),
            round: tokio::sync::Mutex::new(()),
            away: Mutex::new(HashMap::new()),
            suspect: Mutex::new(HashSet::new()),
            dialled: Mutex::new(HashMap::new()),
            moved: tokio::sync::Notify::new(),
            ready: tokio::sync::Notify::new(),
            joined: tokio::sync::Notify::new(),
            wanted: tokio::sync::Notify::new(),
            #[cfg(test)]
            rounds: std::sync::atomic::AtomicU32::new(0),
        })
    }

    fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    // ------------------------------------------------------------- keys

    /// The key the hub keeps for `project`'s servers, made once, one at a
    /// time: `<project>/id_ed25519` and its public half beside it. A private
    /// key once made is never removed or made again (every server its
    /// project attached trusts it); a public half that went missing is made
    /// again from it. Blocking: run off the reactor ([`AgentNodes::project_key`]).
    pub fn own_key(&self, project: &ProjectId) -> Result<PathBuf, String> {
        let _one = Self::lock(&self.keys);
        let key = key_of(&self.dir, project);
        let public = key.with_extension("pub");
        private_dir(&self.dir)?;
        if let Some(parent) = key.parent() {
            private_dir(parent)?;
        }
        if key.is_file() {
            if !public.is_file() {
                let out = std::process::Command::new(keygen_program()).arg("-y").arg("-f").arg(&key).stdin(Stdio::null()).output().map_err(|err| format!("the project's public key could not be made again (ssh-keygen: {err})"))?;
                if !out.status.success() || out.stdout.is_empty() {
                    return Err(format!("the project's public key could not be made again: {}", said(&String::from_utf8_lossy(&out.stderr))));
                }
                std::fs::write(&public, &out.stdout).map_err(|err| format!("{}: {err}", public.display()))?;
            }
            private_file(&key)?;
            return Ok(key);
        }
        let _ = std::fs::remove_file(&public);
        let out = std::process::Command::new(keygen_program())
            .args(["-q", "-t", "ed25519", "-N", ""])
            .arg("-C")
            .arg(format!("pill-hub {project}"))
            .arg("-f")
            .arg(&key)
            .stdin(Stdio::null())
            .output()
            .map_err(|err| format!("the hub could not make the project's SSH key (ssh-keygen: {err})"))?;
        if !out.status.success() || !key.is_file() || !public.is_file() {
            return Err(format!("the hub could not make the project's SSH key: {}", said(&String::from_utf8_lossy(&out.stderr))));
        }
        private_file(&key)?;
        Ok(key)
    }

    /// [`AgentNodes::own_key`], off the reactor.
    pub async fn project_key(self: &Arc<Self>, project: &ProjectId) -> Result<PathBuf, String> {
        let (me, project) = (self.clone(), project.clone());
        tokio::task::spawn_blocking(move || me.own_key(&project)).await.map_err(|err| err.to_string())?
    }

    /// `project`'s public key, as a server's `authorized_keys` takes it:
    /// what its agent puts on a server it makes for an `ssh_tunnel` attach.
    pub async fn public_key(self: &Arc<Self>, project: &ProjectId) -> Result<String, String> {
        let key = self.project_key(project).await?;
        let text = std::fs::read_to_string(key.with_extension("pub")).map_err(|err| format!("the project's public key could not be read: {err}"))?;
        Ok(text.trim().to_owned())
    }

    // ------------------------------------------------------------- attaching

    /// The attaches over SSH under way or failed, of `project` alone when
    /// named.
    pub fn attaching(&self, project: Option<&ProjectId>) -> Vec<Attaching> {
        Self::lock(&self.attaching).values().filter(|a| project.is_none_or(|p| a.project.as_ref() == Some(p))).cloned().collect()
    }

    /// Notes an attach under way: from now on it needs the hub's gateway on
    /// loopback ([`AgentNodes::need_gateway`]), which is told.
    fn note_attaching(&self, attach: Attaching) {
        Self::lock(&self.attaching).insert(attach.enrollment.clone(), attach);
        if let Some(links) = self.places.upgrade().and_then(|places| places.sandbox_links_here()) {
            links.gateway_may_be_needed();
        }
    }

    /// Whether a server is attached over SSH, or is being: its tunnel leads
    /// its model requests to the hub's gateway on loopback.
    pub(crate) fn need_gateway(&self) -> bool {
        let under_way = Self::lock(&self.attaching).values().any(|attach| attach.stage != Stage::Failed);
        under_way || !self.kept().is_empty()
    }

    fn stage(&self, enrollment: &EnrollmentId, stage: Stage, why: Option<String>) {
        if let Some(attach) = Self::lock(&self.attaching).get_mut(enrollment) {
            attach.stage = stage;
            attach.why = why;
        }
    }

    // ------------------------------------------------------------- kept

    fn kept_file(&self) -> PathBuf {
        self.dir.join("tunnels.json")
    }

    /// The tunnels kept, by enrollment.
    pub fn kept(&self) -> BTreeMap<EnrollmentId, TunnelSpec> {
        let _held = Self::lock(&self.kept);
        self.read_kept()
    }

    /// Each entry read on its own: one that cannot be read is said in the
    /// hub's log and left out, never the others with it.
    fn read_kept(&self) -> BTreeMap<EnrollmentId, TunnelSpec> {
        let Ok(bytes) = std::fs::read(self.kept_file()) else { return BTreeMap::new() };
        let entries = match serde_json::from_slice::<Vec<Value>>(&bytes) {
            Ok(entries) => entries,
            Err(err) => {
                eprintln!("pill-hub: the Agent-Managed nodes' kept tunnels could not be read: {err}");
                return BTreeMap::new();
            }
        };
        entries
            .into_iter()
            .filter_map(|entry| match serde_json::from_value::<TunnelSpec>(entry) {
                Ok(spec) => Some((spec.enrollment.clone(), spec)),
                Err(err) => {
                    eprintln!("pill-hub: a kept Agent-Managed tunnel could not be read and is left out: {err}");
                    None
                }
            })
            .collect()
    }

    fn change_kept(&self, change: impl FnOnce(&mut BTreeMap<EnrollmentId, TunnelSpec>)) {
        let _held = Self::lock(&self.kept);
        let mut all = self.read_kept();
        change(&mut all);
        let list: Vec<&TunnelSpec> = all.values().collect();
        let written = serde_json::to_vec_pretty(&list).map_err(|err| err.to_string()).and_then(|bytes| {
            private_dir(&self.dir)?;
            write_private(&self.kept_file(), &bytes)
        });
        if let Err(err) = written {
            eprintln!("pill-hub: the Agent-Managed nodes' tunnels could not be kept: {err}");
        }
    }

    // ------------------------------------------------------------- tunnels

    /// The server's known hosts, ready before its first dial and each dial
    /// after: its folder, and the host key it is held to under its alias,
    /// when one was given (else the first one seen is kept there).
    pub fn prepare_known_hosts(&self, spec: &TunnelSpec) -> Result<(), String> {
        let file = spec.known_hosts(&self.dir);
        private_dir(&self.dir)?;
        if let Some(dir) = file.parent() {
            private_dir(dir)?;
        }
        if let Some(host_key) = &spec.host_key {
            write_private(&file, format!("{} {}\n", spec.enrollment, host_key.trim()).as_bytes())?;
        } else if file.is_file() {
            private_file(&file)?;
        }
        Ok(())
    }

    /// Opens `spec`'s tunnel to the hub's nodes port (`to`) and gateway:
    /// held open until it is closed, its server goes away or the hub stops.
    /// Raw words on failure: for the hub's log, and [`why_class`].
    pub async fn open_tunnel(&self, spec: &TunnelSpec, to: &str, gateway: Option<&str>) -> Result<(), String> {
        self.prepare_known_hosts(spec)?;
        let mut child = tokio::process::Command::new(ssh_program())
            .args(spec.tunnel_args(&self.dir, to, gateway))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| format!("ssh could not be started: {err}"))?;
        // A tunnel that cannot be made (refused, a key not let in) ends at
        // once: its words say why. One whose port is taken may end later:
        // [`AgentNodes::await_listener`] tells.
        if let Ok(ended) = tokio::time::timeout(TUNNEL_SETTLES, child.wait()).await {
            let mut why = String::new();
            if let Some(mut err) = child.stderr.take() {
                use tokio::io::AsyncReadExt;
                let _ = tokio::time::timeout(Duration::from_secs(2), err.read_to_string(&mut why)).await;
            }
            let code = ended.ok().and_then(|status| status.code());
            return Err(format!("the SSH tunnel to {} ended as it opened{}: {}", spec.host, code.map(|c| format!(" (exit {c})")).unwrap_or_default(), said(&why)));
        }
        let carries = spec.leads_to(gateway).map(str::to_owned);
        let leads_to = carries.clone();
        if let Some(mut was) = self.open.lock().await.insert(spec.enrollment.clone(), OpenTunnel { child, gateway: carries }) {
            let _ = was.child.start_kill();
        }
        // The gateway moved while this one was being opened: whoever ends
        // the tunnels to where it was may have looked before this one was
        // there to be found, and looks again. Moved to no loopback port at
        // all counts too; a hub that keeps no gateway of its own has none
        // that moves.
        if leads_to.is_some() && self.kept_gateway_at().is_some_and(|now| leads_to != now) {
            self.gateway_moved();
        }
        // So too where it was opened without the gateway, and the gateway
        // came up meanwhile.
        if gateway.is_none() && self.places.upgrade().is_some_and(|places| Self::gateway_of(&places).is_some()) {
            self.gateway_ready();
        }
        Ok(())
    }

    /// Where on loopback the gateway the hub keeps is, or is to be once it
    /// is up (`Some(None)`: nowhere). `None`: it keeps none.
    fn kept_gateway_at(&self) -> Option<Option<String>> {
        self.places.upgrade().and_then(|places| places.sandbox_links_here().and_then(|links| links.kept_gateway_at()))
    }

    /// Waits until the server listens on the tunnel's port, while the
    /// tunnel holds: refused when it ends first (its port taken, say) or
    /// the server never listens in time.
    async fn await_listener(&self, spec: &TunnelSpec) -> Result<(), String> {
        use crate::sandbox_bin::Exec;
        let deadline = tokio::time::Instant::now() + LISTEN_WITHIN;
        let port = spec.remote_port.to_string();
        loop {
            if !self.tunnel_open(&spec.enrollment).await {
                let why = match self.open.lock().await.get_mut(&spec.enrollment) {
                    Some(open) => match open.child.stderr.take() {
                        Some(mut err) => {
                            use tokio::io::AsyncReadExt;
                            let mut said_text = String::new();
                            let _ = tokio::time::timeout(Duration::from_secs(2), err.read_to_string(&mut said_text)).await;
                            said_text
                        }
                        None => String::new(),
                    },
                    None => String::new(),
                };
                return Err(format!("the SSH tunnel to {} ended before the server listened on it: {}", spec.host, said(&why)));
            }
            match (OverSsh { spec, dir: &self.dir }).run(LISTENS, &[&port], None, LISTEN_LOOK).await {
                // Something listens there: the tunnel's own forward only
                // while the tunnel still holds (else another program has
                // the port, and the next look says the tunnel ended).
                Ok((Some(0), _, _)) if self.tunnel_open(&spec.enrollment).await => return Ok(()),
                Ok((Some(0), _, _)) => continue,
                Ok(_) => {}
                Err(why) => return Err(why),
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("the server never listened on the tunnel's port {}", spec.remote_port));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Ends the process of `enrollment`'s tunnel, if one is open; its
    /// address and host key are kept (a port tried again, a tunnel opened
    /// again with another forward).
    async fn stop_tunnel(&self, enrollment: &EnrollmentId) -> bool {
        let open = self.open.lock().await.remove(enrollment);
        let Some(OpenTunnel { mut child, .. }) = open else { return false };
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        true
    }

    /// The hub's gateway was moved to another port on loopback, or to none,
    /// another program having taken the one it had: told at once, and again by a tunnel opened
    /// meanwhile to where it was, for [`AgentNodes::looked_after`].
    pub fn gateway_moved(&self) {
        self.moved.notify_one();
    }

    /// The hub's gateway says it listens on loopback: a kept tunnel opened
    /// while it did not is opened anew with its forward at once, not a round
    /// later ([`AgentNodes::looked_after`]). Only tells: called with the
    /// gateway's keeper telling its observers, so it takes no lock and waits
    /// for nothing.
    pub fn gateway_ready(&self) {
        self.ready.notify_one();
    }

    /// A machine joined with a token, any machine's: where it is a server
    /// attached over SSH, its tunnel is told its node at once, not a round
    /// later ([`AgentNodes::looked_after`]). Only tells, as
    /// [`AgentNodes::gateway_ready`] does: the join waits for nothing.
    pub fn node_joined(&self) {
        self.joined.notify_one();
    }

    /// Whether a kept tunnel is open that leads to no gateway, and a round
    /// would have it lead to one: not that of a server still to join that
    /// has no port for a gateway, which is given one only once its node
    /// joined ([`AgentNodes::plan`]). Looked at between rounds: one a round
    /// is opening is there to be seen.
    async fn leads_nowhere(&self) -> bool {
        let _round = self.round.lock().await;
        let kept = self.kept();
        let mut to_join = HashSet::new();
        for (id, _) in self.open.lock().await.iter().filter(|(_, tunnel)| tunnel.gateway.is_none()) {
            match kept.get(id) {
                Some(spec) if spec.node.is_some() || spec.gateway_port.is_some() => return true,
                Some(_) => {
                    to_join.insert(id.clone());
                }
                None => {}
            }
        }
        self.any_joined(to_join).await
    }

    /// Whether a server's node joined that no round has noted on its kept
    /// tunnel yet. Looked at between rounds, as [`AgentNodes::leads_nowhere`]
    /// is; the record is read only while a kept tunnel has no node.
    async fn joined_unnoted(&self) -> bool {
        let _round = self.round.lock().await;
        self.any_joined(self.kept().into_values().filter(|spec| spec.node.is_none()).map(|spec| spec.enrollment).collect()).await
    }

    /// Whether a node joined with the token of any of `enrollments`, as the
    /// record says. One that cannot be read says none did: the next round
    /// due looks again.
    async fn any_joined(&self, enrollments: HashSet<EnrollmentId>) -> bool {
        if enrollments.is_empty() {
            return false;
        }
        let Some(places) = self.places.upgrade() else { return false };
        let read = places
            .record
            .read(move |store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.is_some_and(|w| w.enrollments.iter().any(|e| !e.joined.is_empty() && enrollments.contains(&e.id)))))
            .await;
        read.unwrap_or_else(|err| {
            eprintln!("pill-hub: whether an Agent-Managed server's node joined could not be read: {err}");
            false
        })
    }

    /// Ends every tunnel that leads to a gateway elsewhere than at `now`,
    /// where the hub's is or is to be. Another program has the port each
    /// still leads to, and would be sent its server's model requests.
    /// `true` when there was one: a round opens them anew.
    async fn end_tunnels_to_a_moved_gateway(&self, now: Option<&str>) -> bool {
        let mut ended = Vec::new();
        {
            let mut open = self.open.lock().await;
            let old: Vec<EnrollmentId> = open.iter().filter(|(_, tunnel)| tunnel.gateway.is_some() && tunnel.gateway.as_deref() != now).map(|(id, _)| id.clone()).collect();
            for mut tunnel in old.iter().filter_map(|id| open.remove(id)) {
                let _ = tunnel.child.start_kill();
                ended.push(tunnel.child);
            }
        }
        for child in &mut ended {
            let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        }
        !ended.is_empty()
    }

    /// Looks after the Agent-Managed nodes until it is dropped: a round
    /// ([`AgentNodes::tick`]) every [`UPKEEP_EVERY`], and one at once where
    /// the hub's gateway moved and a tunnel led to where it was. Those
    /// tunnels are ended first, whatever a round is waiting for. One at once
    /// too where the gateway came up and a tunnel leads to none, or a
    /// server's node joined; never for its coming up alone, nor for any
    /// other machine's join, which leave a round nothing to do. One that
    /// comes before it is due counts no node away ([`AWAY_ROUNDS`]).
    pub async fn looked_after(self: Arc<Self>) {
        let rounds = async {
            let mut ticker = tokio::time::interval(UPKEEP_EVERY);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                let due = tokio::select! {
                    _ = ticker.tick() => true,
                    () = self.wanted.notified() => false,
                };
                self.round(due).await;
            }
        };
        let moves = async {
            loop {
                self.moved.notified().await;
                let Some(now) = self.kept_gateway_at() else { continue };
                if self.end_tunnels_to_a_moved_gateway(now.as_deref()).await {
                    eprintln!("pill-hub: the gateway moved: the SSH tunnels that led to where it was are opened anew");
                    self.wanted.notify_one();
                }
            }
        };
        let comes_up = async {
            loop {
                self.ready.notified().await;
                if self.leads_nowhere().await {
                    self.wanted.notify_one();
                }
            }
        };
        let joins = async {
            loop {
                self.joined.notified().await;
                if self.joined_unnoted().await {
                    self.wanted.notify_one();
                }
            }
        };
        tokio::join!(rounds, moves, comes_up, joins);
    }

    /// Ends the tunnel of `enrollment`, if one is open, and forgets it, its
    /// address and its host key; how its attach stood is kept, for an
    /// attach that failed to say why ([`AgentNodes::close`] forgets that too).
    async fn end_tunnel(&self, enrollment: &EnrollmentId) -> bool {
        let ended = self.end_tunnel_keeping_host_key(enrollment).await;
        let _ = std::fs::remove_file(self.dir.join("known_hosts").join(enrollment.as_str()));
        ended
    }

    /// [`AgentNodes::end_tunnel`], its host key kept a while: for a server
    /// still to be tidied over SSH ([`CLEANUP`]).
    async fn end_tunnel_keeping_host_key(&self, enrollment: &EnrollmentId) -> bool {
        let ended = self.stop_tunnel(enrollment).await;
        self.change_kept(|all| {
            all.remove(enrollment);
        });
        ended
    }

    /// Closes the tunnel of `enrollment` and forgets everything of it.
    pub async fn close(&self, enrollment: &EnrollmentId) -> bool {
        let ended = self.end_tunnel(enrollment).await;
        Self::lock(&self.attaching).remove(enrollment);
        ended
    }

    /// Whether the tunnel of `enrollment` is open now.
    pub async fn tunnel_open(&self, enrollment: &EnrollmentId) -> bool {
        let mut open = self.open.lock().await;
        match open.get_mut(enrollment) {
            Some(open) => matches!(open.child.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Whether the tunnel of `enrollment`, open now, leads through to the
    /// hub's gateway at `gateway` too, or to none where that is none. One
    /// that does not is opened anew ([`AgentNodes::plan`]): opened again
    /// while the hub kept no gateway, or before its gateway moved to
    /// another port; or leading still to one that is gone, whose port
    /// another program may have by now.
    pub async fn tunnel_leads_to(&self, enrollment: &EnrollmentId, gateway: Option<&str>) -> bool {
        self.open.lock().await.get(enrollment).is_some_and(|open| open.gateway.as_deref() == gateway)
    }

    // ------------------------------------------------------------- attach

    /// Attaches a server over SSH once the record made its token: in the
    /// background, its stages in [`AgentNodes::attaching`]. The token goes
    /// to the server's node on its stdin alone.
    pub fn attach_ssh(self: &Arc<Self>, enrollment: EnrollmentId, managed: Option<AgentManagedNode>, ssh: AgentNodeSsh, token: String, now: Millis) {
        let attach = Attaching {
            enrollment: enrollment.clone(),
            label: managed.as_ref().map(|m| m.label.clone()).unwrap_or_default(),
            integration_id: managed.as_ref().map(|m| m.integration_id.clone()).unwrap_or_default(),
            host: ssh.host.clone(),
            project: managed.as_ref().and_then(|m| m.owner_project.clone()),
            thread: managed.as_ref().and_then(|m| m.owner_thread.clone()),
            stage: Stage::Connecting,
            why: None,
            at: now,
        };
        self.note_attaching(attach);
        let me = self.clone();
        tokio::spawn(async move {
            let project = managed.and_then(|m| m.owner_project);
            let mut joining = None;
            if let Err(why) = me.attach_now(&enrollment, project, &ssh, &token, now, &mut joining).await {
                // Failed at any stage: its tunnel ended and its address
                // forgotten, how it failed kept. Failed once its node's
                // start was run: the server is tidied (its host key
                // forgotten after), as one let go is; else its host key
                // goes now.
                match joining {
                    Some(spec) => {
                        me.end_tunnel_keeping_host_key(&enrollment).await;
                        me.stage(&enrollment, Stage::Failed, Some(why));
                        me.tidy(spec).await;
                    }
                    None => {
                        me.end_tunnel(&enrollment).await;
                        me.stage(&enrollment, Stage::Failed, Some(why));
                    }
                }
            }
        });
    }

    /// Notes an attach under way, as [`AgentNodes::attach_ssh`] does, with
    /// nothing dialled: for tests.
    #[cfg(test)]
    fn attach_ssh_noted(&self, row: &Enrollment) {
        let managed = row.agent_managed.as_ref();
        let attach = Attaching {
            enrollment: row.id.clone(),
            label: managed.map(|m| m.label.clone()).unwrap_or_default(),
            integration_id: managed.map(|m| m.integration_id.clone()).unwrap_or_default(),
            host: managed.and_then(|m| m.host_display.clone()).unwrap_or_default(),
            project: managed.and_then(|m| m.owner_project.clone()),
            thread: managed.and_then(|m| m.owner_thread.clone()),
            stage: Stage::Connecting,
            why: None,
            at: row.made_at,
        };
        self.note_attaching(attach);
    }

    /// Whether `project` may dial the server at `dial`:`port` to attach it
    /// at `now`, noted if so: once every [`ATTACH_DIAL_EVERY`] at most, the
    /// same for every server, an IPv4 address the same however it is
    /// written. A dial is held off by one within the minute either side of
    /// `now`: attaches that read the clock before resolving their host may
    /// come here out of order, an earlier `now` after a later one, and never
    /// clear it; a clock gone back a minute or more forgets it.
    fn may_dial(&self, project: &ProjectId, dial: IpAddr, port: u16, now: Millis) -> bool {
        let dial = dial.to_canonical();
        let mut dialled = Self::lock(&self.dialled);
        dialled.retain(|_, at| now.abs_diff(*at) < ATTACH_DIAL_EVERY.unsigned_abs());
        match dialled.entry((project.clone(), dial, port)) {
            std::collections::hash_map::Entry::Occupied(_) => false,
            std::collections::hash_map::Entry::Vacant(free) => {
                free.insert(now);
                true
            }
        }
    }

    /// Fails an attach: the hub's log is told what the server said, the
    /// thread only its kind (`what`: the stage it failed at).
    fn failed(&self, host: &str, what: &str, raw: &str) -> String {
        eprintln!("pill-hub: an Agent-Managed node could not be attached at {host}: {what}: {}", said(raw));
        format!("{what}: {}", why_class(raw))
    }

    /// Puts `pill-node` on the server, opens its tunnel and starts its node.
    /// Once its node's start ([`JOIN`]) was run, `joining` holds its tunnel's
    /// spec: a failure after that leaves something on the server to tidy.
    async fn attach_now(self: &Arc<Self>, enrollment: &EnrollmentId, project: Option<ProjectId>, ssh: &AgentNodeSsh, token: &str, now: Millis, joining: &mut Option<TunnelSpec>) -> Result<(), String> {
        let places = self.places.upgrade().ok_or("the hub is stopping")?;
        let project = project.ok_or("the attach names no project")?;
        let host = ssh.host.trim().to_owned();
        let port = ssh.port.unwrap_or(22);
        let dial = resolve(&host, port).await.map_err(|raw| {
            eprintln!("pill-hub: an Agent-Managed node could not be attached at {host}: {}", said(&raw));
            format!("the server could not be dialled: {NOT_DIALLED}")
        })?;
        // At most one dial a minute per project and server, whoever's it is.
        if !self.may_dial(&project, dial, port, now) {
            eprintln!("pill-hub: an Agent-Managed node was not attached at {host}: its project's attaches dialled it less than a minute ago");
            return Err(format!("the server was not dialled: {DIALLED_TOO_SOON}"));
        }
        // A server another project's node is attached at is that
        // project's: never taken over by naming it, nor told of to a
        // thread. It is dialled as any attach is (held to the host key this
        // attach gives), then let be: a dial that fails says why as any
        // would; one that answers reads as a server that did not let this
        // project's key in (as it would not, its key being another's). The
        // same stage, words and dial either way, the hub's log alone saying
        // whose it is.
        let taken = self.kept().into_values().any(|spec| spec.project != project && spec.port == port && spec.is_at(dial, &host));
        self.project_key(&project).await.map_err(|raw| self.failed(&host, "the hub could not make the project's key", &raw))?;
        let to = places.nodes_at.get().map(|at| tunnel_target(*at)).ok_or("the hub takes no nodes yet")?;
        let mut spec = TunnelSpec {
            enrollment: enrollment.clone(),
            node: None,
            project,
            host: host.clone(),
            dial: dial.to_string(),
            port,
            user: ssh.user.clone().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| "root".into()),
            host_key: ssh.host_key.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(|k| k.split_whitespace().take(2).collect::<Vec<_>>().join(" ")),
            remote_port: remote_port(enrollment, 0, "nodes"),
            gateway_port: None,
        };
        // Its host key held to from the very first dial.
        self.prepare_known_hosts(&spec).map_err(|raw| self.failed(&host, "the hub could not keep the server's host key", &raw))?;
        // Its `pill-node`, of the hub's release.
        self.stage(enrollment, Stage::Installing, None);
        if taken {
            return Err(match crate::sandbox_bin::probe(&OverSsh { spec: &spec, dir: &self.dir }).await {
                Ok(_) => {
                    eprintln!("pill-hub: an Agent-Managed node could not be attached at {host}: another project's node is attached there (told as a key refusal)");
                    format!("{INSTALL_FAILED}: {}", why_class(KEY_REFUSED))
                }
                Err(raw) => {
                    eprintln!("pill-hub: an Agent-Managed node could not be attached at {host}: another project's node is attached there, and its dial failed as any would");
                    self.failed(&host, INSTALL_FAILED, &raw)
                }
            });
        }
        let (arch, sent) = crate::sandbox_bin::ensure_over(&OverSsh { spec: &spec, dir: &self.dir }, &places).await.map_err(|raw| self.failed(&host, INSTALL_FAILED, &raw))?;
        eprintln!("pill-hub: pill-node was put on Agent-Managed server {host} ({arch}, {sent} bytes sent)");
        // The tunnel back to the hub, on a port the server has free, and
        // listened on before its node is started.
        self.stage(enrollment, Stage::Tunneling, None);
        Self::await_gateway(&places).await;
        let mut opened = Err(String::new());
        for try_ in 0..PORT_TRIES {
            let gateway = Self::gateway_of(&places);
            spec.remote_port = remote_port(enrollment, try_, "nodes");
            spec.gateway_port = gateway.as_ref().map(|_| remote_port(enrollment, try_, "gateway"));
            opened = match self.open_tunnel(&spec, &to, gateway.as_deref()).await {
                Ok(()) => self.await_listener(&spec).await,
                Err(why) => Err(why),
            };
            if opened.is_ok() {
                break;
            }
            // Another port: the host key seen first is held to still.
            self.stop_tunnel(enrollment).await;
        }
        opened.map_err(|raw| self.failed(&host, "the tunnel could not be opened", &raw))?;
        self.change_kept(|all| {
            all.insert(spec.enrollment.clone(), spec.clone());
        });
        // Its node, joining through the tunnel.
        use crate::sandbox_bin::Exec;
        *joining = Some(spec.clone());
        let joined = OverSsh { spec: &spec, dir: &self.dir }.run(JOIN, &[&spec.hub_address()], Some(format!("{token}\n").into_bytes()), JOIN_WITHIN).await;
        match joined {
            Ok((Some(0), _, _)) => {}
            Ok((_, _, err)) | Err(err) => return Err(self.failed(&host, "its node could not be started", &err)),
        }
        self.stage(enrollment, Stage::Joining, None);
        Ok(())
    }

    // ------------------------------------------------------------- detach

    /// The enrollment whose token `node` joined with.
    fn enrollment_of(workspace: &Workspace, node: &NodeId) -> Option<EnrollmentId> {
        workspace.enrollments.iter().find(|e| e.agent_managed.is_some() && e.joined.iter().any(|j| j == node.as_str())).map(|e| e.id.clone())
    }

    /// `node` was detached or revoked: its tunnel is closed and forgotten
    /// at once; its server is tidied in the background ([`CLEANUP`]: its
    /// node's own process ended, its boot line removed) and its host key
    /// forgotten after, so a detach never waits on the server.
    pub async fn let_go(self: &Arc<Self>, record: &Record, node: &NodeId) {
        let _one = self.upkeep.lock().await;
        let enrollment = match self.kept().into_values().find(|spec| spec.node.as_ref() == Some(node)) {
            Some(spec) => Some(spec.enrollment),
            None => {
                let id = node.clone();
                record.read(move |store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| Self::enrollment_of(&w, &id)))).await.ok().flatten()
            }
        };
        let _tidy = self.let_go_of(node, enrollment).await;
    }

    /// [`AgentNodes::let_go`] once it knows the token `node` joined with
    /// (`enrollment`), under the upkeep lock: its tunnel is found by that
    /// token, so one let go before a round noted its node on it is closed
    /// and its server tidied all the same. The tidy, in the background, is
    /// answered (for tests).
    async fn let_go_of(self: &Arc<Self>, node: &NodeId, enrollment: Option<EnrollmentId>) -> Option<tokio::task::JoinHandle<()>> {
        let kept = enrollment.as_ref().and_then(|enrollment| self.kept().remove(enrollment));
        Self::lock(&self.away).remove(node);
        if let Some(enrollment) = enrollment {
            // Its host key kept either way: with its spec, for the tidy
            // that forgets it after; without one, whoever took its spec
            // (a round that retired it, an attach that failed after its
            // start) has a tidy of its own queued that writes the key
            // again, dials, then forgets it: deleting it here could do so
            // as that tidy's ssh reads it.
            let ended = self.end_tunnel_keeping_host_key(&enrollment).await;
            Self::lock(&self.attaching).remove(&enrollment);
            if ended {
                eprintln!("pill-hub: the SSH tunnel of Agent-Managed node {node} was closed");
            }
        }
        if let Some(nodes) = self.places.upgrade().as_ref().and_then(|p| p.nodes.get()) {
            nodes.set_node_address(node, None);
        }
        let spec = kept?;
        let me = self.clone();
        Some(tokio::spawn(async move { me.tidy(spec).await }))
    }

    /// Tidies a server its node was let go from ([`CLEANUP`]), best effort,
    /// then forgets its host key.
    async fn tidy(&self, spec: TunnelSpec) {
        use crate::sandbox_bin::Exec;
        // Its host key written again where one was given: a detach may
        // have forgotten it since this tidy was planned.
        if let Err(why) = self.prepare_known_hosts(&spec) {
            eprintln!("pill-hub: Agent-Managed server {} could not be held to its host key to be tidied: {why}", spec.host);
        }
        match (OverSsh { spec: &spec, dir: &self.dir }).run(CLEANUP, &[], None, TIDY_WITHIN).await {
            Ok((Some(0), _, _)) => eprintln!("pill-hub: Agent-Managed server {} was tidied: its node stopped, its boot line removed", spec.host),
            Ok((_, _, err)) | Err(err) => eprintln!("pill-hub: Agent-Managed server {} could not be tidied (it may be gone): {}", spec.host, said(&err)),
        }
        let _ = std::fs::remove_file(spec.known_hosts(&self.dir));
    }

    // ------------------------------------------------------------- rounds

    /// An attach over SSH failed after it was under way: how it stands
    /// says why (`why`), made from its token's row when this hub has no
    /// note of it (one it never carried on, or before it restarted).
    fn fail_attach(&self, enrollment: &EnrollmentId, row: Option<&Enrollment>, why: &str) {
        let mut attaching = Self::lock(&self.attaching);
        if let Some(attach) = attaching.get_mut(enrollment) {
            attach.stage = Stage::Failed;
            attach.why = Some(why.to_owned());
            return;
        }
        let Some((row, managed)) = row.and_then(|e| e.agent_managed.as_ref().map(|m| (e, m))) else { return };
        attaching.insert(
            enrollment.clone(),
            Attaching {
                enrollment: enrollment.clone(),
                label: managed.label.clone(),
                integration_id: managed.integration_id.clone(),
                host: managed.host_display.clone().unwrap_or_default(),
                project: managed.owner_project.clone(),
                thread: managed.owner_thread.clone(),
                stage: Stage::Failed,
                why: Some(why.to_owned()),
                at: row.made_at,
            },
        );
    }

    /// Attaches over SSH the record took that this hub never carried on
    /// (it stopped between the record making the token and the hub
    /// dialling, or before it kept the tunnel): the token was given to
    /// nobody and went with it, so nothing would ever join. Each is said to
    /// have failed once seen so two rounds running, never one the hub is
    /// just starting: lost ([`LOST`]) while its token was still good at
    /// `now`, else as one whose node never joined.
    fn note_lost(&self, enrollments: &[Enrollment], kept: &BTreeMap<EnrollmentId, TunnelSpec>, now: Millis) {
        let known: HashSet<EnrollmentId> = Self::lock(&self.attaching).keys().cloned().collect();
        let lost: HashSet<EnrollmentId> = enrollments
            .iter()
            .filter(|e| !e.revoked && e.joined.is_empty() && e.agent_managed.as_ref().is_some_and(|m| m.transport == AgentManagedTransport::SshTunnel))
            .filter(|e| !kept.contains_key(&e.id) && !known.contains(&e.id))
            .map(|e| e.id.clone())
            .collect();
        let mut suspect = Self::lock(&self.suspect);
        let sure: Vec<EnrollmentId> = lost.intersection(&suspect).cloned().collect();
        *suspect = lost.into_iter().filter(|id| !sure.contains(id)).collect();
        drop(suspect);
        for id in sure {
            let row = enrollments.iter().find(|e| e.id == id);
            let why = if row.is_some_and(|e| e.usable(now).is_ok()) { LOST } else { NEVER_JOINED };
            eprintln!("pill-hub: an Agent-Managed attach ({id}) was lost as the hub stopped: its token went with it");
            self.fail_attach(&id, row, why);
        }
    }

    /// Whether the hub keeps a gateway that is there, or is to be.
    fn gateway_expected(places: &Places) -> bool {
        places.sandbox_links_here().is_some_and(|links| links.gateway_expected())
    }

    /// The hub's gateway on its loopback, as a server's tunnel reaches it.
    fn gateway_of(places: &Places) -> Option<String> {
        places.sandbox_links_here().and_then(|links| links.gateway_base().ok()).and_then(|base| gateway_target(&base))
    }

    /// Waits for the hub's gateway to say it listens, where it is starting,
    /// for at most [`GATEWAY_WITHIN`].
    async fn await_gateway(places: &Places) {
        let by = tokio::time::Instant::now() + GATEWAY_WITHIN;
        while Self::gateway_of(places).is_none() && Self::gateway_expected(places) && tokio::time::Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// One round that is due ([`AgentNodes::round`]).
    pub async fn tick(self: &Arc<Self>) {
        self.round(true).await;
    }

    /// One round: a node attached by a thread since archived or removed is
    /// detached, unless it was attached to be kept; each kept tunnel is
    /// told its node once it joined, and is kept while its node's row is
    /// attached (or, not joined yet, while its token may still be used,
    /// failing as "never joined" after); one that ended is opened again;
    /// its node is told the gateway's address through it while the hub
    /// keeps one; and a node away for [`AWAY_ROUNDS`] rounds with its
    /// tunnel up is started again. Only a round `due` counts for that: one
    /// for a gateway or a join may come seconds after the last, and several
    /// in a row, while a node is but briefly away. Planned under the upkeep
    /// lock, carried out after it: a detach never waits behind a server's
    /// SSH.
    async fn round(self: &Arc<Self>, due: bool) {
        let Some(places) = self.places.upgrade() else { return };
        // Taken before the gateway is waited for: its coming up meanwhile
        // is looked at once this round has opened the tunnels anew
        // ([`AgentNodes::leads_nowhere`]), never to want another for them.
        let _round = self.round.lock().await;
        // With no tunnel kept, none is to lead to it: nothing to wait for.
        if !self.kept().is_empty() {
            Self::await_gateway(&places).await;
        }
        let mut plan = {
            let _one = self.upkeep.lock().await;
            self.plan(&places, due).await
        };
        for spec in std::mem::take(&mut plan.tidy) {
            let me = self.clone();
            tokio::spawn(async move { me.tidy(spec).await });
        }
        self.carry_out(&plan).await;
        for node in plan.detach {
            let command = Command::AgentNodeDetach(AgentNodeDetach { node: node.clone() });
            match places.record.hub(format!("agent-node-gone:{node}"), command).await {
                Ok(_) => self.let_go(&places.record, &node).await,
                Err(err) => eprintln!("pill-hub: Agent-Managed node {node} of an archived thread was not detached: {err}"),
            }
        }
    }

    /// [`AgentNodes::round`]'s plan, under its lock: only what is quick (the
    /// record read, the kept tunnels, a tunnel closed) is done here.
    async fn plan(&self, places: &Places, due: bool) -> Plan {
        #[cfg(test)]
        self.rounds.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut plan = Plan::default();
        let (workspace, nodes, threads) = match places
            .record
            .read(|store| {
                let nodes: Vec<Node> = store.all::<Node>()?.into_iter().filter(|n| n.agent_managed.is_some()).collect();
                let mut threads: HashMap<ThreadId, Option<Thread>> = HashMap::new();
                for owner in nodes.iter().filter(|n| !n.revoked).filter_map(|n| n.agent_managed.as_ref().and_then(|m| m.owner_thread.clone())) {
                    let row = store.find::<Thread>(owner.as_str())?;
                    threads.insert(owner, row);
                }
                Ok((store.find::<Workspace>(WORKSPACE_KEY)?, nodes, threads))
            })
            .await
        {
            Ok(read) => read,
            Err(err) => {
                eprintln!("pill-hub: the Agent-Managed nodes could not be read: {err}");
                return plan;
            }
        };
        let Some(workspace) = workspace else { return plan };
        let now = places.record.now();
        // Its thread gone or archived: detached, unless kept.
        for node in nodes.iter().filter(|n| !n.revoked) {
            let Some(managed) = &node.agent_managed else { continue };
            if managed.persistent {
                continue;
            }
            let Some(owner) = &managed.owner_thread else { continue };
            let gone = match threads.get(owner) {
                Some(Some(row)) => row.state == ThreadState::Archived,
                Some(None) => true,
                None => false,
            };
            if gone {
                plan.detach.push(node.id.clone());
            }
        }
        let kept = self.kept();
        self.note_lost(&workspace.enrollments, &kept, now);
        let Some(to) = places.nodes_at.get().map(|at| tunnel_target(*at)) else { return plan };
        plan.to = Some(to);
        plan.gateway = Self::gateway_of(places);
        plan.gateway_awaited = plan.gateway.is_none() && Self::gateway_expected(places);
        let online: HashSet<NodeId> = places.nodes.get().map(|n| n.online()).unwrap_or_default();
        for (enrollment, mut spec) in kept {
            // Its node, once it joined: kept by it from then on, its attach
            // done.
            let just_joined = spec.node.is_none();
            if just_joined {
                let row = workspace.enrollments.iter().find(|e| e.id == enrollment);
                match row.and_then(|e| e.joined.first()).and_then(|id| id.parse::<NodeId>().ok()) {
                    Some(node) => {
                        spec.node = Some(node);
                        let kept = spec.clone();
                        self.change_kept(|all| {
                            all.insert(kept.enrollment.clone(), kept);
                        });
                        Self::lock(&self.attaching).remove(&enrollment);
                    }
                    // Not joined yet, its token still usable: its tunnel is
                    // kept open (opened again after the hub restarted or it
                    // dropped), so its node can still join through it. One
                    // that leads to a gateway that is gone or elsewhere, or
                    // to none though it has a port for the one there is, is
                    // opened anew, as a joined node's is below. One with no
                    // port for a gateway is given one once its node joined.
                    None if row.is_some_and(|e| e.usable(now).is_ok()) => {
                        if !self.tunnel_open(&enrollment).await {
                            plan.reopen.push(spec);
                        } else if !self.tunnel_leads_to(&enrollment, spec.leads_to(plan.gateway.as_deref())).await {
                            self.stop_tunnel(&enrollment).await;
                            plan.reopen.push(spec);
                        }
                        continue;
                    }
                    // Never joined in time: its tunnel goes, its attach says
                    // why, and its server is tidied (its node was started).
                    None => {
                        self.end_tunnel_keeping_host_key(&enrollment).await;
                        self.fail_attach(&enrollment, row, NEVER_JOINED);
                        plan.tidy.push(spec);
                        continue;
                    }
                }
            }
            let Some(node) = spec.node.clone() else { continue };
            // Attached while its row is: by its node, never by its token,
            // which is kept only so long.
            if !nodes.iter().any(|n| n.id == node && !n.revoked) {
                // Revoked or gone: its tunnel goes and its server is tidied.
                self.end_tunnel_keeping_host_key(&enrollment).await;
                Self::lock(&self.attaching).remove(&enrollment);
                plan.tidy.push(spec);
                Self::lock(&self.away).remove(&node);
                if let Some(nodes) = places.nodes.get() {
                    nodes.set_node_address(&node, None);
                }
                continue;
            }
            // The gateway: led to through the tunnel while the hub keeps
            // one (a tunnel made before it had one is opened anew with the
            // forward), and the node told so; none now, the node goes back
            // to the hub's own address. One only starting changes nothing.
            let (needs_port, address) = gateway_plan(&spec, plan.gateway.as_deref(), plan.gateway_awaited);
            if let Some(nodes) = places.nodes.get() {
                nodes.set_node_address(&node, address);
            }
            if let Some(port) = needs_port {
                spec.gateway_port = Some(port);
                let kept = spec.clone();
                self.change_kept(|all| {
                    all.insert(kept.enrollment.clone(), kept);
                });
                self.stop_tunnel(&enrollment).await;
                plan.reopen.push(spec);
                continue;
            }
            if !self.tunnel_open(&enrollment).await {
                plan.reopen.push(spec);
                continue;
            }
            // Open, but opened again while the hub kept no gateway, or
            // while it was at another port: opened anew with its forward,
            // as one made before it had one is. Or leading to a gateway
            // that is gone, or has not come up in the time a round waits
            // for one: opened anew without it, since another program may
            // have its port, and would be sent the node's model requests.
            if !self.tunnel_leads_to(&enrollment, plan.gateway.as_deref()).await {
                self.stop_tunnel(&enrollment).await;
                plan.reopen.push(spec);
                continue;
            }
            // Away with its tunnel up (its server restarted, say): started
            // again after a while. Not one first seen to have joined: its
            // line may not be up yet.
            if just_joined || online.contains(&node) {
                Self::lock(&self.away).remove(&node);
                continue;
            }
            if !due {
                continue;
            }
            let rounds = {
                let mut away = Self::lock(&self.away);
                let rounds = away.entry(node.clone()).or_insert(0);
                *rounds += 1;
                *rounds
            };
            if rounds >= AWAY_ROUNDS {
                Self::lock(&self.away).insert(node.clone(), 0);
                plan.restart.push((node, spec));
            }
        }
        plan
    }

    /// What a round planned that takes a server's SSH: run outside the
    /// upkeep lock. A tunnel opened again for a node let go meanwhile is
    /// ended at once; a node let go is never started again; nor is a node
    /// this round detaches ([`Plan::detach`]) opened or started again.
    async fn carry_out(&self, plan: &Plan) {
        let Some(to) = &plan.to else { return };
        let detaching = |spec: &TunnelSpec| spec.node.as_ref().is_some_and(|node| plan.detach.contains(node));
        for spec in plan.reopen.iter().filter(|spec| !detaching(spec)) {
            match self.open_tunnel(spec, to, plan.gateway.as_deref()).await {
                Ok(()) => {
                    let _one = self.upkeep.lock().await;
                    if !self.kept().contains_key(&spec.enrollment) {
                        self.stop_tunnel(&spec.enrollment).await;
                    }
                }
                Err(why) => eprintln!("pill-hub: the SSH tunnel to Agent-Managed server {} could not be opened again: {why}", spec.host),
            }
        }
        use crate::sandbox_bin::Exec;
        for (node, spec) in &plan.restart {
            if plan.detach.contains(node) || !self.kept().contains_key(&spec.enrollment) {
                continue;
            }
            match (OverSsh { spec, dir: &self.dir }).run(RESTART, &[&spec.hub_address()], None, JOIN_WITHIN).await {
                Ok((Some(0), _, _)) => eprintln!("pill-hub: Agent-Managed node {node} was away: started again on {}", spec.host),
                Ok((_, _, err)) | Err(err) => eprintln!("pill-hub: Agent-Managed node {node} could not be started again on {}: {}", spec.host, said(&err)),
            }
        }
    }
}

/// What one round of upkeep does once its lock is let go.
#[derive(Default)]
struct Plan {
    /// Nodes whose attaching thread is archived or gone.
    detach: Vec<NodeId>,
    /// Tunnels to open again: ended, or to be made anew with a forward.
    reopen: Vec<TunnelSpec>,
    /// Nodes away with their tunnels up, to start again.
    restart: Vec<(NodeId, TunnelSpec)>,
    /// The hub's nodes port as a tunnel reaches it.
    to: Option<String>,
    /// The hub's gateway as a tunnel reaches it, while it keeps one.
    gateway: Option<String>,
    /// The hub keeps one that is starting, and has not said it listens.
    gateway_awaited: bool,
    /// Servers whose tunnels this round retired (their nodes revoked, or
    /// never joined), to tidy in the background ([`CLEANUP`]).
    tidy: Vec<TunnelSpec>,
}

/// How a joined node's tunnel stands with the hub's gateway (`gateway`,
/// as [`gateway_target`] gives it) now: the server port its tunnel needs
/// for it, when the hub keeps a gateway and the tunnel was made with no
/// forward to one; and the address its node is told to reach models by
/// (none while the hub keeps no gateway: its own address again). While the
/// gateway is only starting (`awaited`), the node keeps the address it has
/// through its tunnel: the hub's own is most often its loopback, which on
/// the server is the server's.
pub fn gateway_plan(spec: &TunnelSpec, gateway: Option<&str>, awaited: bool) -> (Option<u16>, Option<String>) {
    if gateway.is_none() {
        return (None, spec.gateway_address().filter(|_| awaited));
    }
    match spec.gateway_port {
        Some(port) => (None, Some(format!("http://127.0.0.1:{port}"))),
        None => {
            let port = remote_port(&spec.enrollment, 0, "gateway");
            (Some(port), Some(format!("http://127.0.0.1:{port}")))
        }
    }
}

// ------------------------------------------------------------- reads

/// One Agent-Managed node, as `agent_node_list` and `places.list` show it.
pub fn node_json(node: &Node, managed: &AgentManagedNode, up: bool, running_threads: u32) -> Value {
    json!({
        "id": node.id,
        "label": managed.label,
        "name": node.name,
        "integration_id": managed.integration_id,
        "integration_name": managed.integration_name,
        "profile_id": managed.profile_id,
        "external_id": managed.external_id,
        "host_display": managed.host_display,
        "os": node.os,
        "capacity": node.capacity,
        "owner_project": managed.owner_project,
        "owner_thread": managed.owner_thread,
        "transport": managed.transport,
        "persistent": managed.persistent,
        "state": node.state,
        "up": up,
        "last_seen": node.last_seen,
        "running_threads": running_threads,
        "created_at": managed.created_at,
        "target": format!("node:{}", node.id),
    })
}

/// Each node's liveness as the hub sees it now: connected, and how many
/// turns its last heartbeat said run there.
pub type Live = HashMap<NodeId, (bool, u32)>;

fn live_of(places: Option<&Places>) -> Live {
    places
        .and_then(|p| p.nodes.get())
        .map(|nodes| nodes.list().into_iter().map(|report| (report.id, (report.now.connected, report.now.heartbeat.map_or(0, |beat| beat.running)))).collect())
        .unwrap_or_default()
}

/// The Agent-Managed nodes attached now (not revoked), grouped by the
/// integration they were made through, each group with how many are
/// active: no group for an integration with none. `shown` says which a
/// reader may see.
pub fn grouped(nodes: &[Node], live: &Live, shown: &dyn Fn(&AgentManagedNode) -> bool) -> Vec<Value> {
    let mut groups: BTreeMap<(String, String), Vec<Value>> = BTreeMap::new();
    for node in nodes.iter().filter(|n| !n.revoked) {
        let Some(managed) = node.agent_managed.as_ref().filter(|m| shown(m)) else { continue };
        let (up, running) = live.get(&node.id).copied().unwrap_or((false, 0));
        groups.entry((managed.integration_id.clone(), managed.integration_name.clone())).or_default().push(node_json(node, managed, up, running));
    }
    groups
        .into_iter()
        .map(|((id, name), nodes)| json!({ "integration_id": id, "integration_name": name, "active_count": nodes.len(), "nodes": nodes }))
        .collect()
}

/// Whose Agent-Managed nodes a reader sees: every one (the member, the
/// hub), its own project's (a thread whose work is wholly that project's,
/// every side of it), or none (anyone else).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Seer {
    All,
    Project(ProjectId),
    Nothing,
}

impl Seer {
    pub(crate) fn sees(&self, managed: &AgentManagedNode) -> bool {
        match self {
            Seer::All => true,
            Seer::Project(project) => managed.owner_project.as_ref() == Some(project),
            Seer::Nothing => false,
        }
    }
}

/// Whose Agent-Managed nodes `actor` sees, read in `store`.
pub(crate) fn seer_of(store: &pill_record::SqliteStore, actor: &Actor) -> Result<Seer, pill_record::StoreError> {
    let thread = match actor {
        Actor::Member { .. } | Actor::Hub => return Ok(Seer::All),
        Actor::Thread { thread } => thread,
        Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. } => return Ok(Seer::Nothing),
    };
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Seer::Nothing) };
    if row.contact_conversation() {
        return Ok(Seer::Nothing);
    }
    let reaching = crate::reach::reaching(store, &row)?;
    Ok(match reaching.own.project.clone() {
        Some(project) if reaching.sides().all(|side| side.project.as_ref() == Some(&project)) => Seer::Project(project),
        _ => Seer::Nothing,
    })
}

/// `agent_node.list`: the Agent-Managed nodes of the calling thread's
/// project (every one, to the member), the attaches over SSH under way or
/// failed, and the calling project's public key to let in on a server
/// attached over SSH.
pub async fn read(record: &Record, places: Option<&Places>, actor: &Actor) -> Result<Value, String> {
    if matches!(actor, Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. }) {
        return Err("the Agent-Managed nodes are listed to a thread of their project or the member".into());
    }
    let asked = actor.clone();
    let (nodes, seer) = record
        .read(move |store| {
            let seer = seer_of(store, &asked)?;
            let nodes: Vec<Node> = store.all::<Node>()?.into_iter().filter(|n| n.agent_managed.is_some() && !n.revoked).collect();
            Ok((nodes, seer))
        })
        .await
        .map_err(|err| err.to_string())?;
    if seer == Seer::Nothing {
        return Ok(json!({ "nodes": [], "attaching": [], "note": "only a thread of a project has Agent-Managed nodes" }));
    }
    let live = live_of(places);
    let list: Vec<Value> = nodes
        .iter()
        .filter_map(|node| node.agent_managed.as_ref().filter(|m| seer.sees(m)).map(|m| (node, m)))
        .map(|(node, m)| {
            let (up, running) = live.get(&node.id).copied().unwrap_or((false, 0));
            node_json(node, m, up, running)
        })
        .collect();
    let project = match &seer {
        Seer::Project(project) => Some(project.clone()),
        _ => None,
    };
    let agents = places.map(|p| p.agent_nodes.clone());
    let attaching = agents.as_ref().map(|a| a.attaching(project.as_ref())).unwrap_or_default();
    let mut answer = json!({ "nodes": list, "attaching": attaching });
    // Only the calling project's key: one server one project's agent let
    // it in on opens to no other project.
    if let (Some(agents), Some(project)) = (agents, &project) {
        match agents.public_key(project).await {
            Ok(key) => answer["hub_ssh_public_key"] = json!(key),
            Err(why) => answer["hub_ssh_public_key_error"] = json!(why),
        }
    }
    answer["how"] = json!("Put `hub_ssh_public_key` in the server's authorized keys before `agent_node_attach`. Run a thread there with `thread_create` and `target: \"node:<id>\"` from this project; detach with `agent_node_detach`, then delete the server with its integration's CLI.");
    Ok(answer)
}

/// `places.list`'s `agent_managed_sandboxes`: the Agent-Managed nodes the
/// reader may see, grouped by integration (`grouped`). The member sees
/// every one; a thread whose work is wholly one project's, that project's
/// alone; anyone else none.
pub async fn for_places_list(record: &Record, places: Option<&Places>, actor: &Actor) -> Value {
    let asked = actor.clone();
    let read = record
        .read(move |store| {
            let nodes: Vec<Node> = store.all::<Node>()?.into_iter().filter(|n| n.agent_managed.is_some() && !n.revoked).collect();
            if nodes.is_empty() {
                return Ok((nodes, Seer::Nothing));
            }
            Ok((nodes, seer_of(store, &asked)?))
        })
        .await;
    let Ok((nodes, seer)) = read else { return json!([]) };
    json!(grouped(&nodes, &live_of(places), &|m: &AgentManagedNode| seer.sees(m)))
}

/// The cloud-init snippet an `outbound_join` attach is answered with: the
/// hub's install line, then its node started in the background with the
/// token on its stdin.
pub fn cloud_init(install: &str, join: &str) -> String {
    let quoted = |line: &str| format!("\"{}\"", line.replace('\\', "\\\\").replace('"', "\\\""));
    format!("#cloud-config\nruncmd:\n  - [sh, -c, {}]\n  - [sh, -c, {}]\n", quoted(install), quoted(&format!("({join}) > /var/log/pill-node-join.log 2>&1 < /dev/null &")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test at a time names the `ssh` the hub runs (`PILL_HUB_SSH`).
    #[cfg(unix)]
    static SSH_NAMED: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn spec() -> TunnelSpec {
        TunnelSpec {
            enrollment: "enr_01JD0000000000000000000001".parse().unwrap(),
            node: None,
            project: "prj_01JD0000000000000000000001".parse().unwrap(),
            host: "web-1.example.com".into(),
            dial: "203.0.113.7".into(),
            port: 2222,
            user: "root".into(),
            host_key: None,
            remote_port: 31_000,
            gateway_port: Some(32_000),
        }
    }

    #[test]
    fn a_word_is_quoted_so_its_shell_reads_it_back_unchanged() {
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(quote("it's"), "'it'\\''s'");
        assert_eq!(quote("$(rm -rf /); `x`"), "'$(rm -rf /); `x`'");
        let out = std::process::Command::new("sh").arg("-c").arg(format!("printf '%s' {}", quote("a 'b' $c \"d\" \\e"))).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "a 'b' $c \"d\" \\e");
    }

    /// Every dial reads no configuration of the hub user's, never prompts,
    /// holds to the project's key alone with no agent, forwards nothing but
    /// the tunnel's and opens no control socket; its host is the address
    /// resolved, its known hosts its own under an alias.
    #[test]
    fn every_dial_is_held_to_the_projects_key_and_nothing_of_the_hub_users_setup() {
        let dir = Path::new("/data/agent managed");
        let args = spec().exec_args(dir, "echo hi", &["x y"]);
        assert_eq!(&args[..2], ["-F", "/dev/null"], "no ssh_config of the hub user's");
        let joined = args.join(" ");
        for wanted in [
            "BatchMode=yes",
            "ConnectTimeout=15",
            "StrictHostKeyChecking=accept-new",
            "IdentitiesOnly=yes",
            "IdentityAgent=none",
            "IdentityFile=\"/data/agent managed/prj_01JD0000000000000000000001/id_ed25519\"",
            "UserKnownHostsFile=\"/data/agent managed/known_hosts/enr_01JD0000000000000000000001\"",
            "HostKeyAlias=enr_01JD0000000000000000000001",
            "PasswordAuthentication=no",
            "ForwardAgent=no",
            "ForwardX11=no",
            "PermitLocalCommand=no",
            "ControlMaster=no",
            "ControlPath=none",
        ] {
            assert!(joined.contains(wanted), "{wanted} in {joined}");
        }
        assert!(!joined.contains("ClearAllForwardings"), "it would clear the tunnel's own -R too");
        let at = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(args[at + 1], "203.0.113.7", "the address resolved, never the name");
        assert_eq!(args[at + 2], "sh -c 'echo hi' pill 'x y'");
        assert_eq!(&args[args.iter().position(|a| a == "-p").unwrap() + 1], "2222");
        let mut held = spec();
        held.host_key = Some("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA".into());
        assert!(held.options(dir).contains(&"StrictHostKeyChecking=yes".to_owned()));
        let tunnel = spec().tunnel_args(dir, "127.0.0.1:7801", Some("127.0.0.1:7802")).join(" ");
        assert!(tunnel.contains("-N") && tunnel.contains("ExitOnForwardFailure=yes"), "{tunnel}");
        assert!(tunnel.contains("-R 127.0.0.1:31000:127.0.0.1:7801 -R 127.0.0.1:32000:127.0.0.1:7802 -- 203.0.113.7"), "{tunnel}");
        let no_gateway = spec().tunnel_args(dir, "127.0.0.1:7801", None).join(" ");
        assert_eq!(no_gateway.matches("-R ").count(), 1, "{no_gateway}");
        assert_eq!(spec().hub_address(), "ws://127.0.0.1:31000");
        assert_eq!(spec().gateway_address().as_deref(), Some("http://127.0.0.1:32000"));
    }

    #[test]
    fn a_tunnels_ports_are_its_own_and_the_hubs_ports_are_reached_on_loopback() {
        let e: EnrollmentId = "enr_01JD0000000000000000000001".parse().unwrap();
        assert_eq!(remote_port(&e, 0, "nodes"), remote_port(&e, 0, "nodes"));
        assert_ne!(remote_port(&e, 0, "nodes"), remote_port(&e, 1, "nodes"));
        assert_ne!(remote_port(&e, 0, "nodes"), remote_port(&e, 0, "gateway"));
        for try_ in 0..32 {
            assert!(REMOTE_PORTS.contains(&remote_port(&e, try_, "nodes")));
        }
        assert_eq!(tunnel_target("0.0.0.0:7801".parse().unwrap()), "127.0.0.1:7801");
        assert_eq!(tunnel_target("[::]:7801".parse().unwrap()), "[::1]:7801");
        assert_eq!(tunnel_target("100.64.0.2:7801".parse().unwrap()), "100.64.0.2:7801");
        assert_eq!(gateway_target("http://127.0.0.1:7802").as_deref(), Some("127.0.0.1:7802"));
        assert_eq!(gateway_target("http://[::1]:7802/v1").as_deref(), Some("[::1]:7802"));
        assert_eq!(gateway_target("https://gw.example").as_deref(), None);
    }

    /// The hub dials public addresses alone: never its own loopback, the
    /// cloud metadata address, a private, shared or link-local one.
    #[test]
    fn only_a_public_address_is_dialled() {
        for public in ["203.0.113.7", "8.8.8.8", "2606:4700::1111"] {
            assert!(dialable(public.parse().unwrap()), "{public}");
        }
        for refused in ["127.0.0.1", "0.0.0.0", "10.0.0.5", "172.16.3.4", "192.168.1.9", "169.254.169.254", "100.64.0.2", "198.18.0.1", "224.0.0.1", "255.255.255.255", "240.0.0.1", "::1", "::", "fe80::1", "fd00::1", "::ffff:127.0.0.1", "ff02::1"] {
            assert!(!dialable(refused.parse().unwrap()), "{refused}");
        }
    }

    /// A thread is told what kind of failure it was, never what the hub's
    /// machine said.
    #[test]
    fn a_thread_is_told_the_kind_of_a_failure_alone() {
        assert!(why_class("Load key \"/etc/shadow\": Permission denied\r\nroot@203.0.113.7: Permission denied (publickey).").contains("did not let the project's key in"));
        assert!(!why_class("Load key \"/etc/shadow\": Permission denied").contains("shadow"));
        assert!(why_class("Host key verification failed.").contains("host key"));
        assert!(why_class("ssh: connect to host 10.0.0.5 port 22: Connection refused").contains("could not reach"));
        assert!(why_class("Error: remote port forwarding failed for listen port 31000").contains("would not open"));
        assert_eq!(why_class("something odd"), "the hub's SSH session with the server failed");
    }

    /// A tunnel is a process of its own: open while it runs, closed (and
    /// its process ended, its known hosts forgotten) when the node is let
    /// go; one that ends as it opens says why. A pinned host key is written
    /// under the server's alias before the first dial. A fake `ssh` stands
    /// in for the real one.
    // It reads `/proc`, as only Linux has it.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_tunnel_opens_closes_and_says_why_it_could_not_open() {
        let dir = std::env::temp_dir().join(format!("pill-agent-nodes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("ssh");
        let pid_file = dir.join("tunnel.pid");
        std::fs::write(&fake, format!("#!/bin/sh\ncase \" $* \" in *\" -N \"*) case \" $* \" in *refused*) echo 'ssh: connect to host refused port 22: Connection refused' >&2; exit 255;; esac; echo $$ > '{}'; exec sleep 600;; esac\nexit 0\n", pid_file.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Named by one test at a time.
        let _named = SSH_NAMED.lock().await;
        std::env::set_var("PILL_HUB_SSH", &fake);
        let nodes = AgentNodes::new(&dir, Weak::new());
        let mut spec = spec();
        spec.host_key = Some("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPinned".into());
        nodes.prepare_known_hosts(&spec).unwrap();
        let known = dir.join("agent_managed/known_hosts").join(spec.enrollment.as_str());
        assert_eq!(std::fs::read_to_string(&known).unwrap(), "enr_01JD0000000000000000000001 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPinned\n", "held to under its alias, before any dial");
        assert_eq!(std::fs::metadata(&known).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(dir.join("agent_managed")).unwrap().permissions().mode() & 0o777, 0o700);
        nodes.open_tunnel(&spec, "127.0.0.1:7801", None).await.expect("the tunnel opens");
        assert!(nodes.tunnel_open(&spec.enrollment).await);
        let pid = std::fs::read_to_string(&pid_file).unwrap().trim().to_owned();
        assert!(std::path::Path::new(&format!("/proc/{pid}")).exists(), "its process runs");
        assert!(!nodes.tunnel_leads_to(&spec.enrollment, Some("127.0.0.1:7802")).await, "opened with no gateway");
        assert!(nodes.close(&spec.enrollment).await, "closed");
        assert!(!nodes.tunnel_open(&spec.enrollment).await);
        assert!(!known.exists(), "its host key is forgotten with it");
        tokio::time::sleep(Duration::from_millis(200)).await;
        let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        assert!(state.is_empty() || state.split_whitespace().nth(2) == Some("Z"), "its process ended: {state}");
        let mut refused = spec.clone();
        refused.dial = "refused".into();
        let why = nodes.open_tunnel(&refused, "127.0.0.1:7801", None).await.unwrap_err();
        assert!(why.contains("Connection refused") && why.contains("exit 255"), "{why}");
        // Opened with the gateway and a port for it, it leads it through;
        // with no port for it, it does not.
        let mut through = spec.clone();
        through.gateway_port = Some(40123);
        nodes.open_tunnel(&through, "127.0.0.1:7801", Some("127.0.0.1:7802")).await.expect("the tunnel opens with its gateway");
        assert!(nodes.tunnel_leads_to(&through.enrollment, Some("127.0.0.1:7802")).await, "it leads the gateway through");
        assert!(!nodes.tunnel_leads_to(&through.enrollment, Some("127.0.0.1:7803")).await, "not to one that moved to another port");
        let mut portless = spec.clone();
        portless.gateway_port = None;
        nodes.open_tunnel(&portless, "127.0.0.1:7801", Some("127.0.0.1:7802")).await.expect("the tunnel opens again");
        assert!(!nodes.tunnel_leads_to(&portless.enrollment, Some("127.0.0.1:7802")).await, "no port for the gateway, none led through");
        // As a round looks at one whose node has not joined: neither is
        // opened anew each time, while the gateway stays where it is.
        assert!(nodes.tunnel_leads_to(&portless.enrollment, portless.leads_to(Some("127.0.0.1:7802"))).await, "it leads where its spec has it lead");
        assert_eq!((through.leads_to(Some("127.0.0.1:7802")), through.leads_to(None)), (Some("127.0.0.1:7802"), None));
        // This hub keeps no gateway: none of these was taken for one that
        // leads to where a gateway was.
        assert!(tokio::time::timeout(Duration::from_millis(50), nodes.moved.notified()).await.is_err(), "a tunnel was looked at again with no gateway kept");
        assert!(nodes.close(&spec.enrollment).await, "closed");
        std::env::remove_var("PILL_HUB_SSH");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hub's gateway moved to another port: every tunnel that led to
    /// where it was is ended at once, with no round due, and so is one
    /// that was still being opened as it moved; one that leads to where it
    /// is now, or to none, is left. The same where it moved to no loopback
    /// port at all, its own address as it was.
    // It reads `/proc`, as only Linux has it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn tunnels_to_where_the_gateway_was_end_as_soon_as_it_moves() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-agent-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["ssh", "pill-gateway"] {
            std::fs::write(dir.join(name), "#!/bin/sh\nexec sleep 60\n").unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let _named = SSH_NAMED.lock().await;
        std::env::set_var("PILL_HUB_SSH", dir.join("ssh"));
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(dir.join("hub"));
        config.gateway = Some(dir.join("pill-gateway"));
        config.models_listen = "127.0.0.1:0".into();
        std::fs::create_dir_all(&config.data).unwrap();
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let now = hub.sandbox_links.gateway_at().expect("where its gateway is to be");
        assert_eq!(Some(now.clone()), hub.gateway.as_ref().map(|kept| kept.address().to_string()));
        let nodes = &hub.places.agent_nodes;
        let named = |n: u8| TunnelSpec { enrollment: format!("enr_01JD000000000000000000000{n}").parse().unwrap(), ..spec() };
        let (was, is, none, late) = (named(1), named(2), named(3), named(4));
        nodes.open_tunnel(&was, "127.0.0.1:7801", Some(&now)).await.unwrap();
        nodes.open_tunnel(&is, "127.0.0.1:7801", Some(&now)).await.unwrap();
        nodes.open_tunnel(&none, "127.0.0.1:7801", None).await.unwrap();
        let ends = |tunnel: EnrollmentId, what: &'static str| async move {
            let by = std::time::Instant::now() + Duration::from_secs(5);
            while nodes.tunnel_open(&tunnel).await {
                assert!(std::time::Instant::now() < by, "{what} is still open");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        // Opened before the gateway moved from there.
        nodes.open.lock().await.get_mut(&was.enrollment).unwrap().gateway = Some("127.0.0.1:1".into());
        nodes.gateway_moved();
        ends(was.enrollment.clone(), "the tunnel to where the gateway was").await;
        // Being opened as it moved, and there only once the others were
        // ended: nobody says again that it moved.
        nodes.open_tunnel(&late, "127.0.0.1:7801", Some("127.0.0.1:1")).await.unwrap();
        ends(late.enrollment.clone(), "the tunnel opened to where the gateway was").await;
        assert!(nodes.tunnel_leads_to(&is.enrollment, Some(&now)).await && nodes.tunnel_open(&is.enrollment).await, "one that leads to where it is was ended");
        assert!(nodes.tunnel_leads_to(&none.enrollment, None).await && nodes.tunnel_open(&none.enrollment).await, "one that leads to none was ended");
        // To no loopback port, still at its own address: told all the same.
        let kept = hub.gateway.as_ref().unwrap();
        kept.moved_for_tests(kept.address(), None);
        assert_eq!((hub.sandbox_links.kept_gateway_at(), hub.sandbox_links.gateway_at()), (Some(None), None));
        ends(is.enrollment.clone(), "the tunnel to the loopback port the gateway had").await;
        nodes.open_tunnel(&late, "127.0.0.1:7801", Some(&now)).await.unwrap();
        ends(late.enrollment.clone(), "the tunnel opened to the loopback port the gateway had").await;
        assert!(nodes.tunnel_open(&none.enrollment).await, "one that leads to none was ended");
        for left in [&is, &none] {
            nodes.close(&left.enrollment).await;
        }
        hub.stop().await;
        std::env::remove_var("PILL_HUB_SSH");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A joined server's tunnel opened while the hub's gateway was not up is
    /// opened anew with a forward to it as soon as the gateway says it
    /// listens, with no round due; so is one opened without it just as it
    /// came up. A gateway that says so again, every tunnel leading to it,
    /// starts no round.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_tunnel_opened_without_the_gateway_is_opened_anew_as_soon_as_the_gateway_is_ready() {
        use pill_gateway::link::{GatewayLink, LinkSettings};
        use pill_proto::{Envelope, Output};
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-agent-ready-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["ssh", "pill-gateway"] {
            std::fs::write(dir.join(name), "#!/bin/sh\nexec sleep 60\n").unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let _named = SSH_NAMED.lock().await;
        std::env::set_var("PILL_HUB_SSH", dir.join("ssh"));
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(dir.join("hub"));
        config.gateway = Some(dir.join("pill-gateway"));
        config.models_listen = "127.0.0.1:0".into();
        std::fs::create_dir_all(&config.data).unwrap();
        let socket = config.data.join(crate::gateway::LINK_SOCKET);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let began = std::time::Instant::now();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let (nodes, record) = (&hub.places.agent_nodes, &hub.record);
        let gateway = hub.gateway.as_ref().unwrap().address();
        let leads_to = gateway.to_string();

        // A server attached over SSH whose node joined, in the record alone.
        let member = Actor::Member { member: owner };
        let run = |name: &'static str, args: Value| {
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let sent = record.apply(Envelope::new(name, member.clone(), command));
            async move { sent.await.unwrap().output }
        };
        let row = |output: Output| match output {
            Output::Created { row } => row.id.to_string(),
            other => panic!("{other:?}"),
        };
        let project = row(run("project.create", json!({ "name": "Shop" })).await);
        let thread = row(run("thread.create", json!({ "title": "Ops", "project": project })).await);
        run("integration.connect", json!({ "integration_id": "hetzner-cloud", "tier": "open_source_cli" })).await;
        run("integration.profile_add", json!({ "integration_id": "hetzner-cloud", "name": "Work", "account_label": "ops", "capability_tier": "admin" })).await;
        let digest = crate::keys::digest("a join token of its own");
        let attach = json!({
            "integration_id": "hetzner-cloud", "profile": "work", "label": "Build box", "ssh": { "host": "203.0.113.8" },
            "thread": thread, "integration_name": "Hetzner Cloud", "digest": digest,
        });
        let Output::Enrollment { enrollment, .. } = run("agent_node.attach", attach).await else { panic!("no enrollment") };
        let joined = pill_proto::command::NodeJoined { digest, id: None, name: "ubuntu-4gb".into(), os: "Ubuntu 24.04".into(), public_key: crate::keys::digest("the server's own key, long enough") };
        let node: NodeId = row(record.hub("joined", Command::HubNodeJoined(joined)).await.unwrap().output).parse().unwrap();

        // Its tunnel, as an attach opens it while no gateway is up.
        let server = TunnelSpec { enrollment, project: project.parse().unwrap(), gateway_port: None, ..spec() };
        nodes.open_tunnel(&server, "127.0.0.1:7801", None).await.unwrap();
        nodes.change_kept(|all| {
            all.insert(server.enrollment.clone(), server.clone());
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(nodes.tunnel_leads_to(&server.enrollment, None).await && nodes.tunnel_open(&server.enrollment).await, "no gateway is up");
        let led = |what: &'static str| {
            let (id, to) = (&server.enrollment, &leads_to);
            async move {
                let by = std::time::Instant::now() + Duration::from_secs(8);
                while !(nodes.tunnel_leads_to(id, Some(to)).await && nodes.tunnel_open(id).await) {
                    assert!(std::time::Instant::now() < by, "{what}");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        };

        // The gateway says on its link that it listens.
        let settings = LinkSettings { path: socket, ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
        let link = tokio::task::spawn_blocking(move || GatewayLink::connect(settings)).await.unwrap().expect("the link is made");
        link.set_listeners(vec![gateway], Vec::new());
        led("the tunnel was not opened anew once the gateway was ready").await;
        let kept = nodes.kept().remove(&server.enrollment).expect("its tunnel is kept");
        assert!(kept.gateway_port.is_some() && kept.node.as_ref() == Some(&node), "{kept:?}");

        // Said again, with nothing to open anew: no round.
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(nodes.round.lock().await);
        let before = rounds(nodes);
        for _ in 0..3 {
            nodes.gateway_ready();
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        assert_eq!(rounds(nodes), before, "a round with nothing to open anew");

        // Opened without it, as by whoever looked just before it came up.
        nodes.open_tunnel(&kept, "127.0.0.1:7801", None).await.unwrap();
        led("a tunnel opened without the gateway as it came up was left so").await;
        assert!(began.elapsed() < UPKEEP_EVERY, "a round was due by then: this showed nothing");

        nodes.close(&server.enrollment).await;
        tokio::task::spawn_blocking(move || link.stop()).await.unwrap();
        hub.stop().await;
        std::env::remove_var("PILL_HUB_SSH");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hub whose gateway (a stand-in) is started and has not said that it
    /// listens, with a project's thread to attach servers over SSH from. A
    /// stand-in `ssh` holds a tunnel open, and does anything else at once.
    /// Used with [`SSH_NAMED`] held.
    #[cfg(unix)]
    struct Servers {
        hub: crate::Hub,
        dir: PathBuf,
        owner: Actor,
        project: String,
        thread: String,
        began: std::time::Instant,
    }

    #[cfg(unix)]
    type NodeSocket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    #[cfg(unix)]
    impl Servers {
        async fn start(name: &str) -> Servers {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("pill-agent-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (program, script) in [("ssh", "#!/bin/sh\ncase \" $* \" in *\" -N \"*) exec sleep 60;; esac\nexit 0\n"), ("pill-gateway", "#!/bin/sh\nexec sleep 60\n")] {
                std::fs::write(dir.join(program), script).unwrap();
                std::fs::set_permissions(dir.join(program), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            // Busy while a child another test forked meanwhile holds the
            // descriptor it was written by (wiki
            // `engineering/test-fixture-exec-safety`).
            let by = std::time::Instant::now() + Duration::from_secs(10);
            while let Err(err) = std::process::Command::new(dir.join("ssh")).status() {
                assert!(err.raw_os_error() == Some(libc::ETXTBSY) && std::time::Instant::now() < by, "the stand-in ssh does not run: {err}");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            std::env::set_var("PILL_HUB_SSH", dir.join("ssh"));
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let mut config = crate::Config::at(dir.join("hub"));
            config.gateway = Some(dir.join("pill-gateway"));
            config.models_listen = "127.0.0.1:0".into();
            std::fs::create_dir_all(&config.data).unwrap();
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let began = std::time::Instant::now();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            let mut servers = Servers { hub, dir, owner: Actor::Member { member: owner }, project: String::new(), thread: String::new(), began };
            servers.project = servers.made("project.create", json!({ "name": "Shop" })).await;
            servers.thread = servers.made("thread.create", json!({ "title": "Ops", "project": servers.project })).await;
            servers.run("integration.connect", json!({ "integration_id": "hetzner-cloud", "tier": "open_source_cli" })).await;
            servers.run("integration.profile_add", json!({ "integration_id": "hetzner-cloud", "name": "Work", "account_label": "ops", "capability_tier": "admin" })).await;
            servers
        }

        async fn run(&self, name: &str, args: Value) -> pill_proto::Output {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let id = format!("{name}-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            self.hub.record.apply(pill_proto::Envelope::new(id, self.owner.clone(), command)).await.unwrap().output
        }

        async fn made(&self, name: &str, args: Value) -> String {
            match self.run(name, args).await {
                pill_proto::Output::Created { row } => row.id.to_string(),
                other => panic!("{other:?}"),
            }
        }

        /// A server attached over SSH with `token`, in the record alone: its
        /// tunnel as one opened with no gateway up, its node not joined.
        async fn attached(&self, token: &str, host: &str) -> TunnelSpec {
            let attach = json!({
                "integration_id": "hetzner-cloud", "profile": "work", "label": host, "ssh": { "host": host },
                "thread": self.thread, "integration_name": "Hetzner Cloud", "digest": crate::keys::digest(token),
            });
            let pill_proto::Output::Enrollment { enrollment, .. } = self.run("agent_node.attach", attach).await else { panic!("no enrollment") };
            TunnelSpec { enrollment, project: self.project.parse().unwrap(), host: host.into(), dial: host.into(), node: None, gateway_port: None, ..spec() }
        }

        /// The node of the server attached with `token` joined, in the
        /// record alone: nobody is told.
        async fn joined(&self, token: &str) -> NodeId {
            let joined = pill_proto::command::NodeJoined { digest: crate::keys::digest(token), id: None, name: "ubuntu-4gb".into(), os: "Ubuntu 24.04".into(), public_key: crate::keys::digest(&format!("the key of the node of {token}")) };
            match self.hub.record.hub(format!("joined-{token}"), Command::HubNodeJoined(joined)).await.unwrap().output {
                pill_proto::Output::Created { row } => row.id.to_string().parse().unwrap(),
                other => panic!("{other:?}"),
            }
        }

        /// A machine dials the hub and joins with `token`, as `pill-node
        /// join` does, and is welcomed.
        async fn dials(&self, token: &str) -> NodeSocket {
            use futures_util::{SinkExt, StreamExt};
            use pill_proto::wire::{WIRE_MIN_VERSION, WIRE_VERSION};
            use tokio_tungstenite::tungstenite::Message;
            static NEXT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
            let node: NodeId = pill_proto::IdGen::new().id(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let at = self.hub.places.nodes_at.get().expect("where nodes dial");
            let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{at}/")).await.unwrap();
            let hello = json!({
                "frame": "hello", "wire": WIRE_VERSION, "min_version": WIRE_MIN_VERSION, "max_version": WIRE_VERSION,
                "node": node, "key": format!("a key of its own, long enough, of {node}"), "join": token,
                "engine": "stand-in", "version": crate::config::VERSION,
            });
            socket.send(Message::Text(hello.to_string())).await.unwrap();
            loop {
                match socket.next().await {
                    Some(Ok(Message::Text(text))) => {
                        assert!(text.contains("\"welcome\""), "{text}");
                        return socket;
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    other => panic!("the machine was not welcomed: {other:?}"),
                }
            }
        }

        /// The gateway's end of its link: it says where it listens there.
        async fn gateway_link(&self) -> pill_gateway::link::GatewayLink {
            use pill_gateway::link::{GatewayLink, LinkSettings};
            let path = self.dir.join("hub").join(crate::gateway::LINK_SOCKET);
            let settings = LinkSettings { path, ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
            tokio::task::spawn_blocking(move || GatewayLink::connect(settings)).await.unwrap().expect("the link is made")
        }

        /// Where the gateway is, or is to be once it is up.
        fn gateway(&self) -> std::net::SocketAddr {
            self.hub.gateway.as_ref().unwrap().address()
        }

        async fn end(self, link: pill_gateway::link::GatewayLink) {
            tokio::task::spawn_blocking(move || link.stop()).await.unwrap();
            self.hub.stop().await;
            std::env::remove_var("PILL_HUB_SSH");
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Opens the tunnel of `spec` to `gateway` and keeps it, as an attach
    /// does.
    #[cfg(unix)]
    async fn open_and_keep(nodes: &AgentNodes, spec: &TunnelSpec, gateway: Option<&str>) {
        nodes.open_tunnel(spec, "127.0.0.1:7801", gateway).await.unwrap();
        nodes.change_kept(|all| {
            all.insert(spec.enrollment.clone(), spec.clone());
        });
    }

    /// How many rounds `nodes` was looked after in, due or not.
    #[cfg(unix)]
    fn rounds(nodes: &AgentNodes) -> u32 {
        nodes.rounds.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Waits until a round noted `node` on the kept tunnel of `enrollment`,
    /// and is over.
    #[cfg(unix)]
    async fn until_noted(nodes: &AgentNodes, enrollment: &EnrollmentId, node: &NodeId) {
        let by = std::time::Instant::now() + Duration::from_secs(8);
        while nodes.kept().get(enrollment).and_then(|spec| spec.node.as_ref()) != Some(node) {
            assert!(std::time::Instant::now() < by, "its tunnel was not told its node as it joined");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        drop(nodes.round.lock().await);
    }

    /// Waits until the tunnel of `enrollment` is open and leads to `gateway`.
    #[cfg(unix)]
    async fn until_led(nodes: &AgentNodes, enrollment: &EnrollmentId, gateway: &str, what: &str) {
        let by = std::time::Instant::now() + Duration::from_secs(8);
        while !(nodes.tunnel_leads_to(enrollment, Some(gateway)).await && nodes.tunnel_open(enrollment).await) {
            assert!(std::time::Instant::now() < by, "{what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The gateway comes up while a round waits for it: that round opens
    /// the tunnel that led to none anew, and no other comes right after it.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_gateway_that_comes_up_while_a_round_waits_for_it_starts_no_other() {
        let _named = SSH_NAMED.lock().await;
        let servers = Servers::start("awaited").await;
        let gateway = servers.gateway().to_string();
        // Tunnels the hub does not look after, so that the first round is
        // begun here.
        let nodes = AgentNodes::new(&servers.dir.join("apart"), Arc::downgrade(&servers.hub.places));
        let mut led = servers.attached("one led to none", "203.0.113.8").await;
        let mut away = servers.attached("one away", "203.0.113.9").await;
        for (spec, token, port) in [(&mut led, "one led to none", 32001), (&mut away, "one away", 32002)] {
            spec.node = Some(servers.joined(token).await);
            spec.gateway_port = Some(port);
        }
        open_and_keep(&nodes, &led, None).await;
        open_and_keep(&nodes, &away, Some(&gateway)).await;
        let link = servers.gateway_link().await;

        let began = std::time::Instant::now();
        let looked_after = tokio::spawn(nodes.clone().looked_after());
        tokio::time::sleep(Duration::from_millis(300)).await;
        // Told of before that round can have opened the tunnel anew.
        nodes.gateway_ready();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(nodes.tunnel_leads_to(&led.enrollment, None).await, "the round did not wait for the gateway");
        link.set_listeners(vec![servers.gateway()], Vec::new());
        until_led(&nodes, &led.enrollment, &gateway, "the round did not open the tunnel anew").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(nodes.round.lock().await);
        let counted = AgentNodes::lock(&nodes.away).clone();
        assert_eq!(counted, HashMap::from([(away.node.clone().unwrap(), 1)]));
        assert_eq!(rounds(&nodes), 1, "another round came right after");
        assert!(began.elapsed() < UPKEEP_EVERY, "a round was due by then: this showed nothing");

        looked_after.abort();
        for spec in [&led, &away] {
            nodes.close(&spec.enrollment).await;
        }
        servers.end(link).await;
    }

    /// A server still to join whose tunnel was opened with no gateway up
    /// starts no round as the gateway comes up, nor does another machine
    /// that joins; its own node joining does, at once: its tunnel is told
    /// its node and leads to the gateway.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_server_is_led_to_the_gateway_as_its_node_joins_and_no_round_comes_before() {
        let _named = SSH_NAMED.lock().await;
        let servers = Servers::start("joins").await;
        let nodes = &servers.hub.places.agent_nodes;
        let gateway = servers.gateway().to_string();
        let mut away = servers.attached("one away", "203.0.113.9").await;
        away.node = Some(servers.joined("one away").await);
        away.gateway_port = Some(32002);
        let to_join = servers.attached("one to join", "203.0.113.8").await;
        // The hub's first round, at its start, is over: the next is due
        // half a minute after it.
        tokio::time::sleep(Duration::from_millis(500)).await;
        open_and_keep(nodes, &away, Some(&gateway)).await;
        open_and_keep(nodes, &to_join, None).await;
        let away_node = away.node.clone().unwrap();
        let settled = || async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            drop(nodes.round.lock().await);
        };
        let first = rounds(nodes);

        // The gateway comes up, and says so again.
        let link = servers.gateway_link().await;
        link.set_listeners(vec![servers.gateway()], Vec::new());
        let by = std::time::Instant::now() + Duration::from_secs(5);
        while servers.hub.sandbox_links.gateway_base().is_err() {
            assert!(std::time::Instant::now() < by, "the gateway was never heard");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        settled().await;
        for _ in 0..2 {
            nodes.gateway_ready();
            settled().await;
        }
        assert_eq!(rounds(nodes), first, "a round for a server still to join as the gateway came up");

        // A machine of the workspace's joins.
        let line = "a join line";
        servers.run("node.join_token", json!({ "multi": false, "digest": crate::keys::digest(line) })).await;
        let machine = servers.dials(line).await;
        settled().await;
        assert_eq!(rounds(nodes), first, "a round for another machine's join");
        assert_eq!(nodes.kept().get(&to_join.enrollment), Some(&to_join), "it has not joined");
        assert!(nodes.tunnel_leads_to(&to_join.enrollment, None).await && nodes.tunnel_open(&to_join.enrollment).await);

        // The server's own node does.
        let server = servers.dials("one to join").await;
        until_led(nodes, &to_join.enrollment, &gateway, "its tunnel was not opened anew as its node joined").await;
        let kept = nodes.kept().remove(&to_join.enrollment).expect("its tunnel is kept");
        assert!(kept.node.is_some() && kept.gateway_port.is_some(), "{kept:?}");
        settled().await;
        assert_eq!(rounds(nodes), first + 1, "one round for its join, and no more");

        // One whose tunnel leads to the gateway already is told its node,
        // here one whose line never comes up.
        let mut through = servers.attached("one led through", "203.0.113.10").await;
        through.gateway_port = Some(32003);
        open_and_keep(nodes, &through, Some(&gateway)).await;
        let joined = servers.joined("one led through").await;
        nodes.node_joined();
        until_noted(nodes, &through.enrollment, &joined).await;
        settled().await;
        assert_eq!(rounds(nodes), first + 2, "one round for its join, and no more");
        assert!(!AgentNodes::lock(&nodes.away).contains_key(&away_node), "counted away by a round that was not due");
        assert!(servers.began.elapsed() < UPKEEP_EVERY, "a round was due by then: this showed nothing");

        drop((machine, server));
        for spec in [&away, &to_join, &through] {
            nodes.close(&spec.enrollment).await;
        }
        servers.end(link).await;
    }

    /// Servers whose nodes join one right after another, each with a round
    /// at once, count no other server's node away: one briefly away as they
    /// do is not started again. It is by the next round due, which counts
    /// each node away but one it first sees to have joined, whose line may
    /// not be up yet.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_node_away_as_others_join_is_started_again_only_by_a_round_due() {
        let _named = SSH_NAMED.lock().await;
        let servers = Servers::start("away-joins").await;
        let gateway = servers.gateway().to_string();
        let link = servers.gateway_link().await;
        link.set_listeners(vec![servers.gateway()], Vec::new());
        // Tunnels the hub does not look after, so that the first round is
        // begun here.
        let nodes = AgentNodes::new(&servers.dir.join("apart"), Arc::downgrade(&servers.hub.places));
        let mut away = servers.attached("one away", "203.0.113.9").await;
        away.node = Some(servers.joined("one away").await);
        away.gateway_port = Some(32002);
        open_and_keep(&nodes, &away, Some(&gateway)).await;
        let away_node = away.node.clone().unwrap();
        let counted = || AgentNodes::lock(&nodes.away).clone();

        let began = std::time::Instant::now();
        let looked_after = tokio::spawn(nodes.clone().looked_after());
        let by = began + Duration::from_secs(8);
        while counted().is_empty() {
            assert!(std::time::Instant::now() < by, "the first round did not count the node away");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let once = HashMap::from([(away_node.clone(), 1)]);
        assert_eq!(counted(), once);

        let mut specs = vec![away];
        let mut expected = HashMap::from([(away_node, 0)]);
        for n in 1..=3u16 {
            let token = format!("one to join, {n}");
            let mut spec = servers.attached(&token, &format!("203.0.113.{}", 20 + n)).await;
            spec.gateway_port = Some(32010 + n);
            open_and_keep(&nodes, &spec, Some(&gateway)).await;
            let joined = servers.joined(&token).await;
            nodes.node_joined();
            until_noted(&nodes, &spec.enrollment, &joined).await;
            assert_eq!((rounds(&nodes), counted()), (1 + u32::from(n), once.clone()), "the round for join {n} counted a node away");
            expected.insert(joined, 1);
            specs.push(spec);
        }
        assert!(began.elapsed() < UPKEEP_EVERY, "a round was due by then: this showed nothing");
        looked_after.abort();

        // One more joined, which the round due is the first to see.
        let mut unseen = servers.attached("one unseen", "203.0.113.30").await;
        unseen.gateway_port = Some(32020);
        open_and_keep(&nodes, &unseen, Some(&gateway)).await;
        let joined = servers.joined("one unseen").await;
        nodes.tick().await;
        assert_eq!(nodes.kept().get(&unseen.enrollment).and_then(|spec| spec.node.clone()), Some(joined));
        // Counted anew from none: it was started again.
        assert_eq!(counted(), expected);

        specs.push(unseen);
        for spec in &specs {
            nodes.close(&spec.enrollment).await;
        }
        servers.end(link).await;
    }

    /// A node let go before a round noted it on its tunnel (the tunnel's
    /// spec has no node yet) is found by the token it joined with
    /// ([`AgentNodes::enrollment_of`]): its tunnel is forgotten and its
    /// server tidied, held to its host key, which is forgotten after.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_node_let_go_before_a_round_noted_it_is_tidied_by_its_token() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-agent-let-go-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("ssh");
        let said = dir.join("said.log");
        std::fs::write(&fake, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n", said.display())).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _named = SSH_NAMED.lock().await;
        std::env::set_var("PILL_HUB_SSH", &fake);
        let nodes = AgentNodes::new(&dir, Weak::new());
        let mut held = spec();
        held.host_key = Some("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPinned".into());
        assert!(held.node.is_none(), "no round noted its node yet");
        nodes.prepare_known_hosts(&held).unwrap();
        let kept = held.clone();
        nodes.change_kept(|all| {
            all.insert(kept.enrollment.clone(), kept);
        });
        let known = held.known_hosts(&dir.join("agent_managed"));
        assert!(known.is_file());
        // The node joined with that token, as the record says.
        let node: NodeId = "nod_01JD0000000000000000000009".parse().unwrap();
        let mut row = enrollment(held.enrollment.as_str(), AgentManagedTransport::SshTunnel);
        row.joined.push(node.to_string());
        let mut workspace: Workspace = serde_json::from_value(serde_json::json!({ "name": "W", "rev": 1, "created_rev": 1 })).unwrap();
        workspace.enrollments.push(enrollment("enr_01JD0000000000000000000002", AgentManagedTransport::SshTunnel));
        workspace.enrollments.push(row);
        let found = AgentNodes::enrollment_of(&workspace, &node);
        assert_eq!(found.as_ref(), Some(&held.enrollment), "found by its token");
        let tidy = nodes.let_go_of(&node, found).await.expect("its server is tidied");
        assert!(nodes.kept().is_empty(), "its tunnel is forgotten");
        tidy.await.unwrap();
        let dialled = std::fs::read_to_string(&said).unwrap_or_default();
        assert!(dialled.contains(&format!("HostKeyAlias={}", held.enrollment)) && dialled.contains("StrictHostKeyChecking=yes"), "tidied, held to its host key: {dialled}");
        assert!(dialled.contains("pill-node.pid"), "its cleanup ran: {dialled}");
        assert!(!known.exists(), "its host key forgotten after");
        // Nothing kept by that token: nothing is tidied.
        assert!(nodes.let_go_of(&node, AgentNodes::enrollment_of(&workspace, &node)).await.is_none());
        // A tidy queued by whoever took its spec (a round that retired it)
        // has written its host key again: a let go with no spec leaves it
        // for that tidy's ssh to read, and the tidy forgets it after.
        nodes.prepare_known_hosts(&held).unwrap();
        assert!(nodes.let_go_of(&node, Some(held.enrollment.clone())).await.is_none(), "nothing kept, nothing tidied");
        assert!(known.is_file(), "a queued tidy's host key is kept");
        nodes.tidy(held.clone()).await;
        assert!(!known.exists(), "forgotten by the tidy");
        std::env::remove_var("PILL_HUB_SSH");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project's attaches dial a server once a minute at most, whoever's
    /// it is: by its address and port, apart for each project, server and
    /// port; a minute on, dialled again.
    #[test]
    fn a_project_dials_a_server_to_attach_it_once_a_minute_at_most() {
        let nodes = AgentNodes::new(&std::env::temp_dir().join("pill-agent-dials-unused"), Weak::new());
        let (shop, other): (ProjectId, ProjectId) = ("prj_01JD0000000000000000000001".parse().unwrap(), "prj_01JD0000000000000000000002".parse().unwrap());
        let (server, elsewhere): (IpAddr, IpAddr) = ("203.0.113.8".parse().unwrap(), "203.0.113.9".parse().unwrap());
        let t0: Millis = 1_800_000_000_000;
        assert!(nodes.may_dial(&shop, server, 22, t0), "a first dial");
        assert!(!nodes.may_dial(&shop, server, 22, t0 + 1_000), "again at once: not dialled");
        assert!(!nodes.may_dial(&shop, server, 22, t0 + ATTACH_DIAL_EVERY - 1), "nor just inside the minute");
        assert!(nodes.may_dial(&other, server, 22, t0 + 1_000), "another project's own");
        assert!(nodes.may_dial(&shop, elsewhere, 22, t0 + 1_000), "another server");
        assert!(nodes.may_dial(&shop, server, 2222, t0 + 1_000), "another port");
        assert!(nodes.may_dial(&shop, server, 22, t0 + ATTACH_DIAL_EVERY), "a minute on");
        assert!(!nodes.may_dial(&shop, server, 22, t0 + ATTACH_DIAL_EVERY + 1), "and noted again");
        // Attaches that read the clock before resolving may come out of
        // order: an earlier `now` after a later one is held off, the later
        // dial kept.
        let late: IpAddr = "203.0.113.10".parse().unwrap();
        assert!(nodes.may_dial(&shop, late, 22, t0 + 5_000), "the later attach dials");
        assert!(!nodes.may_dial(&shop, late, 22, t0), "the earlier one after it does not");
        assert_eq!(AgentNodes::lock(&nodes.dialled).get(&(shop.clone(), late, 22)), Some(&(t0 + 5_000)), "the later dial kept");
        // A clock gone back a minute or more forgets the dials after it.
        assert!(nodes.may_dial(&shop, server, 22, t0 - ATTACH_DIAL_EVERY), "a clock gone back a minute");
        assert_eq!(AgentNodes::lock(&nodes.dialled).len(), 1, "the dials after it are forgotten");
    }

    /// An IPv4 address written as IPv6 (`::ffff:a.b.c.d`) is the same
    /// server: one dial a minute between them, and a kept tunnel at either
    /// is at the other.
    #[test]
    fn an_ipv4_address_written_as_ipv6_is_the_same_server() {
        let nodes = AgentNodes::new(&std::env::temp_dir().join("pill-agent-dials-mapped"), Weak::new());
        let shop: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let (plain, mapped): (IpAddr, IpAddr) = ("203.0.113.8".parse().unwrap(), "::ffff:203.0.113.8".parse().unwrap());
        let t0: Millis = 1_800_000_000_000;
        assert!(nodes.may_dial(&shop, plain, 22, t0), "a first dial");
        assert!(!nodes.may_dial(&shop, mapped, 22, t0 + 1_000), "the same server written as IPv6: not dialled");
        assert!(nodes.may_dial(&shop, mapped, 22, t0 + ATTACH_DIAL_EVERY), "a minute on");
        assert!(!nodes.may_dial(&shop, plain, 22, t0 + ATTACH_DIAL_EVERY + 1), "noted as the one server");
        assert_eq!(AgentNodes::lock(&nodes.dialled).len(), 1);

        let at = |dial: &str| TunnelSpec { dial: dial.into(), ..spec() };
        let other = "203.0.113.9".parse().unwrap();
        assert!(at("203.0.113.8").is_at(mapped, "elsewhere.example.com"), "kept plain, dialled mapped");
        assert!(at("::ffff:203.0.113.8").is_at(plain, "elsewhere.example.com"), "kept mapped (before canonical), dialled plain");
        assert!(at("203.0.113.8").is_at(plain, "elsewhere.example.com"));
        assert!(at("203.0.113.8").is_at(other, "WEB-1.example.com"), "or named as its host");
        assert!(!at("203.0.113.8").is_at(other, "elsewhere.example.com"), "another server");
    }

    #[cfg(unix)]
    /// One key per project, made once and one at a time: never made again
    /// while its private half is there (its public half is rebuilt from
    /// it), each project's its own, only their owner may read them.
    #[test]
    fn each_project_has_a_key_of_its_own_made_once() {
        let dir = std::env::temp_dir().join(format!("pill-agent-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("ssh-keygen");
        std::fs::write(&fake, "#!/bin/sh\ncase \" $* \" in *\" -y \"*) echo 'ssh-ed25519 AAAArebuilt'; exit 0;; esac\nfor a in \"$@\"; do f=\"$a\"; done\nhead -c 16 /dev/urandom | od -An -tx1 | tr -d ' \\n' > \"$f\"\necho \"ssh-ed25519 AAAA$(cat \"$f\")\" > \"$f.pub\"\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("PILL_HUB_SSH_KEYGEN", &fake);
        let nodes = AgentNodes::new(&dir, Weak::new());
        let (shop, other): (ProjectId, ProjectId) = ("prj_01JD0000000000000000000001".parse().unwrap(), "prj_01JD0000000000000000000002".parse().unwrap());
        let a = nodes.own_key(&shop).unwrap();
        let first = std::fs::read(&a).unwrap();
        assert_eq!(std::fs::metadata(&a).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(a.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        let b = nodes.own_key(&other).unwrap();
        assert_ne!(a, b);
        assert_ne!(std::fs::read(&b).unwrap(), first, "another project's key is another key");
        // Its public half gone: made again from it, the key kept.
        std::fs::remove_file(a.with_extension("pub")).unwrap();
        assert_eq!(nodes.own_key(&shop).unwrap(), a);
        assert_eq!(std::fs::read(&a).unwrap(), first, "never made again");
        assert_eq!(std::fs::read_to_string(a.with_extension("pub")).unwrap().trim(), "ssh-ed25519 AAAArebuilt");
        std::env::remove_var("PILL_HUB_SSH_KEYGEN");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The gateway is led to while the hub keeps one: a tunnel made with
    /// no forward to it is given a port (and opened anew); one with a port
    /// keeps it; with none kept now, the node goes back to the hub's own
    /// address, but not while the gateway is only starting.
    #[test]
    fn a_nodes_gateway_comes_and_goes_with_the_hubs() {
        let mut no_port = spec();
        no_port.gateway_port = None;
        let (port, address) = gateway_plan(&no_port, Some("127.0.0.1:7802"), false);
        let port = port.expect("a port for the forward it lacks");
        assert_eq!(port, remote_port(&no_port.enrollment, 0, "gateway"));
        assert_eq!(address, Some(format!("http://127.0.0.1:{port}")));
        assert_eq!(gateway_plan(&spec(), Some("127.0.0.1:7802"), false), (None, Some("http://127.0.0.1:32000".into())), "its port kept");
        assert_eq!(gateway_plan(&spec(), None, false), (None, None), "no gateway: the hub's own address");
        assert_eq!(gateway_plan(&no_port, None, false), (None, None));
        assert_eq!(gateway_plan(&spec(), None, true), (None, Some("http://127.0.0.1:32000".into())), "one starting: the address it has");
        assert_eq!(gateway_plan(&no_port, None, true), (None, None), "and none where its tunnel has no port for it");
    }

    /// One kept tunnel that cannot be read is left out alone: the others
    /// are kept, and written back.
    #[test]
    fn one_unreadable_kept_tunnel_never_drops_the_others() {
        let dir = std::env::temp_dir().join(format!("pill-agent-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("agent_managed")).unwrap();
        let good = serde_json::to_value(spec()).unwrap();
        let text = serde_json::to_vec(&json!([good, { "enrollment": "not an id", "port": "x" }, 7])).unwrap();
        std::fs::write(dir.join("agent_managed/tunnels.json"), text).unwrap();
        let nodes = AgentNodes::new(&dir, Weak::new());
        let kept = nodes.kept();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept.values().next(), Some(&spec()));
        let mut other = spec();
        other.enrollment = "enr_01JD0000000000000000000002".parse().unwrap();
        nodes.change_kept(|all| {
            all.insert(other.enrollment.clone(), other.clone());
        });
        assert_eq!(nodes.kept().len(), 2, "the readable one kept through a write");
        std::fs::write(dir.join("agent_managed/tunnels.json"), b"not json").unwrap();
        assert!(nodes.kept().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn enrollment(id: &str, transport: AgentManagedTransport) -> Enrollment {
        Enrollment {
            id: id.parse().unwrap(),
            kind: pill_proto::EnrollKind::Node,
            digest: format!("sha256:{}", "0".repeat(64)),
            multi: false,
            made_at: 1,
            expires_at: 2,
            max_uses: None,
            uses: 0,
            revoked: false,
            joined: Vec::new(),
            via: None,
            by: None,
            review: false,
            agent_managed: Some(AgentManagedNode {
                integration_id: "dev.pill.hetzner-cloud".into(),
                integration_name: "Hetzner Cloud".into(),
                profile_id: "ipf_01JD0000000000000000000001".parse().unwrap(),
                external_id: None,
                label: "Build box".into(),
                owner_project: Some("prj_01JD0000000000000000000001".parse().unwrap()),
                owner_thread: Some("thr_01JD0000000000000000000001".parse().unwrap()),
                transport,
                persistent: false,
                host_display: Some("203.0.113.8".into()),
                created_at: 1,
            }),
        }
    }

    /// A hub whose gateway is on one IP without a loopback listener leaves
    /// it to serve while no sandbox is awake and no server is attached over
    /// SSH, and starts it again for one as soon as either comes: a server
    /// attached, a thread's sandbox made. A failed attach needs none.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_gateway_is_started_again_for_loopback_only_for_a_server_or_a_sandbox() {
        use crate::sandbox_links::{Binding, BindingState, DEFAULT_INBOUND};
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-agent-needs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("pill-gateway");
        std::fs::write(&program, "#!/bin/sh\ntrap 'exit 0' TERM\ni=0\nwhile [ $i -lt 300 ]; do sleep 0.2; i=$((i+1)); done\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        for by_server in [true, false] {
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let mut config = crate::Config::at(dir.join(format!("hub-{by_server}")));
            config.gateway = Some(program.clone());
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            config.models_listen = format!("100.64.0.10:{port}");
            std::fs::create_dir_all(&config.data).unwrap();
            crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            let kept = hub.gateway.as_ref().unwrap();
            let nodes = &hub.places.agent_nodes;
            let started = |starts: u64| async move {
                let by = std::time::Instant::now() + Duration::from_secs(20);
                while kept.view().starts < starts || kept.view().pid.is_none() {
                    assert!(std::time::Instant::now() < by, "start {starts} of the gateway never came: {:?}", kept.view());
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            };
            started(1).await;
            let warning = || {
                let access = hub.sandbox_links.model_access();
                assert_eq!(access["ready"], false, "{access}");
                let warning = access["warning"].as_str().unwrap().to_owned();
                assert!(warning.starts_with(crate::sandbox_links::NO_MODEL_ACCESS), "{warning}");
                warning
            };
            let on_demand = "restored automatically when a cloud sandbox or Agent-Managed server starts";
            assert!(!warning().contains(on_demand), "one only starting: {}", warning());

            // None could be had; looked at again, with nothing to need one.
            kept.moved_for_tests(kept.address(), None);
            let under_way = enrollment("enr_01JD0000000000000000000002", AgentManagedTransport::SshTunnel);
            nodes.fail_attach(&under_way.id, Some(&under_way), LOST);
            assert!(!nodes.need_gateway() && !hub.sandbox_links.need_gateway());
            hub.sandbox_links.gateway_may_be_needed();
            tokio::time::sleep(Duration::from_millis(1_000)).await;
            assert_eq!((kept.view().starts, kept.tunnel_address()), (1, None), "started again for nobody");
            assert!(warning().contains("no loopback address") && warning().contains(on_demand), "{}", warning());

            if by_server {
                nodes.attach_ssh_noted(&under_way);
                assert!(nodes.need_gateway());
            } else {
                let mut ids = pill_proto::IdGen::new();
                let made = Binding {
                    thread: ids.id(1),
                    provider: ids.id(1),
                    sandbox_id: String::new(),
                    link: ids.id(1),
                    state: BindingState::Creating,
                    isolated: false,
                    closed: false,
                    fresh: false,
                    workspace: String::new(),
                    inbound: DEFAULT_INBOUND.into(),
                    last_active_at: 1,
                    created_at: 1,
                    secret_key: "sandbox_thread:needs".into(),
                };
                hub.sandbox_links.put_binding_for_tests(&made).unwrap();
                assert!(hub.sandbox_links.need_gateway());
            }
            assert!(!warning().contains(on_demand), "needed already: {}", warning());
            started(2).await;
            assert!(kept.tunnel_address().is_some_and(|at| at.ip().is_loopback()), "started again with no loopback port");
            hub.stop().await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server kept attached needs the gateway on loopback, from its attach
    /// until it is let go; one whose attach failed does not.
    #[test]
    fn a_server_needs_the_gateway_from_its_attach_until_it_is_let_go() {
        let dir = std::env::temp_dir().join(format!("pill-agent-need-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nodes = AgentNodes::new(&dir, Weak::new());
        assert!(!nodes.need_gateway(), "no server");
        let row = enrollment("enr_01JD0000000000000000000001", AgentManagedTransport::SshTunnel);
        nodes.attach_ssh_noted(&row);
        assert!(nodes.need_gateway(), "being attached");
        nodes.fail_attach(&row.id, Some(&row), LOST);
        assert!(!nodes.need_gateway(), "its attach failed");
        let kept = spec();
        nodes.change_kept(|all| {
            all.insert(kept.enrollment.clone(), kept.clone());
        });
        assert!(nodes.need_gateway(), "its tunnel is kept");
        nodes.change_kept(|all| {
            all.remove(&kept.enrollment);
        });
        assert!(!nodes.need_gateway(), "let go");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An attach over SSH the record took and this hub never carried on
    /// (it stopped first) is said to have failed, to its project alone,
    /// once seen so two rounds running; never one under way, kept,
    /// joined, revoked or joining outbound.
    #[test]
    fn an_attach_the_hub_lost_as_it_stopped_says_so() {
        let nodes = AgentNodes::new(&std::env::temp_dir().join(format!("pill-agent-lost-{}", std::process::id())), Weak::new());
        let lost = enrollment("enr_01JD0000000000000000000001", AgentManagedTransport::SshTunnel);
        let under_way = enrollment("enr_01JD0000000000000000000002", AgentManagedTransport::SshTunnel);
        let outbound = enrollment("enr_01JD0000000000000000000003", AgentManagedTransport::OutboundJoin);
        let mut joined = enrollment("enr_01JD0000000000000000000004", AgentManagedTransport::SshTunnel);
        joined.joined.push("nod_01JD0000000000000000000001".into());
        let mut revoked = enrollment("enr_01JD0000000000000000000005", AgentManagedTransport::SshTunnel);
        revoked.revoked = true;
        let kept_one = enrollment("enr_01JD0000000000000000000006", AgentManagedTransport::SshTunnel);
        let mut kept = BTreeMap::new();
        let mut held = spec();
        held.enrollment = kept_one.id.clone();
        kept.insert(held.enrollment.clone(), held);
        nodes.attach_ssh_noted(&under_way);
        let all = [lost.clone(), under_way, outbound, joined, revoked, kept_one];
        nodes.note_lost(&all, &kept, 0);
        assert!(nodes.attaching(None).iter().all(|a| a.stage != Stage::Failed), "one round is not enough");
        nodes.note_lost(&all, &kept, 0);
        let failed: Vec<Attaching> = nodes.attaching(None).into_iter().filter(|a| a.stage == Stage::Failed).collect();
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert_eq!(failed[0].enrollment, lost.id);
        assert_eq!((failed[0].label.as_str(), failed[0].host.as_str(), failed[0].why.as_deref()), ("Build box", "203.0.113.8", Some(LOST)));
        let shop: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let other: ProjectId = "prj_01JD0000000000000000000002".parse().unwrap();
        assert_eq!(nodes.attaching(Some(&shop)).len(), 2);
        assert!(nodes.attaching(Some(&other)).is_empty(), "another project's is not told");
        nodes.note_lost(&all, &kept, 0);
        assert_eq!(nodes.attaching(None).iter().filter(|a| a.stage == Stage::Failed).count(), 1, "said once");
        // One whose token expired before the hub came back: never joined.
        let late = AgentNodes::new(&std::env::temp_dir().join(format!("pill-agent-late-{}", std::process::id())), Weak::new());
        late.note_lost(std::slice::from_ref(&lost), &BTreeMap::new(), 5);
        late.note_lost(&[lost], &BTreeMap::new(), 5);
        assert_eq!(late.attaching(None)[0].why.as_deref(), Some(NEVER_JOINED));
    }

    /// The scripts run on a server, here in a folder of the test's own: a
    /// join keeps its node's pid and a start script for boot; a restart
    /// ends that node's own process alone, never another `pill-node` on
    /// the server, and starts it again by its script; a tidy-up ends it
    /// and removes its boot line and script.
    // It reads `/proc`, as only Linux has it.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_scripts_end_their_own_node_alone_and_tidy_its_boot_line() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("pill-agent-scripts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (pill, home, bin) = (root.join("server/.pill"), root.join("home"), root.join("bin"));
        for dir in [pill.join("bin"), home.clone(), bin.clone(), root.join("other")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let exec = |path: &Path, text: &str| {
            std::fs::write(path, text).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let node = "#!/bin/sh\nwhile :; do sleep 1; done\n";
        exec(&pill.join("bin/pill-node"), node);
        exec(&root.join("other/pill-node"), node);
        let tab = root.join("crontab.txt");
        std::fs::write(&tab, "0 3 * * * backup # theirs\n").unwrap();
        // Read whole before it is written, as the real one does (a pipe's
        // stages run at once).
        exec(&bin.join("crontab"), &format!("#!/bin/sh\ncase \"$1\" in -l) cat '{0}' 2>/dev/null || exit 1;; -) t=\"$(cat)\"; printf '%s\\n' \"$t\" > '{0}';; esac\n", tab.display()));
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let run = |script: &str, args: &[&str], stdin: &str| {
            use std::io::Write;
            let mut child = std::process::Command::new("sh")
                .arg("-c")
                .arg(script)
                .arg("pill")
                .args(args)
                .env("PILL_SANDBOX_HOME", &pill)
                .env("HOME", &home)
                .env("PATH", &path)
                .env_remove("PILL_NODE_DATA")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        let alive = |pid: &str| std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.split_whitespace().nth(2) != Some("Z"));
        let args_of = |pid: &str| std::fs::read(format!("/proc/{pid}/cmdline")).map(|raw| String::from_utf8_lossy(&raw).replace('\0', " ")).unwrap_or_default();
        let until = |what: &str, ok: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while !ok() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        let pid_file = pill.join("agent-managed/pill-node.pid");
        let read_pid = || std::fs::read_to_string(&pid_file).unwrap_or_default().trim().to_owned();
        // Another node on the same server, paired by its member.
        let other = std::process::Command::new(root.join("other/pill-node")).arg("run").spawn().unwrap();
        let other_pid = other.id().to_string();

        run(JOIN, &["ws://127.0.0.1:31000"], "pj_token\n");
        until("the node's pid kept", &|| !read_pid().is_empty() && args_of(&read_pid()).contains("pill-node join"));
        let joined = read_pid();
        assert!(!pill.join("agent-managed/join-token").exists(), "the token's file is gone");
        let start = std::fs::read_to_string(pill.join("agent-managed/start")).unwrap();
        assert!(start.contains("PILL_HUB='ws://127.0.0.1:31000'") && start.contains(" run >> "), "{start}");
        let cron = std::fs::read_to_string(&tab).unwrap();
        assert!(cron.contains("# theirs") && cron.contains(&format!("@reboot sh '{}' # pill-agent-managed", pill.join("agent-managed/start").display())), "{cron}");

        run(RESTART, &["ws://127.0.0.1:31000"], "");
        until("its own node ended", &|| !alive(&joined));
        until("its node started again", &|| read_pid() != joined && args_of(&read_pid()).contains("pill-node run"));
        let restarted = read_pid();
        assert!(alive(&other_pid), "another pill-node on the server is never ended");
        // Started again twice: the first is ended, never both kept.
        run(RESTART, &["ws://127.0.0.1:31000"], "");
        until("the one before ended", &|| !alive(&restarted));
        until("started once more", &|| read_pid() != restarted && alive(&read_pid()));
        let last = read_pid();

        run(CLEANUP, &[], "");
        until("its node ended", &|| !alive(&last));
        assert!(alive(&other_pid), "another pill-node on the server is never ended");
        let cron = std::fs::read_to_string(&tab).unwrap();
        assert!(cron.contains("# theirs") && !cron.contains("pill-agent-managed"), "{cron}");
        assert!(!pill.join("agent-managed/start").exists() && !pid_file.exists());
        // Tidied again (the server tidied before): nothing to end, no fault.
        run(CLEANUP, &[], "");

        let _ = std::process::Command::new("kill").arg(&other_pid).status();
        let mut other = other;
        let _ = other.wait();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cloud_init_starts_the_node_in_the_background_after_its_install() {
        let snippet = cloud_init("curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --cli-only", "printf '%s' 'pj_x' | pill-node join --join-stdin --hub ws://hub:7801");
        assert!(snippet.starts_with("#cloud-config\nruncmd:\n"), "{snippet}");
        assert!(snippet.contains("[sh, -c, \"curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --cli-only\"]"), "{snippet}");
        assert!(snippet.contains("pill-node join --join-stdin --hub ws://hub:7801) > /var/log/pill-node-join.log 2>&1 < /dev/null &\"]"), "{snippet}");
    }
}
