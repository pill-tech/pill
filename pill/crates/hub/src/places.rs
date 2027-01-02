//! The hub's side of places (spec 18, `docs/places.md`).
//!
//! - At start the hub looks at its machine (its name and system) and at
//!   Tailscale (`tailscale status --json` and `tailscale serve status
//!   --json`, or `PILL_HUB_TAILSCALE_URL`), and tells the record
//!   (`hub.connection_found`). A tailnet address is given only when
//!   `tailscale serve` proxies https to the hub's port for screens;
//!   otherwise the record is given the one line that sets it up. Nothing is
//!   fetched: the Tailscale program is asked, on this machine. The socket's
//!   `connection_refresh` has it look again ([`Places::refresh`]).
//! - A join or pairing token is made here, from random bytes, and shown
//!   once: the record is given only its digest, and the token is put into
//!   the first answer alone.
//! - A pairing link is the hub's address with the hub's key and the token
//!   after the `#`, which a browser never sends anywhere.
//! - `workspace.turn_off_hub` stops the hub's process once the record has
//!   paused every node.
//! - `hub.move_preflight` checks a move before it starts.

use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use pill_proto::command::*;
use pill_proto::reads::MovePreflight;
use pill_proto::*;
use serde_json::{json, Value};
use tokio::sync::watch;

use crate::config::Config;
use crate::keys::{digest, random_hex, Keys};
use crate::record::Record;

/// How many providers' plugins are asked at once, when all of them are.
const PROVIDERS_AT_ONCE: usize = 8;

/// How long each provider has to be counted as one is added or changed,
/// unless set (`Config::sandbox_count_within_ms`). The rounds of
/// [`Places::counting`] give each all the time its call may take.
pub(crate) const COUNT_WITHIN: Duration = Duration::from_secs(10);

/// How soon the record is told of the pauses again, after it could not be
/// ([`Places::telling_pauses`]).
const PAUSES_AGAIN: Duration = Duration::from_secs(5);

/// Runs each to its end, [`PROVIDERS_AT_ONCE`] at a time.
async fn a_few_at_once(each: Vec<impl std::future::Future<Output = ()>>) {
    futures_util::StreamExt::for_each(futures_util::StreamExt::buffer_unordered(futures_util::stream::iter(each), PROVIDERS_AT_ONCE), |()| std::future::ready(())).await;
}

pub struct Places {
    pub(crate) config: Arc<Config>,
    pub(crate) record: Record,
    pub(crate) keys: Arc<Keys>,
    /// Where nodes are taken, once the hub listens.
    pub(crate) nodes_at: OnceLock<SocketAddr>,
    /// Why nodes on other machines are not taken there yet: this machine
    /// does not have the address now ([`Places::nodes_waiting`]).
    nodes_waiting: std::sync::Mutex<Option<String>>,
    /// Held from a look at Tailscale until what it found is kept, so of two
    /// looks at once the older never lands last.
    finding: tokio::sync::Mutex<()>,
    /// Set when the member turned the hub off: the process stops.
    pub(crate) turned_off: watch::Sender<bool>,
    /// Set once this hub is demoted by a move: nothing more is let in or
    /// run here.
    pub(crate) demoted: watch::Sender<bool>,
    /// The sandbox providers' plugins: shared with heavy jobs and the
    /// smoke check, so what they make or destroy is never listed stale.
    pub(crate) sandboxes: Arc<crate::sandboxes::Sandboxes>,
    /// The nodes' connections, once made: how each is now.
    pub(crate) nodes: OnceLock<crate::nodes::Nodes>,
    /// Dictation: the models on the hub's disk, and transcribing.
    pub dictation: Arc<crate::dictation::Dictation>,
    /// Read aloud: the voice models on the hub's disk, and speaking.
    pub tts: Arc<crate::tts::Tts>,
    /// The rollout of updates, once the hub runs one.
    pub fleet: OnceLock<Arc<crate::fleet::Fleet>>,
    /// The hub's Ed25519 key at the pill.link relay, kept sealed in keys.db.
    /// None when it could not be read or made: the relay is unavailable.
    pub(crate) relay_identity: Option<Arc<pill_link_client::HubIdentity>>,
    /// The hub's end of the relay, once started: how it is connected now.
    pub relay: OnceLock<Arc<crate::relay::Relay>>,
    /// Threads in cloud sandboxes of their own, once the hub runs them
    /// ([`Places::sandbox_links`]). Held weakly: the links hold these places,
    /// and the hub ([`crate::Hub::sandbox_links`]) holds the links.
    sandbox_links: crate::sandbox_links::HeldLinks,
    /// The hub's jobs, once it runs them: live sandbox job counts and caps.
    pub(crate) jobs: OnceLock<Arc<crate::jobs::Jobs>>,
    /// This machine's node runs under the hub now: `/healthz`'s
    /// `local_node` ([`crate::front::HubIds::local_node`]). Set once the
    /// hub starts it; cleared first thing when a demotion stops it, and
    /// when that node is revoked (`node.revoke` of the workspace's
    /// `local_node`).
    pub(crate) local_node_on: Arc<std::sync::atomic::AtomicBool>,
    /// Agent-Managed nodes: their attaches over SSH and their tunnels.
    pub agent_nodes: Arc<crate::agent_managed_nodes::AgentNodes>,
}

/// What the hub found of Tailscale on its machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TailscaleFound {
    /// The hub's https address on the tailnet, while `tailscale serve`
    /// proxies it.
    pub url: Option<String>,
    /// Tailscale runs and serves nothing to the hub: the line that makes it.
    pub setup: Option<String>,
    /// Its program is here and did not answer (it hung, or failed): the
    /// rest is no more than a start goes on with, and says nothing of how
    /// Tailscale is.
    pub unanswered: bool,
}

/// What came of asking the Tailscale program at one path.
enum Asked {
    Said(Vec<u8>),
    /// No program is there, or none this user may run.
    NotThere,
    /// It is there, and hung or failed.
    NoAnswer,
}

/// What the hub found of the local network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LanFound {
    /// `http://<address>:<port>`, while the clients' address listens beyond
    /// this machine.
    pub url: Option<String>,
    /// It listens on this machine alone: what makes it listen on the
    /// network too.
    pub setup: Option<String>,
}

/// The local network as the clients' address `listen` says it: on
/// loopback alone, only the line that opens it; on every address
/// (`0.0.0.0`, `[::]`), this machine's own private address (`machine`,
/// asked whether an IPv6 one will do: only for `[::]`, as `0.0.0.0`
/// listens on IPv4 alone); on one private address, that one. A public
/// address, or none found, is no local network.
pub(crate) fn lan_found(listen: SocketAddr, machine: impl FnOnce(bool) -> Option<std::net::IpAddr>) -> LanFound {
    let port = listen.port();
    let ip = listen.ip();
    if ip.is_loopback() {
        return LanFound { url: None, setup: Some(pill_proto::places::lan_setup(port)) };
    }
    let v6 = ip.is_ipv6();
    let at = if ip.is_unspecified() { machine(v6).filter(|found| v6 || found.is_ipv4()) } else { Some(ip) };
    match at.filter(|ip| pill_proto::places::is_lan_address(*ip)) {
        Some(std::net::IpAddr::V4(v4)) => LanFound { url: Some(format!("http://{v4}:{port}")), setup: None },
        Some(std::net::IpAddr::V6(v6)) => LanFound { url: Some(format!("http://[{v6}]:{port}")), setup: None },
        None => LanFound::default(),
    }
}

/// This machine's address on the network its default route leaves by:
/// its private IPv4 address, else (with `v6`: the hub listens on `[::]`)
/// its private IPv6 one (`fd00::/8`). A UDP
/// socket is pointed at a documentation address (`192.0.2.1`,
/// `2001:db8::1`, never routed anywhere real): no packet is sent, the
/// system only picks the address it would send from.
pub(crate) fn machine_address(v6: bool) -> Option<std::net::IpAddr> {
    let from = |bind: &str, to: &str| -> Option<std::net::IpAddr> {
        let socket = std::net::UdpSocket::bind(bind).ok()?;
        socket.connect(to).ok()?;
        Some(socket.local_addr().ok()?.ip())
    };
    let v4 = from("0.0.0.0:0", "192.0.2.1:9");
    if !v6 || v4.is_some_and(pill_proto::places::is_lan_address) {
        return v4;
    }
    from("[::]:0", "[2001:db8::1]:9").filter(|ip| pill_proto::places::is_lan_address(*ip)).or(v4)
}

/// A token made for a command, shown once in its answer.
pub(crate) struct Minted {
    pub token: String,
}

impl Places {
    pub fn new(config: Arc<Config>, record: Record, keys: Arc<Keys>) -> Arc<Places> {
        let (turned_off, _) = watch::channel(false);
        let (demoted, _) = watch::channel(false);
        let sandboxes = Arc::new(crate::sandboxes::Sandboxes::new(keys.clone()));
        let trusted = crate::gateway::trusted_of(config.gateway_settings.as_deref());
        let dictation = crate::dictation::Dictation::new(config.data.clone(), keys.clone(), record.clone(), trusted.clone());
        let tts = crate::tts::Tts::new(config.data.clone(), keys.clone(), record.clone(), trusted);
        // Made once, on this machine; no network is touched.
        let relay_identity = match crate::relay::load_identity(&keys, &config.data) {
            Ok(identity) => Some(Arc::new(identity)),
            Err(err) => {
                eprintln!("pill-hub: the hub's relay key could not be read or made, so the pill.link relay is unavailable: {err}");
                None
            }
        };
        let data = config.data.clone();
        Arc::new_cyclic(|me| Places {
            agent_nodes: crate::agent_managed_nodes::AgentNodes::new(&data, me.clone()),
            config,
            record,
            keys,
            nodes_at: OnceLock::new(),
            nodes_waiting: std::sync::Mutex::new(None),
            finding: tokio::sync::Mutex::new(()),
            turned_off,
            demoted,
            sandboxes,
            nodes: OnceLock::new(),
            dictation,
            tts,
            fleet: OnceLock::new(),
            relay_identity,
            relay: OnceLock::new(),
            sandbox_links: crate::sandbox_links::HeldLinks::default(),
            jobs: OnceLock::new(),
            local_node_on: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        })
    }

    /// Changes to true once the hub is demoted by a move.
    pub fn demoted(&self) -> watch::Receiver<bool> {
        self.demoted.subscribe()
    }

    /// The hub was demoted: whatever watches says so.
    pub fn demote(&self) {
        let _ = self.demoted.send(true);
    }

    /// Changes to true when the member turns the hub off.
    pub fn turned_off(&self) -> watch::Receiver<bool> {
        self.turned_off.subscribe()
    }

    /// The hub's key as a pairing link names it: a short digest of the
    /// hub's own key, so a screen can tell it reached the hub that made the
    /// link. The key itself never leaves the hub.
    pub fn hub_key(&self) -> String {
        hub_key_of(self.keys.local_key())
    }

    /// The hub's Ed25519 public key, as a relay pairing link names it (43
    /// characters of base64url): what a screen checks end to end.
    pub fn relay_key(&self) -> Option<String> {
        self.relay_identity.as_ref().map(|identity| identity.hub_key().to_string())
    }

    /// The hub's key at the relay, to connect with.
    pub fn relay_identity(&self) -> Option<Arc<pill_link_client::HubIdentity>> {
        self.relay_identity.clone()
    }

    /// Threads in cloud sandboxes of their own, once the hub runs them.
    /// `Ok(None)`: it runs none. Err: the hub that ran them is gone, so
    /// whose a sandbox is, or whether a thread runs in one, is not known:
    /// what is weighed by it is refused, never let through as "in none".
    pub(crate) fn sandbox_links(&self) -> Result<Option<Arc<crate::sandbox_links::SandboxLinks>>, crate::sandbox_links::LinksGone> {
        self.sandbox_links.now()
    }

    /// [`Places::sandbox_links`] for what is only shown or noted: none once
    /// the hub that ran them is gone.
    pub(crate) fn sandbox_links_here(&self) -> Option<Arc<crate::sandbox_links::SandboxLinks>> {
        self.sandbox_links.here()
    }

    pub(crate) fn set_sandbox_links(&self, links: &Arc<crate::sandbox_links::SandboxLinks>) {
        self.sandbox_links.set(links);
    }

    /// As once the hub that ran the sandboxes is gone.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn lose_sandbox_links_for_tests(&self) {
        self.sandbox_links.lost_for_tests();
    }

    /// Tells the record what the hub found at start.
    pub async fn found(&self, clients: Option<SocketAddr>) {
        // It runs programs (`scutil`, `sw_vers`) and reads files: off the
        // reactor.
        let host = tokio::task::spawn_blocking(pill_proto::places::this_machine).await.unwrap_or_default();
        if let Err(err) = self.look(clients, Some(host)).await {
            eprintln!("pill-hub: what the hub found of its machine was not kept: {err}");
        }
    }

    /// Looks again at how screens reach the hub while it runs (a
    /// `tailscale serve` set up since it started), and tells the record.
    /// Refused, with nothing changed, where Tailscale does not answer: an
    /// address that works is never dropped because its program was slow.
    pub async fn refresh(&self, clients: Option<SocketAddr>) -> Result<(), Rejected> {
        self.look(clients, None).await
    }

    /// Finds how screens reach the hub and tells the record: with the
    /// machine it runs on (`host`) as the hub starts, without it again
    /// later.
    async fn look(&self, clients: Option<SocketAddr>, host: Option<HubHost>) -> Result<(), Rejected> {
        let _one = self.finding.lock().await;
        let tailscale = self.tailscale(clients.map(|address| address.port())).await;
        if tailscale.unanswered && host.is_none() {
            return Err(Rejected::Conflict { reason: "Tailscale on this machine did not answer, so how screens reach the hub is kept as it was: check that Tailscale is running, and try again".into() });
        }
        let local = clients.map(|address| format!("http://127.0.0.1:{}", address.port())).unwrap_or_default();
        let lan = self.lan(clients);
        let identity = self.relay_identity.as_ref();
        let found = ConnectionFound {
            refresh: host.is_none(),
            host,
            local,
            lan: lan.url,
            lan_setup: lan.setup,
            tailscale: tailscale.url,
            tailscale_setup: tailscale.setup,
            relay_available: Some(identity.is_some()),
            relay_hub_id: identity.map(|i| i.hub_id().to_string()),
            relay_hub_key: identity.map(|i| i.hub_key().to_string()),
        };
        // Never the same twice, or the record would take a second look in
        // one millisecond for the first said again.
        let id = format!("connection-found:{}:{}", crate::now_ms(), random_hex(4).map_err(|error| Rejected::Failed { error })?);
        self.record.hub(id, Command::HubConnectionFound(found)).await.map(|_| ())
    }

    /// The hub's address on the local network, as configured
    /// (`PILL_HUB_LAN_URL`), or as the clients' address and this machine's
    /// own address say. Nothing is sent anywhere to find it.
    fn lan(&self, clients: Option<SocketAddr>) -> LanFound {
        match self.config.lan_url.as_deref().map(str::trim) {
            Some("off") | Some("") => return LanFound::default(),
            Some(url) => return LanFound { url: Some(url.trim_end_matches('/').to_owned()), setup: None },
            None => {}
        }
        match clients {
            Some(listen) => lan_found(listen, machine_address),
            None => LanFound::default(),
        }
    }

    /// The hub's https address on the tailnet, as configured, or as the
    /// Tailscale program on this machine says: only while `tailscale serve`
    /// proxies https to `port`, where screens dial. Tailscale running and
    /// serving nothing there, the line that makes it.
    async fn tailscale(&self, port: Option<u16>) -> TailscaleFound {
        match self.config.tailscale_url.as_deref().map(str::trim) {
            Some("off") | Some("") => return TailscaleFound::default(),
            Some(url) => return TailscaleFound { url: Some(url.trim_end_matches('/').to_owned()), ..Default::default() },
            None => {}
        }
        let ask = |program: &'static str, args: &'static [&'static str]| async move {
            let run = tokio::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true).output();
            match tokio::time::timeout(Duration::from_secs(3), run).await {
                Ok(Ok(out)) if out.status.success() => Asked::Said(out.stdout),
                Ok(Err(err)) if matches!(err.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied) => Asked::NotThere,
                _ => Asked::NoAnswer,
            }
        };
        let programs = ["tailscale", "/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/usr/local/bin/tailscale", "/opt/homebrew/bin/tailscale"];
        let mut unanswered = false;
        for program in programs {
            let status = match ask(program, &["status", "--json"]).await {
                Asked::Said(status) => status,
                Asked::NotThere => continue,
                // Another of them may be the one that is set up.
                Asked::NoAnswer => {
                    unanswered = true;
                    continue;
                }
            };
            if tailnet_url(&status).is_none() {
                // Installed, and not running.
                return TailscaleFound::default();
            }
            let Some(port) = port else { return TailscaleFound::default() };
            let (served, unanswered) = match ask(program, &["serve", "status", "--json"]).await {
                Asked::Said(serve) => (served_url(&serve, port), false),
                Asked::NotThere | Asked::NoAnswer => (None, true),
            };
            let setup = served.is_none().then(|| pill_proto::places::tailscale_setup(port));
            return TailscaleFound { url: served, setup, unanswered };
        }
        TailscaleFound { unanswered, ..Default::default() }
    }

    /// The reviewer pairing link, said to the record at start: on a hub in
    /// review mode (`PILL_HUB_REVIEW_MODE`) its token's digest, member,
    /// days and uses; on any other hub, every reviewer link left from a
    /// review run revoked (nothing written when there is none). Answers
    /// the devices it revoked with a link that ended (a token rotated in
    /// place, or review mode switched off), whose lines the caller cuts.
    /// Run before the feed takes screens (`lib.rs`), so no reviewer line
    /// is open while a link that let it in is still live.
    pub async fn review_pairing(&self) -> Result<Vec<DeviceId>, String> {
        let at = crate::now_ms();
        let Some(review) = &self.config.review else {
            let ws = self.workspace().await.map_err(|err| err.to_string())?;
            if !ws.enrollments.iter().any(|e| e.review && !e.revoked) {
                return Ok(Vec::new());
            }
            let applied = self.record.hub(format!("review-pairing:off:{at}"), Command::HubReviewPairing(ReviewPairing::default())).await.map_err(|err| err.to_string())?;
            let revoked = revoked_devices(&applied.events);
            eprintln!("pill-hub: not in review mode: the reviewer pairing links left were revoked, and {} screens they let in", revoked.len());
            return Ok(revoked);
        };
        let token = review_token(&self.config.data, review.token.as_deref())?;
        let said = ReviewPairing { digest: Some(digest(&token)), member: review.member.clone(), days: review.days, max_uses: review.max_uses };
        let applied = self.record.hub(format!("review-pairing:{at}"), Command::HubReviewPairing(said)).await.map_err(|err| err.to_string())?;
        let revoked = revoked_devices(&applied.events);
        if let Output::Enrollment { expires_at, .. } = applied.output {
            let ws = self.workspace().await.map_err(|err| err.to_string())?;
            let e = ws.enrollments.iter().find(|e| e.review && !e.revoked && e.digest.eq_ignore_ascii_case(&digest(&token)));
            let (uses, is_revoked) = e.map_or((0, true), |e| (e.uses, e.revoked));
            eprintln!(
                "pill-hub: review mode: the reviewer pairing link pairs screens as {:?} with nobody asked ({uses} of {} used, until {expires_at}{}); `pill-hub review-link` prints it",
                review.member,
                review.max_uses,
                if is_revoked { ", revoked" } else { "" }
            );
        }
        Ok(revoked)
    }

    /// Why no node on another machine is taken now, while the hub waits for
    /// its address to be this machine's. None once they are.
    pub fn nodes_waiting(&self) -> Option<String> {
        self.nodes_waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(crate) fn nodes_wait(&self, why: Option<String>) {
        *self.nodes_waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = why;
    }

    /// Where a node on another machine dials: as configured, else the
    /// tailnet's host with the nodes' port, else where nodes are taken.
    pub fn nodes_url(&self, workspace: &Workspace) -> String {
        if let Some(url) = &self.config.nodes_url {
            return url.clone();
        }
        let port = self.nodes_at.get().map(|a| a.port()).unwrap_or(0);
        if let Some(host) = workspace.connection.base(Via::Tailscale).and_then(|url| host_of(&url)) {
            return format!("ws://{host}:{port}");
        }
        match self.nodes_at.get() {
            Some(address) => format!("ws://{address}"),
            None => format!("ws://{}", self.config.nodes),
        }
    }

    /// What a command needs from the hub before the record sees it: a
    /// token's digest, a plugin's fields, a sandbox stopped.
    pub(crate) async fn before(&self, command: &mut Command) -> Result<Option<Minted>, Rejected> {
        let mint = |kind: EnrollKind, multi: bool| -> Result<(String, String), Rejected> {
            let token = format!("{}{}", kind.prefix(multi), random_hex(18).map_err(|err| Rejected::Failed { error: err })?);
            let shown = digest(&token);
            Ok((token, shown))
        };
        match command {
            Command::NodeJoinToken(a) => {
                let (token, shown) = mint(EnrollKind::Node, a.multi)?;
                a.digest = shown;
                Ok(Some(Minted { token }))
            }
            // A server attached as an Agent-Managed node: its one-use join
            // token, and the integration's name as the hub's catalog says
            // it, never as the caller does.
            Command::AgentNodeAttach(a) => {
                a.integration_name = crate::integrations::catalog().get(a.integration_id.trim()).map(|entry| entry.name().to_owned()).unwrap_or_default();
                let (token, shown) = mint(EnrollKind::Node, false)?;
                a.digest = shown;
                Ok(Some(Minted { token }))
            }
            Command::DevicePairLink(a) => {
                let (token, shown) = mint(EnrollKind::Device, false)?;
                a.digest = shown;
                Ok(Some(Minted { token }))
            }
            Command::WorkspaceMoveHub(a) if a.dest.is_some() => {
                // The same move asked again keeps the token it was given.
                let ws = self.workspace().await?;
                if ws.hub_move.as_ref().is_some_and(|m| m.dest == a.dest) {
                    return Ok(None);
                }
                let (token, shown) = mint(EnrollKind::HubMove, false)?;
                a.digest = shown;
                Ok(Some(Minted { token }))
            }
            // A fresh look, a settings pane or the system's question means
            // something only now: for a node that is away it is refused,
            // and nothing is written, since nothing would ever be sent.
            Command::NodeCuaRefresh(OnNode { node })
            | Command::NodeCuaPermissionOpen(NodeCuaPermission { node, .. })
            | Command::NodeCuaPermissionRequest(NodeCuaPermission { node, .. })
                if self.nodes.get().is_some_and(|nodes| !nodes.speaks_cua_now(node)) =>
            {
                let id = node.as_str().to_owned();
                // Boxed: `before` is part of every command's future, which
                // must stay small on a worker's stack.
                let row = Box::pin(self.record.read(move |store| store.find::<Node>(&id))).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                // A node the record does not have is the record's to refuse.
                match row {
                    Some(row) => Err(Rejected::invalid(format!("{} is away: nothing was sent", row.name))),
                    None => Ok(None),
                }
            }
            // A fresh look at a machine's disk, and a cleanup now, mean
            // something only now: for a machine that is away, or runs a
            // pill.dev that does not do them, they are refused and nothing is
            // written, since nothing would be sent.
            Command::NodeStorageRefresh(OnNode { node }) | Command::NodeGcRun(NodeGcRun { node, .. })
                if self.nodes.get().is_some_and(|nodes| !nodes.says_now(node, pill_proto::storage::NODE_STORAGE_GC_FEATURE)) =>
            {
                let online = self.nodes.get().is_some_and(|nodes| nodes.online().contains(node));
                let id = node.as_str().to_owned();
                // Boxed, as above: `before` is part of every command's future.
                let row = Box::pin(self.record.read(move |store| store.find::<Node>(&id))).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                match row {
                    Some(row) if online => Err(Rejected::invalid(format!("{} runs a version of Pill without disk cleanup: update it, then try again", row.name))),
                    Some(row) => Err(Rejected::invalid(format!("{} is away: nothing was sent", row.name))),
                    None => Ok(None),
                }
            }
            // A fresh look at a Mac's Spotlight exclusions: the same.
            Command::NodeSpotlightRefresh(OnNode { node })
                if self.nodes.get().is_some_and(|nodes| !nodes.says_now(node, pill_proto::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE)) =>
            {
                let online = self.nodes.get().is_some_and(|nodes| nodes.online().contains(node));
                let id = node.as_str().to_owned();
                // Boxed, as above.
                let row = Box::pin(self.record.read(move |store| store.find::<Node>(&id))).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                match row {
                    Some(row) if online && row.is_mac() => Err(Rejected::invalid(format!("{} runs a version of Pill without Spotlight exclusions: update it, then try again", row.name))),
                    // No Mac: the record says so.
                    Some(row) if online || !row.is_mac() => Ok(None),
                    Some(row) => Err(Rejected::invalid(format!("{} is away: nothing was sent", row.name))),
                    None => Ok(None),
                }
            }
            // The machines the thread's calls went to this turn, as the hub
            // passed them on: never what the caller said.
            Command::ThreadCuaStop(a) if a.node.is_none() => {
                a.resolved_nodes = self.nodes.get().map(|nodes| nodes.remote_cua_driven(&a.thread)).unwrap_or_default();
                Ok(None)
            }
            Command::NodeEnableOnHub(_) if self.config.local_node.is_none() => {
                Err(Rejected::invalid("this hub was started with no node program, so it runs no node on its machine (PILL_HUB_LOCAL_NODE names it)"))
            }
            // An integrated one is added once its key is kept and has a
            // key's form; where its plugin is installed on this machine, the
            // plugin is asked with it too.
            Command::SandboxProviderAdd(a) if a.kind == SandboxKind::Integrated => {
                self.sandboxes.integrated_ready(a.plugin.trim(), a.credential.as_deref()).await.map_err(Rejected::invalid)?;
                Ok(None)
            }
            // A provider's new key is tried as an added one's is.
            Command::SandboxProviderUpdate(a) if a.credential.is_some() => {
                let ws = self.workspace().await?;
                let provider = ws.sandbox_providers.iter().find(|p| p.id == a.provider).cloned().ok_or_else(|| Rejected::invalid("no such sandbox provider"))?;
                let credential = a.credential.as_deref().map(str::trim).filter(|c| !c.is_empty());
                match provider.kind {
                    SandboxKind::Integrated => {
                        self.sandboxes.integrated_ready(provider.plugin.trim(), credential).await.map_err(Rejected::invalid)?;
                    }
                    SandboxKind::Custom => self.sandboxes.custom_ready(provider.plugin.trim(), &provider.name, credential).await.map_err(Rejected::invalid)?,
                }
                Ok(None)
            }
            Command::SandboxProviderUpdate(_) => Ok(None),
            // A plugin the member built is checked whole before it is
            // attached; refused with every check that failed.
            Command::PluginAttach(a) => {
                a.checked = None;
                let checked = match a.kind {
                    PluginAttachKind::Sandbox => {
                        let (validation, found) = self.sandboxes.validate(a.path.trim(), a.name.as_deref(), a.credential.as_deref()).await;
                        let Some((program, described)) = found.filter(|_| validation.ok) else {
                            return Err(Rejected::invalid(validation.refusal()));
                        };
                        PluginChecked::Sandbox {
                            program: program.display().to_string(),
                            name: described.name,
                            fields: described.fields,
                            capabilities: described.capabilities.clone(),
                            setup_url: described.setup_url,
                            tier: described.tier.map(Box::new),
                        }
                    }
                    PluginAttachKind::Channel => {
                        // Boxed: `before` is on every command's path, and a
                        // plugin's conformance run holds a lot.
                        let (validation, package) = Box::pin(crate::channels::validate_plugin(a.path.trim(), a.name.as_deref())).await;
                        let Some(package) = package.filter(|_| validation.ok) else {
                            return Err(Rejected::invalid(validation.refusal()));
                        };
                        let install = crate::channels::install_of(&package, PluginSource::File { path: package.dir.display().to_string() }).map_err(Rejected::invalid)?;
                        PluginChecked::Channel { install: Box::new(install) }
                    }
                };
                a.checked = Some(checked);
                Ok(None)
            }
            Command::SandboxProviderAdd(a) if a.kind == SandboxKind::Custom => {
                let described = self.sandboxes.describe(a.plugin.trim(), a.credential.as_deref()).await.map_err(Rejected::invalid)?;
                a.fields = Some(described.fields);
                a.capabilities = Some(described.capabilities.clone());
                a.setup_url = described.setup_url;
                a.tier = described.tier;
                if a.name.as_deref().is_none_or(|n| n.trim().is_empty()) {
                    a.name = Some(described.name);
                }
                Ok(None)
            }
            // A provider removed takes its threads' sandboxes with it: each
            // destroyed first, while the hub can still reach it, and never
            // left running and billing.
            Command::SandboxProviderRemove(a) => {
                let ws = self.workspace().await?;
                if let (Some(provider), Some(links)) = (ws.sandbox_providers.iter().find(|p| p.id == a.provider), self.sandbox_links()?) {
                    links.provider_removed(provider).await;
                }
                self.sandboxes.provider_left(&a.provider);
                Ok(None)
            }
            Command::SandboxStop(a) => {
                let ws = self.workspace().await?;
                let provider = ws.sandbox_providers.iter().find(|p| p.id == a.provider).cloned().ok_or_else(|| Rejected::invalid("no such sandbox provider"))?;
                if !provider.fields.stop_action {
                    return Err(Rejected::invalid(format!("{} does not offer stopping a sandbox", provider.name)));
                }
                let links = self.sandbox_links()?;
                let links = links.as_ref();
                let bound = links.and_then(|links| links.bound_thread(&provider.id, a.sandbox.trim()));
                // A thread's sandbox stopped now (`kill`): destroyed, as an
                // archived thread's is, its binding and secret dropped; the
                // thread's next turn makes it a fresh one.
                if let (Some(links), Some(thread), true) = (links, &bound, a.kill) {
                    links.teardown(thread, Some("the member stopped its sandbox for good")).await;
                    a.said = Some("destroyed".into());
                    return Ok(None);
                }
                // A thread's sandbox stopped to sleep: every grant it may
                // hold taken back first, then stopped, its link let go; it
                // sleeps until the thread's next turn wakes it.
                if let (Some(links), Some(_), false) = (links, &bound, a.kill) {
                    if let Some(said) = links.stop_sandbox(&provider, a.sandbox.trim()).await {
                        a.said = Some(said.map_err(Rejected::invalid)?);
                        return Ok(None);
                    }
                }
                // Any other (a job's) to go now: destroyed too, never only
                // stopped. On the heap: `before` is on every command's path.
                if a.kill {
                    Box::pin(crate::board::destroy_for_member(&self.record, self, &provider, a.sandbox.trim())).await.map_err(Rejected::invalid)?;
                    a.said = Some("destroyed".into());
                    return Ok(None);
                }
                let said = match self.sandboxes.stop(&provider, a.sandbox.trim(), false).await.map_err(Rejected::invalid)? {
                    crate::sandboxes::StopOutcome::Stopped(state) => state,
                    crate::sandboxes::StopOutcome::NotFound(why) => return Err(Rejected::invalid(why)),
                };
                // Stopped at its provider alone, nothing synced back: a job's
                // never is, and a thread's is above (`stop_sandbox`). One a
                // thread was bound to has its link let go all the same, and
                // sleeps until the thread's next turn wakes it.
                if let (Some(links), Some(_)) = (links, &bound) {
                    links.stopped(&provider.id, a.sandbox.trim()).await;
                }
                a.said = Some(said);
                Ok(None)
            }
            // A sleeping sandbox woken from Settings: a thread's, held and
            // reached again as its next turn would; any other woken at its
            // provider alone.
            Command::SandboxWake(a) => {
                let ws = self.workspace().await?;
                let provider = ws.sandbox_providers.iter().find(|p| p.id == a.provider).cloned().ok_or_else(|| Rejected::invalid("no such sandbox provider"))?;
                if !provider.effective_capabilities().resume {
                    return Err(Rejected::invalid(format!("{} cannot wake a stopped sandbox", provider.name)));
                }
                let sandbox = a.sandbox.trim().to_owned();
                if sandbox.is_empty() {
                    return Err(Rejected::invalid("name the sandbox to wake"));
                }
                let woken = match self.sandbox_links()? {
                    Some(links) => links.wake_sandbox(&provider, &sandbox).await,
                    None => None,
                };
                let said = match woken {
                    // Passing (no room, or busy, now) as the non-thread
                    // branch says it: try again later.
                    Some(woken) => woken.map_err(wake_rejected)?,
                    None => match self.sandboxes.resume(&provider, &sandbox).await.map_err(Rejected::invalid)? {
                        crate::sandboxes::ResumeOutcome::Running => "running".to_owned(),
                        crate::sandboxes::ResumeOutcome::Starting => "starting".to_owned(),
                        crate::sandboxes::ResumeOutcome::SnapshotExpired => return Err(Rejected::invalid(format!("{} no longer keeps this sandbox's snapshot", provider.name))),
                        crate::sandboxes::ResumeOutcome::NotFound => return Err(Rejected::invalid(format!("{} has no such sandbox", provider.name))),
                        // Passing, not what was asked: try again later.
                        crate::sandboxes::ResumeOutcome::CapacityExhausted(why) => return Err(Rejected::conflict(format!("{} has no room to wake this sandbox now; try again once another of its sandboxes stops ({why})", provider.name))),
                        crate::sandboxes::ResumeOutcome::Busy(why) => return Err(Rejected::conflict(format!("{} is busy and cannot wake this sandbox now; try again in a moment ({why})", provider.name))),
                        crate::sandboxes::ResumeOutcome::ProviderPaused(why) => return Err(Rejected::conflict(format!("{} is paused and cannot wake this sandbox now; try again once it is unpaused ({why})", provider.name))),
                    },
                };
                a.said = Some(said);
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// The answer, with what only this hub knows: the token, once, and the
    /// link or the commands it goes with. The hub is stopped when it was
    /// turned off.
    pub(crate) async fn after(&self, command: &Command, minted: Option<Minted>, mut applied: Applied) -> Applied {
        if asks_plugins_after(command, &applied.output) {
            // An integrated provider's fields are pill.dev's until its
            // plugin says its own; a changed one is checked again; any
            // added takes the sizes its plugin says (v1.2 `resources`).
            // On the heap: `after` is on every command's path.
            Box::pin(self.refresh_described()).await;
            Box::pin(self.count_now(Some(Duration::from_millis(self.config.sandbox_count_within_ms)))).await;
        }
        self.after_again(command, &applied);
        // A stop of a thread that drives a machine from elsewhere stops its
        // calls under way at once, and the hub passes none on for the rest
        // of its turn; a machine set anew tells the places again what they
        // may drive.
        if let Some(nodes) = self.nodes.get() {
            match (command, &applied.output) {
                (Command::ThreadCuaStop(a), Output::CuaAsked { .. }) => nodes.remote_cua_stop_thread(&a.thread),
                (Command::NodeCuaConfigure(_), Output::Done) => nodes.remote_cua_kick(),
                // Taken by the record: the machine is told now (it was
                // here, and spoke of its disk, in `before`).
                (Command::NodeStorageRefresh(OnNode { node }), Output::Done) => {
                    let frame = pill_proto::wire::HubFrame::StorageRefresh(pill_proto::wire::StorageRefreshFrame { id: storage_order_id("storage-refresh", node) });
                    if !nodes.outbox().send(node, &frame) {
                        eprintln!("pill-hub: node {node} went away before it was asked to measure its folder");
                    }
                }
                (Command::NodeSpotlightRefresh(OnNode { node }), Output::Done) => {
                    let frame = pill_proto::wire::HubFrame::SpotlightRefresh(pill_proto::wire::SpotlightRefreshFrame { id: storage_order_id("spotlight-refresh", node) });
                    if !nodes.outbox().send(node, &frame) {
                        eprintln!("pill-hub: node {node} went away before it was asked to look at its Spotlight exclusions");
                    }
                }
                (Command::NodeGcRun(NodeGcRun { node, dry_run }), Output::Done) => {
                    let frame = pill_proto::wire::HubFrame::RunGc(pill_proto::wire::RunGcFrame { id: storage_order_id("gc-run", node), dry_run: *dry_run });
                    if !nodes.outbox().send(node, &frame) {
                        eprintln!("pill-hub: node {node} went away before it was asked to clean its disk");
                    }
                }
                _ => {}
            }
        }
        // A computer-use order for a node that is away waits for it
        // (`Runner`'s `cua_pending`): the answer says so.
        // Only a restart, a release and a stop are kept (`CuaControl::
        // kept_while_away`); the other orders are refused in `before`.
        let kept = matches!(command, Command::NodeCuaRestart(_) | Command::NodeCuaReleaseLease(_) | Command::ThreadCuaStop(_));
        if let Output::CuaAsked { node, queued_offline } = &mut applied.output {
            *queued_offline = kept && self.nodes.get().is_some_and(|nodes| !nodes.speaks_cua_now(node));
        }
        // An Agent-Managed node detached or revoked: its tunnel is closed.
        match (command, &applied.output) {
            (Command::AgentNodeDetach(a) | Command::NodeDetachAgentManaged(a), Output::AgentNodeDetached { .. }) => {
                self.agent_nodes.let_go(&self.record, &a.node).await;
                if let Some(nodes) = self.nodes.get() {
                    nodes.forget_seen(&a.node);
                }
            }
            (Command::NodeRevoke(a), Output::Done) => self.agent_nodes.let_go(&self.record, &a.node).await,
            _ => {}
        }
        if let Command::WorkspaceTurnOffHub(_) = command {
            // Only once the record turned it off: never for an ask a
            // thread's call raised.
            if !matches!(applied.output, Output::Skipped { .. } | Output::Raised { .. }) {
                let _ = self.turned_off.send(true);
            }
        }
        let Some(minted) = minted else { return applied };
        let Output::Enrollment { enrollment, what, via, token, url, hub_key, install, join, snapshot_folder, .. } = &mut applied.output else {
            return applied;
        };
        let Ok(ws) = self.workspace().await else { return applied };
        *token = Some(minted.token.clone());
        match what {
            EnrollKind::Device => {
                // A direct link names the hub's `hpk_` key; a relay link its
                // Ed25519 key, in the relay's own form
                // (`<relay>/pair/<hub_id>#k=…&t=…`).
                // Both from the one read of the workspace above, so a relay
                // turned off meanwhile never pairs a direct link with the
                // relay's key.
                let direct = self.hub_key();
                let way = via.unwrap_or_else(|| ws.connection.default_via());
                let (link, key) = ws.connection.pair_link(way, &direct, &minted.token);
                *url = Some(link);
                *hub_key = Some(key);
            }
            // Over SSH, the token goes to the server's node alone, on its
            // stdin: the answer says how the attach stands, never the token.
            EnrollKind::Node if matches!(command, Command::AgentNodeAttach(a) if a.transport == AgentManagedTransport::SshTunnel) => {
                *token = None;
                if let Command::AgentNodeAttach(a) = command {
                    let managed = ws.enrollments.iter().find(|e| e.id == *enrollment).and_then(|e| e.agent_managed.clone());
                    self.agent_nodes.attach_ssh(enrollment.clone(), managed, a.ssh.clone().unwrap_or_default(), minted.token.clone(), self.record.now());
                }
            }
            EnrollKind::Node => {
                // The token goes in on standard input: `printf` is the
                // shell's own, so it is in no process's arguments, and the
                // node never puts it in its environment.
                let line = format!("printf '%s' '{}' | pill-node join --join-stdin --hub {}", minted.token, self.nodes_url(&ws));
                // An Agent-Managed server's is given as cloud-init too.
                *install = Some(match command {
                    Command::AgentNodeAttach(_) => crate::agent_managed_nodes::cloud_init(&self.config.install, &line),
                    _ => self.config.install.clone(),
                });
                *join = Some(line);
            }
            EnrollKind::HubMove => {
                let mode = match command {
                    Command::WorkspaceMoveHub(HubMoveTo { dest: Some(dest), .. }) => move_in_flag(dest),
                    _ => "--standalone",
                };
                *install = Some(self.config.install.clone());
                // One real folder, the same in the export and the move-in.
                let folder = format!("pill-hub-move-{}", chrono::Local::now().format("%Y%m%d-%H%M"));
                *join = Some(format!("pill-hub move-in ~/{folder} --token {} {mode}", minted.token));
                *snapshot_folder = Some(format!("~/{folder}"));
            }
        }
        applied
    }

    /// What `after` does that is the same done twice back to back (with a
    /// standalone move-in between, it would undo it), and that nothing else
    /// puts right: done with the answer the first time, and again for a
    /// command the record took before the hub could do it (a yes the hub
    /// was stopped in the middle of, told again under the same id:
    /// `WayIn::finish_held`). A recount and a minted token are not among
    /// it; turning the hub off is never done again.
    pub(crate) fn after_again(&self, command: &Command, applied: &Applied) {
        // A hub that runs a node on its machine again starts it there: the
        // mark a standalone move-in left goes.
        if let (Command::NodeEnableOnHub(_), Output::Done) = (command, &applied.output) {
            let _ = std::fs::remove_file(self.config.data.join(crate::mobility::STANDALONE_FILE));
        }
    }

    /// Reads what each provider's plugin says of itself, then counts each
    /// provider's active sandboxes, now and then, for the providers that
    /// report a count.
    pub fn counting(self: &Arc<Self>, every: Duration) -> tokio::task::JoinHandle<()> {
        let places = self.clone();
        tokio::spawn(async move {
            // Agent-Managed nodes are looked after on rounds of their own
            // (`AgentNodes::looked_after`), never behind a slow provider's
            // count, and stop with these.
            let upkeep = tokio::spawn(places.agent_nodes.clone().looked_after());
            struct StopsWith(tokio::task::JoinHandle<()>);
            impl Drop for StopsWith {
                fn drop(&mut self) {
                    self.0.abort();
                }
            }
            let _upkeep = StopsWith(upkeep);
            let mut ticker = tokio::time::interval(every);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                // What each plugin says of itself first: at start for rows
                // kept from before it said more, then for one upgraded
                // while the hub runs. Counted after, by what it says now.
                places.refresh_described().await;
                places.count_now(None).await;
            }
        })
    }

    /// Keeps the workspace's row saying which providers are paused by their
    /// operator (`hub.sandbox_paused`), as `places.targets` shows them: said
    /// at the start, so what a hub stopped meanwhile left there goes, then
    /// each time it changes. A pause seen again and again writes nothing.
    /// One the record did not take is said again: once it thaws where it was
    /// frozen for a move's copy, else after [`PAUSES_AGAIN`].
    pub fn telling_pauses(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let places = self.clone();
        tokio::spawn(async move {
            let mut told: Option<Vec<SandboxProviderId>> = None;
            let mut said = 0u64;
            loop {
                let (paused, until) = places.sandboxes.providers_paused_at(std::time::Instant::now());
                let mut wait = until.map(|until| until.saturating_duration_since(std::time::Instant::now()));
                if told.as_ref() != Some(&paused) {
                    said += 1;
                    let id = format!("sandbox-paused:{}:{said}", crate::now_ms());
                    match places.record.hub(id, Command::HubSandboxPaused(SandboxPaused { providers: paused.clone() })).await {
                        Ok(_) => told = Some(paused),
                        Err(frozen) if crate::record::is_frozen_out(&frozen) => {
                            if !places.record.thawed().await {
                                // Demoted: the hub that moved says its own.
                                return;
                            }
                            continue;
                        }
                        Err(_) => wait = Some(wait.map_or(PAUSES_AGAIN, |wait| wait.min(PAUSES_AGAIN))),
                    }
                }
                let ends = async {
                    match wait {
                        Some(wait) => tokio::time::sleep(wait).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    () = places.sandboxes.pause_moved() => {}
                    () = ends => {}
                }
            }
        })
    }

    /// One count of every provider that reports one or a list, a few at
    /// once, so one that hangs never holds up the others'. Given `within`,
    /// one not counted by then keeps the count it had: its plugin is
    /// stopped as the call is dropped.
    pub async fn count_now(&self, within: Option<Duration>) {
        let Ok(ws) = self.workspace().await else { return };
        // A provider that lists its sandboxes and gives no count is counted
        // by its list.
        let counted = ws.sandbox_providers.iter().filter(|p| p.fields.active_count || p.fields.live_sandboxes);
        let each = counted.map(|provider| async move {
            let count = self.sandboxes.count(provider);
            let got = match within {
                Some(within) => tokio::time::timeout(within, count).await.unwrap_or_else(|_| Err("not counted in time".into())),
                None => count.await,
            };
            let Ok(count) = got else { return };
            if provider.count == Some(count) {
                return;
            }
            let id = format!("sandbox-counted:{}:{}", provider.id, crate::now_ms());
            let _ = self.record.hub(id, Command::HubSandboxCounted(SandboxCounted { provider: provider.id.clone(), count })).await;
        });
        a_few_at_once(each.collect()).await;
    }

    /// What every provider's plugin says of itself now (`describe`): a
    /// provider whose fields or capabilities it says otherwise takes them
    /// (`hub.sandbox_described`), and its lists are read again. A few are
    /// asked at once, so one that hangs never holds up the others. One that
    /// cannot be run or does not describe itself (an integrated plugin not
    /// installed here) keeps what it has, quietly: this runs every minute.
    /// Once its plugin is installed, an integrated provider's row takes
    /// what its `describe` says too; its `fields` are read from there, but
    /// what its sandboxes can do stays pill.dev's own
    /// (`SandboxProvider::effective_capabilities`).
    pub async fn refresh_described(&self) {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let Ok(ws) = self.workspace().await else { return };
        let each = ws.sandbox_providers.iter().map(|provider| async move {
            let Ok(described) = self.sandboxes.describe_provider(provider).await else { return };
            let resources = described.resources.clone().sanitized();
            if provider.fields == described.fields && provider.capabilities == described.capabilities && provider.resources == resources {
                return;
            }
            self.sandboxes.forget_lists(provider);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let id = format!("sandbox-described:{}:{}:{seq}", provider.id, crate::now_ms());
            let _ = self.record.hub(id, Command::HubSandboxDescribed(SandboxDescribed { provider: provider.id.clone(), fields: described.fields, capabilities: described.capabilities, resources })).await;
        });
        a_few_at_once(each.collect()).await;
    }

    async fn workspace(&self) -> Result<Workspace, Rejected> {
        self.record
            .read(|store| store.find::<Workspace>(WORKSPACE_KEY))
            .await
            .map_err(|err| Rejected::Failed { error: err.to_string() })?
            .ok_or_else(|| Rejected::invalid("no workspace"))
    }
}

/// Whether the hub asks every sandbox provider's plugin about itself, and to
/// count, once the record took `command` and answered `output`
/// ([`Places::after`]): each may take its time, or hang.
pub(crate) fn asks_plugins_after(command: &Command, output: &Output) -> bool {
    matches!(output, Output::Done) && matches!(command, Command::SandboxProviderAdd(_) | Command::SandboxProviderUpdate(_) | Command::PluginAttach(PluginAttach { kind: PluginAttachKind::Sandbox, .. }))
}

/// Whether a command needs the hub before the record sees it: a token
/// made, a plugin asked, a sandbox stopped, the node on the hub's machine
/// started. Each is a member's alone, and none is done again for a command
/// told again.
pub fn acts_before(command: &Command) -> bool {
    // A stop that names no machine: the hub says first which machines it
    // passed the thread's calls to this turn (`resolved_nodes`), so the stop
    // reaches one whose lease report has not come yet, or that let go of an
    // idle lease mid-turn (`reduce::cua::thread_cua_stop`).
    pill_proto::hub_acts_first(command) || matches!(command, Command::ThreadCuaStop(a) if a.node.is_none())
}

/// How `pill-hub move-in` is told the machine runs once the hub is there.
pub fn move_in_flag(dest: &MoveDest) -> &'static str {
    match dest {
        MoveDest::Node { .. } => "--existing-node",
        MoveDest::New { mode: NewMachine::WithNode } => "--with-node",
        MoveDest::New { mode: NewMachine::Standalone } => "--standalone",
    }
}

/// Where a review hub keeps its reviewer link's token when none is given
/// (`PILL_HUB_REVIEW_TOKEN`): in its folder, its owner's alone.
pub const REVIEW_TOKEN_FILE: &str = "review-token";

/// A review hub's reviewer link token: the one given, else the one kept in
/// its folder, else one made now and kept there (mode 0600). Never shown:
/// `pill-hub review-link` prints the link on the hub's own machine.
pub fn review_token(data: &std::path::Path, given: Option<&str>) -> Result<String, String> {
    if let Some(token) = given {
        return Ok(token.to_owned());
    }
    let path = data.join(REVIEW_TOKEN_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let token = text.trim().to_owned();
            if !crate::config::review_token_ok(&token) {
                return Err(format!("{}: not a reviewer link's token (`pd_` and 32 to 128 letters or digits)", path.display()));
            }
            Ok(token)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let token = format!("pd_{}", random_hex(24)?);
            // Its owner's alone on every system: 0600, or an owner-only
            // access list on Windows.
            let mut file = crate::keys::os_store::private_file(&path)?;
            std::io::Write::write_all(&mut file, token.as_bytes()).map_err(|err| format!("{}: {err}", path.display()))?;
            Ok(token)
        }
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// The address `pill-hub review-link --url` names, read as a URL: an
/// `https` host, or `http` on this machine alone (`localhost` or
/// `127.0.0.1`), each with an optional port and path, and never a user or
/// password (`http://localhost:@elsewhere` names elsewhere), a query or a
/// fragment (the link's own `#k=…&t=…` follows it). Answered without a
/// trailing `/`.
pub fn review_link_base(given: &str) -> Result<String, String> {
    let refused = || format!("--url is the hub's https address, not {given:?}");
    let base = given.trim().trim_end_matches('/');
    if base.is_empty() || base.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return Err(refused());
    }
    let scheme_end = base.find("://").ok_or_else(refused)?;
    let local_only = match base[..scheme_end].to_ascii_lowercase().as_str() {
        "https" => false,
        "http" => true,
        _ => return Err(refused()),
    };
    let rest = &base[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    if authority.contains('@') || path.contains(['?', '#']) {
        return Err(refused());
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (inner, after) = v6.split_once(']').ok_or_else(refused)?;
            inner.parse::<std::net::Ipv6Addr>().map_err(|_| refused())?;
            let port = match after {
                "" => None,
                _ => Some(after.strip_prefix(':').ok_or_else(refused)?),
            };
            (&authority[..inner.len() + 2], port)
        }
        None => match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    if port.is_some_and(|port| port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().is_err()) {
        return Err(refused());
    }
    let host_ok = match local_only {
        true => host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1",
        false => host.starts_with('[') || (!host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') && !host.starts_with('.') && !host.contains("..")),
    };
    if !host_ok {
        return Err(refused());
    }
    Ok(base.to_owned())
}

/// The hub's key as a link names it: `hpk_` and the start of its digest.
pub fn hub_key_of(local_key: &str) -> String {
    let shown = digest(local_key);
    let hex = shown.strip_prefix("sha256:").unwrap_or(&shown);
    format!("hpk_{}", &hex[..hex.len().min(20)])
}

/// `https://<host>` from what `tailscale status --json` says of this machine.
pub fn tailnet_url(status: &[u8]) -> Option<String> {
    let status: Value = serde_json::from_slice(status).ok()?;
    if status["BackendState"].as_str().is_some_and(|s| s != "Running") {
        return None;
    }
    let name = status["Self"]["DNSName"].as_str()?.trim().trim_end_matches('.');
    (!name.is_empty()).then(|| format!("https://{name}"))
}

/// The https address on the tailnet at which `tailscale serve status --json`
/// says it proxies to the hub's `port` on this machine, from the root (`/`).
/// None when it serves nothing there, or serves it over plain http.
pub fn served_url(serve: &[u8], port: u16) -> Option<String> {
    let serve: Value = serde_json::from_slice(serve).ok()?;
    // Served in the background, or by a `tailscale serve` in a terminal
    // (`Foreground`, by session).
    let mut configs = vec![&serve];
    if let Some(sessions) = serve["Foreground"].as_object() {
        configs.extend(sessions.values());
    }
    let mut found: Vec<(u16, String)> = Vec::new();
    for config in configs {
        let Some(web) = config["Web"].as_object() else { continue };
        for (host_port, site) in web {
            let Some((host, on)) = host_port.rsplit_once(':') else { continue };
            let Ok(on) = on.parse::<u16>() else { continue };
            if host.is_empty() || config["TCP"][on.to_string()]["HTTPS"] != Value::Bool(true) {
                continue;
            }
            let Some(proxy) = site["Handlers"]["/"]["Proxy"].as_str() else { continue };
            if proxies_to(proxy, port) {
                found.push((on, if on == 443 { format!("https://{host}") } else { format!("https://{host}:{on}") }));
            }
        }
    }
    found.sort_by_key(|(on, _)| *on != 443);
    found.into_iter().next().map(|(_, url)| url)
}

/// Whether a `tailscale serve` proxy target is `port` on this machine:
/// `http://127.0.0.1:7420`, `http://localhost:7420/`, `127.0.0.1:7420` or
/// `localhost:7420`.
fn proxies_to(proxy: &str, port: u16) -> bool {
    let rest = proxy.trim();
    let rest = rest.strip_prefix("http://").unwrap_or(rest);
    let rest = rest.trim_end_matches('/');
    let Some((host, on)) = rest.rsplit_once(':') else { return false };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]") && on.parse::<u16>() == Ok(port)
}

/// The devices a record change said revoked (`device.revoked`).
pub(crate) fn revoked_devices(events: &[Event]) -> Vec<DeviceId> {
    events.iter().filter(|e| e.kind == EventKind::DeviceRevoked).filter_map(|e| DeviceId::parse(&e.row.id).ok()).collect()
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split("://").nth(1)?;
    let host = rest.split(['/', ':']).next()?;
    (!host.is_empty()).then(|| host.to_owned())
}

/// Refuses a thread the check of a move from or to a machine it is not told
/// of (`told`), in the words of one that is not there.
pub(crate) async fn preflight_told(record: &Record, asked: &MovePreflight, told: std::collections::HashSet<NodeId>) -> Result<(), String> {
    let local = record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.local_node))).await.map_err(|err| err.to_string())?;
    let to = match &asked.dest {
        MoveDest::Node { node } => Some(node),
        MoveDest::New { .. } => None,
    };
    if local.iter().chain(to).any(|node| !told.contains(node)) {
        return Err("no such node".into());
    }
    Ok(())
}

/// How many checks of a move of the hub one thread may run in a minute:
/// each walks the hub's data folder for its size (`folder_size`) (TP-2
/// Review 2 N7).
pub(crate) const THREAD_PREFLIGHTS_PER_MINUTE: usize = 2;

/// Whether a thread may check a move of the hub once more now, counted per
/// thread over the last minute, in this process.
pub(crate) fn thread_preflight_allowed(thread: &ThreadId) -> bool {
    static PREFLIGHTS: crate::way_in::PerThreadMinute = OnceLock::new();
    crate::way_in::per_thread_minute_allowed(&PREFLIGHTS, thread, THREAD_PREFLIGHTS_PER_MINUTE)
}

/// What a move of the hub would do: each check and the steps it takes.
pub async fn preflight(places: &Places, args: MovePreflight) -> Result<Value, String> {
    let record = &places.record;
    let (ws, all, threads) = record
        .read(|store| {
            let ws = store.find::<Workspace>(WORKSPACE_KEY)?;
            let nodes = store.all::<Node>()?;
            let threads = store.all::<Thread>()?;
            Ok((ws, nodes, threads))
        })
        .await
        .map_err(|err| err.to_string())?;
    let ws = ws.ok_or("no workspace")?;
    let local = ws.local_node.as_ref().and_then(|id| all.iter().find(|n| &n.id == id && !n.revoked));
    let has_node = local.is_some_and(|n| n.state != NodeState::Off);
    let from_name = ws.hub_host.as_ref().map(|h| h.name.clone()).filter(|n| !n.is_empty()).or_else(|| local.map(|n| n.name.clone())).unwrap_or_else(|| "this machine".into());
    let running: Vec<&Thread> = threads.iter().filter(|t| t.state == ThreadState::Running).collect();
    let on_local = local.map(|n| running.iter().filter(|t| t.node.as_ref() == Some(&n.id)).count()).unwrap_or(0);
    let old = if has_node { args.old_node.unwrap_or_default() } else { OldNode::Keep };
    let report = places.nodes.get().map(|n| n.list()).unwrap_or_default();
    let mut checks = Vec::new();
    let check = |name: &str, ok: bool, said: String| json!({ "name": name, "ok": ok, "said": said });
    let hub_version = crate::config::VERSION;
    let (to_name, to_os, role, ok_reach) = match &args.dest {
        MoveDest::Node { node } => {
            let row = all.iter().find(|n| &n.id == node && !n.revoked).ok_or("no such node")?;
            if ws.local_node.as_ref() == Some(node) {
                return Err(format!("the hub is on {} already", row.name));
            }
            let now = report.iter().find(|r| &r.id == node);
            let connected = now.is_some_and(|r| r.now.connected);
            let version = now.map(|r| r.now.version.clone()).unwrap_or_default();
            let same = version.is_empty() || version == hub_version;
            checks.push(check("Version", same, if version.is_empty() { format!("v{hub_version}") } else if same { format!("v{version} on both") } else { format!("v{hub_version} here, v{version} there") }));
            let beat = now.and_then(|r| r.now.heartbeat.as_ref().map(|h| h.at)).or(now.and_then(|r| r.now.last_seen));
            checks.push(check("Reachable", connected, match (connected, beat) {
                (true, Some(at)) => format!("Heartbeat {} s ago", ((crate::now_ms() - at) / 1000).max(0)),
                (true, None) => "Connected".into(),
                (false, _) => "Offline".into(),
            }));
            let role = if row.state == NodeState::Running { "Hub + node" } else { "Standalone hub" };
            (row.name.clone(), row.os.clone(), role, connected)
        }
        MoveDest::New { mode } => {
            checks.push(check("Version", true, format!("v{hub_version}, installed there")));
            checks.push(check("Reachable", true, "Joins with the move's token".into()));
            ("A new machine".into(), String::new(), if *mode == NewMachine::WithNode { "Hub + new node" } else { "Standalone hub" }, true)
        }
    };
    // The snapshot is staged, then put in place: room for two copies.
    let dir = places.config.data.clone();
    let (size, free) = tokio::task::spawn_blocking(move || (folder_size(&dir), free_bytes(&dir))).await.unwrap_or((0, None));
    let need = size.saturating_mul(2);
    let disk_ok = free.is_none_or(|free| free >= need);
    checks.push(check("Disk", disk_ok, match free {
        Some(free) if disk_ok => format!("Needs {}, {} free", megabytes(need), megabytes(free)),
        Some(free) => format!("Needs {}, only {} free", megabytes(need), megabytes(free)),
        None => format!("Needs {}", megabytes(need)),
    }));
    let sealed = places.config.keys_path().exists();
    checks.push(check("keys.db", true, if sealed { "Moves sealed".into() } else { "None yet".into() }));
    checks.push(check("Running threads", true, if running.is_empty() { "None".into() } else { format!("{} finish before the snapshot", running.len()) }));
    let mut plan = vec![
        "Preflight: version, disk, keys.db".to_owned(),
        "Pause the hub and let running turns finish".to_owned(),
        format!("Export a verified snapshot, then demote the hub on {from_name}"),
        format!("Copy the snapshot to {to_name}"),
        format!("Run move-in on {to_name} and start the hub there"),
    ];
    match &args.dest {
        MoveDest::New { mode: NewMachine::WithNode } => plan.push(format!("Start a new node on {to_name}")),
        MoveDest::Node { .. } => plan.push(format!("Point the node on {to_name} at the hub there")),
        MoveDest::New { mode: NewMachine::Standalone } => {}
    }
    if has_node {
        plan.push(match old {
            OldNode::Keep => format!("Reconnect {from_name} as a node"),
            OldNode::Pause => format!("Pause node on {from_name}"),
            OldNode::Off => format!("Turn off node on {from_name}"),
        });
    }
    Ok(json!({
        "ok": ok_reach && checks.iter().all(|c| c["ok"] == true),
        "from": { "name": from_name, "os": ws.hub_host.as_ref().map(|h| h.os.clone()).unwrap_or_default(), "has_node": has_node, "threads": on_local },
        "to": { "name": to_name, "os": to_os, "role": role },
        "old_node": if has_node { json!(old) } else { Value::Null },
        "checks": checks,
        "plan": plan,
    }))
}

/// The bytes free to this user on the filesystem that holds `dir`.
#[cfg(unix)]
pub(crate) fn free_bytes(dir: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: `path` is a NUL-terminated string and `stat` is written by
    // statvfs alone.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)]
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
pub(crate) fn free_bytes(_: &std::path::Path) -> Option<u64> {
    None
}

/// How much the hub's folder holds: the record, transcripts and keys.
fn folder_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => folder_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// A thread's sandbox a member's wake could not wake, refused as the
/// non-thread branch refuses its provider's own answer: passing (out of
/// room, or busy, now) a conflict to try again later; anything else
/// invalid.
fn wake_rejected(unwoken: crate::sandbox_links::Unwoken) -> Rejected {
    if unwoken.transient {
        Rejected::conflict(unwoken.why)
    } else {
        Rejected::invalid(unwoken.why)
    }
}

pub(crate) fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb >= 1000.0 {
        format!("{:.2} GB", mb / 1000.0)
    } else if mb >= 10.0 {
        format!("{} MB", mb.round())
    } else {
        format!("{mb:.1} MB")
    }
}


/// An order's id for a machine's disk (`kind:<node>:<random>`): new each
/// time, so a node that notes the orders it carried out once carries out
/// each one asked for, and never one twice.
fn storage_order_id(kind: &str, node: &NodeId) -> String {
    let nonce = random_hex(8).unwrap_or_else(|_| format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
    format!("{kind}:{node}:{nonce}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread's sandbox its wake found out of room or busy is refused
    /// as a conflict (try again later), as one woken at its provider alone
    /// is; one that failed otherwise stays invalid.
    #[test]
    fn a_thread_sandbox_wake_out_of_room_or_busy_is_a_conflict() {
        let unwoken = |why: &str, transient: bool| crate::sandbox_links::Unwoken { why: why.into(), transient, cap: None };
        assert_eq!(wake_rejected(unwoken("Mock has no room to wake this thread's sandbox now", true)), Rejected::conflict("Mock has no room to wake this thread's sandbox now"));
        assert_eq!(wake_rejected(unwoken("Mock is busy and cannot wake this thread's sandbox now", true)), Rejected::conflict("Mock is busy and cannot wake this thread's sandbox now"));
        assert_eq!(wake_rejected(unwoken("the sandbox is being destroyed", false)), Rejected::invalid("the sandbox is being destroyed"));
    }

    /// The token file is its owner's alone by its own mode or access list,
    /// not its folder's: a hub's data folder is private too, so only a
    /// folder everyone may read tells the two apart.
    #[test]
    fn a_review_token_made_in_a_folder_open_to_everyone_is_still_its_owners_alone() {
        let dir = std::env::temp_dir().join(format!("pill-review-token-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(REVIEW_TOKEN_FILE);
        #[cfg(unix)]
        let token = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            let token = review_token(&dir, None).unwrap();
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
            token
        };
        #[cfg(windows)]
        let token = {
            use pill_platform::storage::{OsStorage, PrivateStorage};
            // Everyone (S-1-1-0) may read the folder and what is made in it.
            let granted = std::process::Command::new("icacls").arg(&dir).args(["/grant", "*S-1-1-0:(OI)(CI)R"]).output().unwrap();
            assert!(granted.status.success(), "{granted:?}");
            let beside = dir.join("beside");
            std::fs::write(&beside, b"x").unwrap();
            let err = OsStorage.check_private(&beside).unwrap_err().to_string();
            assert!(err.contains("S-1-1-0"), "a plain file here takes the folder's list: {err}");
            let token = review_token(&dir, None).unwrap();
            OsStorage.check_private(&file).unwrap();
            token
        };
        assert_eq!(review_token(&dir, None).unwrap(), token, "the one kept is given again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_review_link_names_an_https_host_or_this_machine_and_never_a_user() {
        for (given, base) in [
            ("https://review-hub.example/", "https://review-hub.example"),
            ("https://review-hub.example:8443/pill", "https://review-hub.example:8443/pill"),
            ("https://[2001:db8::1]:443", "https://[2001:db8::1]:443"),
            ("http://localhost", "http://localhost"),
            ("http://localhost:8080/", "http://localhost:8080"),
            ("http://127.0.0.1:3000", "http://127.0.0.1:3000"),
        ] {
            assert_eq!(review_link_base(given).as_deref(), Ok(base), "{given}");
        }
        for given in [
            "",
            "review-hub.example",
            "ftp://review-hub.example",
            "http://review-hub.example",
            "http://localhost:@evil.example",
            "http://localhost@evil.example",
            "http://127.0.0.1:80@evil.example",
            "https://user:pass@review-hub.example",
            "https://@review-hub.example",
            "http://localhost.evil.example",
            "http://127.0.0.1.evil.example",
            "http://localhost\\@evil.example",
            "http://localhost:/",
            "http://localhost:99999",
            "http://localhost:80x",
            "https://review-hub.example/?t=x",
            "https://review-hub.example/#k=x",
            "https://",
            "https://review hub.example",
            "https://[::1",
            "https://[::1]x",
        ] {
            assert!(review_link_base(given).is_err(), "{given:?} is refused");
        }
    }

    #[test]
    fn the_local_network_is_offered_only_while_the_clients_address_listens_beyond_this_machine() {
        let at = |s: &str| s.parse::<SocketAddr>().unwrap();
        let home = |_: bool| Some("192.168.1.20".parse().unwrap());
        // Loopback alone: no address, and the line that opens it.
        for listen in ["127.0.0.1:7420", "[::1]:7420"] {
            let found = lan_found(at(listen), |_| panic!("not asked: loopback is no network"));
            assert_eq!(found.url, None, "{listen}");
            assert!(found.setup.as_deref().is_some_and(|s| s.contains("PILL_HUB_CLIENTS=0.0.0.0:7420")), "{listen}: {found:?}");
        }
        // Every address: this machine's own private one.
        assert_eq!(lan_found(at("0.0.0.0:7420"), home), LanFound { url: Some("http://192.168.1.20:7420".into()), setup: None });
        assert_eq!(lan_found(at("[::]:7420"), home).url.as_deref(), Some("http://192.168.1.20:7420"));
        // One private address: that one, with no need to look.
        assert_eq!(lan_found(at("10.0.0.5:9000"), |_| panic!("not asked")).url.as_deref(), Some("http://10.0.0.5:9000"));
        assert_eq!(lan_found(at("[fd12::5]:9000"), |_| None).url.as_deref(), Some("http://[fd12::5]:9000"));
        // A private IPv6 address only for a listener on `[::]`: `0.0.0.0` listens on IPv4 alone.
        let fd = |v6: bool| -> Option<std::net::IpAddr> { v6.then(|| "fd12::7".parse().unwrap()) };
        assert_eq!(lan_found(at("[::]:7420"), fd).url.as_deref(), Some("http://[fd12::7]:7420"));
        assert_eq!(lan_found(at("0.0.0.0:7420"), fd), LanFound::default());
        // Even a finder that names an IPv6 address for `0.0.0.0` is not taken at its word.
        assert_eq!(lan_found(at("0.0.0.0:7420"), |_| Some("fd12::7".parse().unwrap())), LanFound::default());
        // A public address, the tailnet's, or none found: no local network, and nothing to set up.
        for (listen, machine) in [("0.0.0.0:7420", Some("100.101.102.103")), ("0.0.0.0:7420", Some("203.0.113.9")), ("0.0.0.0:7420", None), ("203.0.113.9:7420", None)] {
            let found = lan_found(at(listen), |_| machine.map(|m| m.parse().unwrap()));
            assert_eq!(found, LanFound::default(), "{listen} {machine:?}");
        }
    }

    #[test]
    fn the_tailnet_address_is_this_machines_name_there_while_tailscale_runs() {
        let status = br#"{"BackendState":"Running","Self":{"DNSName":"mbp.tail1234.ts.net.","TailscaleIPs":["100.64.0.1"]}}"#;
        assert_eq!(tailnet_url(status).as_deref(), Some("https://mbp.tail1234.ts.net"));
        assert_eq!(tailnet_url(br#"{"BackendState":"Stopped","Self":{"DNSName":"mbp.tail1234.ts.net."}}"#), None);
        assert_eq!(tailnet_url(b"not json"), None);
        assert_eq!(host_of("https://mbp.tail1234.ts.net/").as_deref(), Some("mbp.tail1234.ts.net"));
    }

    #[test]
    fn a_tailnet_address_is_given_only_while_tailscale_serve_proxies_https_to_the_hub() {
        // `tailscale serve --bg http://127.0.0.1:7420`.
        let served = br#"{"TCP":{"443":{"HTTPS":true}},"Web":{"mbp.tail1234.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:7420"}}}}}"#;
        assert_eq!(served_url(served, 7420).as_deref(), Some("https://mbp.tail1234.ts.net"));
        // Another port of this machine is not the hub.
        assert_eq!(served_url(served, 7421), None);
        // Nothing served: `{}`, or not json.
        assert_eq!(served_url(b"{}", 7420), None);
        assert_eq!(served_url(b"", 7420), None);
        // Over plain http on the tailnet, no: a browser needs https.
        let plain = br#"{"TCP":{"80":{"HTTP":true}},"Web":{"mbp.tail1234.ts.net:80":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:7420"}}}}}"#;
        assert_eq!(served_url(plain, 7420), None);
        // Under a path, the app's `/pill.json` is not the hub's: no.
        let under = br#"{"TCP":{"443":{"HTTPS":true}},"Web":{"mbp.tail1234.ts.net:443":{"Handlers":{"/pill":{"Proxy":"http://127.0.0.1:7420"}}}}}"#;
        assert_eq!(served_url(under, 7420), None);
        // Another https port, from a terminal's `tailscale serve`, with the
        // target written short.
        let fg = br#"{"Foreground":{"abc":{"TCP":{"8443":{"HTTPS":true}},"Web":{"mbp.tail1234.ts.net:8443":{"Handlers":{"/":{"Proxy":"localhost:7420"}}}}}}}"#;
        assert_eq!(served_url(fg, 7420).as_deref(), Some("https://mbp.tail1234.ts.net:8443"));
        // Port 443 first when both serve it.
        let both = br#"{"TCP":{"443":{"HTTPS":true},"8443":{"HTTPS":true}},"Web":{"mbp.tail1234.ts.net:8443":{"Handlers":{"/":{"Proxy":"http://localhost:7420/"}}},"mbp.tail1234.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:7420"}}}}}"#;
        assert_eq!(served_url(both, 7420).as_deref(), Some("https://mbp.tail1234.ts.net"));
        // A file or a text served at the root is not a proxy.
        let file = br#"{"TCP":{"443":{"HTTPS":true}},"Web":{"mbp.tail1234.ts.net:443":{"Handlers":{"/":{"Path":"/srv/www"}}}}}"#;
        assert_eq!(served_url(file, 7420), None);
        assert!(!proxies_to("http://10.0.0.2:7420", 7420));
        assert_eq!(pill_proto::places::tailscale_setup(7420), "tailscale serve --bg http://127.0.0.1:7420");
    }

    /// The providers paused by their operator as the workspace's row says
    /// them: cleared as the hub starts, told as one is seen paused and as its
    /// time runs out, and, where the record was frozen for a move's copy as
    /// that changed, as soon as it thaws, well before [`PAUSES_AGAIN`].
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_paused_providers_are_told_at_the_start_as_they_change_and_once_the_record_thaws() {
        let dir = std::env::temp_dir().join(format!("pill-telling-pauses-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = data.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&data.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        for plugin in ["boat.dev", "e2b.dev"] {
            let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: plugin.into(), name: None, credential: Some(format!("sandbox:{plugin}")), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false };
            record.apply(Envelope::new(format!("add-{plugin}"), Actor::Member { member: owner.clone() }, Command::SandboxProviderAdd(add))).await.unwrap();
        }
        let row = async || record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap();
        let providers = row().await.sandbox_providers;
        let [boat, e2b] = [0, 1].map(|n| providers[n].id.clone());
        // Under the 5 s after which a refusal is told again on its own.
        let told = async |what: &str, paused: &[&SandboxProviderId]| {
            let by = std::time::Instant::now() + Duration::from_secs(4);
            while !row().await.sandbox_paused.iter().eq(paused.iter().copied()) {
                assert!(std::time::Instant::now() < by, "{what}: {:?}", row().await.sandbox_paused);
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };

        // Left by a hub that stopped while one was paused.
        record.hub("left", Command::HubSandboxPaused(SandboxPaused { providers: vec![e2b.clone()] })).await.unwrap();
        let places = Places::new(Arc::new(Config::at(&data)), record.clone(), keys);
        let telling = places.telling_pauses();
        told("cleared at the start", &[]).await;
        places.sandboxes.note_provider_paused(&boat, "paused by operator");
        told("as one is seen paused", &[&boat]).await;

        // Frozen: what changes meanwhile waits, and only what is so by then is told.
        record.freeze(true).await;
        places.sandboxes.clear_provider_paused(boat.as_str());
        tokio::time::sleep(Duration::from_millis(200)).await;
        places.sandboxes.note_provider_paused(&e2b, "paused by operator");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(row().await.sandbox_paused, std::slice::from_ref(&boat), "nothing is written while frozen");
        record.freeze(false).await;
        told("as it thaws", &[&e2b]).await;

        // Seen so long ago that its time runs out 3 seconds from now.
        places.sandboxes.clear_provider_paused(e2b.as_str());
        told("as it is cleared", &[]).await;
        let Some(before) = std::time::Instant::now().checked_sub(places.sandboxes.pause_ttl() - Duration::from_secs(3)) else {
            panic!("this machine started less than two minutes ago");
        };
        places.sandboxes.note_provider_paused_at(&boat, "paused by operator", before);
        told("as one is seen paused a while ago", &[&boat]).await;
        told("as its time runs out, unasked", &[]).await;
        assert!(!telling.is_finished());

        // Demoted while it waits: nothing more is told here.
        let to = "https://elsewhere.example";
        let moving = pill_proto::command::HubMoveTo { to: Some(to.into()), keep_node: None, dest: None, old_node: None, digest: String::new() };
        record.apply(Envelope::new("move", Actor::Member { member: owner }, Command::WorkspaceMoveHub(moving))).await.unwrap();
        record.freeze(true).await;
        places.sandboxes.note_provider_paused(&boat, "paused by operator");
        tokio::time::sleep(Duration::from_millis(200)).await;
        record.hub("demoted", Command::HubDemoted(HubDemoted { to: to.into(), export_id: "x".into() })).await.unwrap();
        tokio::time::timeout(Duration::from_secs(4), telling).await.expect("the demotion ends the wait").unwrap();
        assert!(row().await.sandbox_paused.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod thread_preflights {
    use super::*;

    /// A thread checks a move of the hub a few times a minute at most,
    /// counted apart from every other thread's (TP-2 Review 2 N7).
    #[test]
    fn a_thread_checks_a_move_a_few_times_a_minute() {
        let one = ThreadId::parse("thr_01JD00000000000000000000M1").unwrap();
        let other = ThreadId::parse("thr_01JD00000000000000000000M2").unwrap();
        for _ in 0..THREAD_PREFLIGHTS_PER_MINUTE {
            assert!(thread_preflight_allowed(&one));
        }
        assert!(!thread_preflight_allowed(&one), "one more check than a minute allows");
        assert!(thread_preflight_allowed(&other), "another thread's checks were counted against it");
    }
}
