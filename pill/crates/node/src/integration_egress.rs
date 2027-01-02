//! What a call from elsewhere may reach on the network, and what it may run
//! (`#17089`): every proxied integration run ([`IntegrationRunSpec::proxied`])
//! reaches only the hosts its manifest and profile name
//! ([`IntegrationRunSpec::allowed_hosts`]), through a proxy of its own, and
//! runs only its own program and that program's interpreter.
//!
//! - **The proxy** ([`Egress`]): one per run, on a loopback port, started
//!   only when the run names hosts or address ranges (an offline CLI gets
//!   none, and every connection it makes is denied). HTTP/1.1
//!   `CONNECT host:port`, plain
//!   `http://` requests, and absolute-form `https://` ones (axios's way: the
//!   proxy makes the TLS connection itself, verified against the web's
//!   roots, its SNI the checked host) alone; `CONNECT` on 443 and the ports
//!   its manifest declares ([`IntegrationRunSpec::egress_ports`]) alone, its
//!   tunnel carrying TLS to that very host alone (its ClientHello is read
//!   whole first, [`pill_proto::client_hello`]: one that names another host,
//!   none, or hides it (an encrypted ClientHello), and anything but TLS, end
//!   it with nothing sent on, so an address many hosts share, a CDN's, leads
//!   to no other; Node's `fetch` tunnels plain `http://` too, so such a
//!   request gets no answer; on a port declared `smtp_starttls`, SMTP's own
//!   turn to TLS goes first, step by step and nothing else, [`starttls`],
//!   and the ClientHello after it is held the same), a
//!   request on 80 or 443, and a plain `http://` one carrying a credential
//!   header (`Authorization`, `Cookie`, `*-Token`, `*-Api-Key`...) refused
//!   before any lookup ([`credential_header`]); a host on the run's
//!   list alone ([`host_matches_allowlist`]); its name
//!   resolved once on the node, every address it gives public
//!   ([`ip_is_public`]), and the connection made to those very addresses
//!   (pinned: a rebinding name is never asked again). An address is
//!   reached in one way alone: `CONNECT` on 443 to a public one inside a
//!   range the run names ([`IntegrationRunSpec::allowed_cidrs`], a
//!   built-in's `permissions.network_cidrs`), dialed as it is with no name
//!   looked up, its tunnel carrying any protocol (Telegram's MTProto is not
//!   TLS). A plain request's
//!   `Host` must name the host it is sent to, and a redirect is passed back,
//!   never followed. At most [`CONNECTIONS_MOST`] at once; ten seconds for
//!   a request's head, a name and a connection. Nothing of a request (its
//!   host, path, query, headers or body) is ever logged. It stops, and every
//!   tunnel through it ends, when its run's [`Egress`] is dropped.
//! - **The OS denies every other connection.** macOS: Seatbelt denies all
//!   network but the proxy's port on `localhost` ([`seatbelt_rules`]; and,
//!   for `wacli`'s calls its own background sync answers, that sync's
//!   socket, by its exact path), and
//!   the DNS and Keychain services' Mach ports. Linux: preferably a user and
//!   network namespace of the run's own ([`Net::UserNetns`]: no interface
//!   but its own loopback, where the proxy's listening socket is made and
//!   handed to the node), else Landlock's TCP rules (ABI 4, Linux 6.7) that
//!   let it connect to the proxy's port alone ([`Net::LandlockTcp`]); both
//!   with a seccomp filter (no UDP, raw, packet or netlink socket, no
//!   `AF_UNIX` socket of its own nor datagram pair, no `listen`, `accept` or
//!   `accept4`, no `MSG_FASTOPEN` send, no `setsockopt(SOL_TCP, TCP_ULP)`, no
//!   namespaces, `ptrace`, mounts, keyrings, `bpf` or `io_uring`) and every
//!   inherited descriptor closed on exec. A kernel that can do neither cannot hold a call
//!   from elsewhere ([`net`] is `None`): the node says so and runs none.
//! - **Only its own program runs** ([`exec_allow`]): the program, its `#!`
//!   interpreter (two hops, `/usr/bin/env`'s target and the Python a
//!   `/bin/sh` wrapper starts, [`polyglot_target`], included), on Linux the
//!   dynamic loader those name, on macOS what the system's re-exec shims
//!   among them run in turn (`/bin/sh`'s selected shell, and the tool
//!   `xcrun` names for an Xcode shim in `/usr/bin`, [`shim_targets`]), and
//!   the dedicated folder a package was installed in (pill's own install, a
//!   Homebrew keg, a virtualenv, an npm package, a macOS framework's
//!   `.framework/Versions/<version>`); and the helpers its manifest names
//!   (`runtime.exec_helpers`: a Node-based CLI's `node`), each found on the node's
//!   own `PATH` ([`find_on_path`]) and held to the same rules, refused
//!   when its `#!` line runs a shell or a launcher, or it is the same file
//!   as `env` ([`helpers_found`]); Pill's own `pill-printenv`, which hands a
//!   config its secret, is found beside `pill-node` alone (in a temporary
//!   folder too, where Pill itself runs from one) and let in as that one
//!   file, never with the folder it is in ([`is_secret_env_helper`]);
//!   and never given `/bin/sh`'s shell. Never a
//!   folder it writes, a temporary folder, or a shared `bin` whole
//!   (`/usr/bin`, `/bin`, `/opt/homebrew/bin`, pill's own `bin`, any on its
//!   `PATH`): `ssh`, a shell, `curl` or a script it wrote are refused.
//!
//! **A browser's run** (`runtime.remote_browser`, an audited built-in's
//! alone; [`crate::integrations`]'s `remote_browser`) is held otherwise, and
//! no other run is: its proxy outlives the call ([`Egress::browser`]) and
//! lets it reach any host of the public web by its name, on 80 and 443 alone
//! ([`Policy::public_web`]): every address the name gives public, and none of
//! this machine's own networks' ([`on_link`]).
//!
//! What is left (`SECURITY.md`), said plainly:
//! - Inside a tunnel's TLS the proxy sees nothing: a request whose `Host`
//!   names another site of the same CDN than its SNI goes on, for the CDN to
//!   refuse.
//! - Under [`Net::LandlockTcp`] Landlock knows ports, not addresses, and
//!   the run is told its proxy's port (`HTTPS_PROXY`): code running inside
//!   a run (a script its interpreter runs, a plugin) may connect to any
//!   remote address on that one port number, a server of an attacker's
//!   listening on every port included. A namespace ([`Net::UserNetns`]) has
//!   no such gap. Ubuntu 24.04 and later restrict unprivileged user
//!   namespaces with AppArmor by default, so they get [`Net::LandlockTcp`].
//! - On Linux Landlock cannot take a folder back out of one it allows: the
//!   folders a program reads its libraries from (`/usr/lib`, `/opt`,
//!   `/nix/store`, `/snap`) stay readable whole, `bin` folders under them
//!   included.
//! - [`exec_allow`] bounds what is `execve`d, not what code runs: the CLI's
//!   own interpreter runs whatever it is given, and the dynamic loader a
//!   program names (allowed to run) may map any ELF file the run can read,
//!   one it wrote into its own folders included. The kernel's network
//!   confinement holds whatever runs.
//! - An npm CLI runs from its own package (`node_modules/<pkg>`) or pill's
//!   own install of it; a native helper in a sibling package (a pnpm, bun or
//!   yarn global install) is refused, so a Node CLI opted in for other
//!   machines is installed by pill.

use std::ffi::OsString;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures::StreamExt;
use futures::stream::FuturesUnordered;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use pill_proto::integrations_exec::{
    EgressPort, EgressPortSecurity, NETWORK_CIDRS_MOST, NetworkCidr, egress_ports_check, exec_helper_check, host_matches_allowlist, ip_is_public, network_cidr_check, network_host_check,
};
use tokio::net::TcpStream;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

mod starttls;

/// The ports a request is forwarded to; a tunnel reaches 443 and the run's
/// declared ports ([`Policy::tunnels`]).
pub(crate) const PROXY_PORTS: [u16; 2] = [80, 443];
/// The port any run's tunnel may be opened to, and the only one to an
/// address ([`Policy::address`]).
const TUNNEL_PORT: u16 = 443;
/// The most connections one run's proxy holds at once.
const CONNECTIONS_MOST: usize = 64;
/// The same of a browser's proxy, which every page open in it shares.
const BROWSER_CONNECTIONS_MOST: usize = 256;
/// How long a request's head, a name's resolution and a connection may take.
const WAIT: Duration = Duration::from_secs(10);
/// How long a connection to one of a name's addresses is waited on alone
/// before the next is tried beside it (RFC 8305's own advice).
const NEXT_ADDRESS: Duration = Duration::from_millis(250);
/// The most of a name's addresses tried at once: a name anybody chose may have
/// any number, and each holds a file of this process's.
const ADDRESSES_AT_ONCE: usize = 4;
/// How long a tunnel on a `smtp_starttls` port has in all to turn to TLS,
/// its ClientHello included: a server slow to greet (some wait
/// on purpose) has all of it, every other step [`WAIT`] at most, and none
/// holds one of [`CONNECTIONS_MOST`] for longer.
const STARTTLS_TOTAL_WAIT: Duration = Duration::from_secs(30);
/// The variables a proxied run's proxy is named in.
pub(crate) const PROXY_ENV: [&str; 6] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"];
/// The variables that would exempt a host from it: cleared from a proxied
/// run's environment and never set, not even empty (`#42419`: a set but
/// empty variable lets a CLI that expands `$NAME` in its arguments turn
/// `.$NO_PROXY.` into `..`). Unset reads as empty to every client that
/// reads them (curl, Go, Python, Node's undici, reqwest): none falls back to
/// a bypass list of its own.
pub(crate) const NO_PROXY_ENV: [&str; 2] = ["NO_PROXY", "no_proxy"];
/// Where telegram-mcp is told its proxy (it reads none of [`PROXY_ENV`]),
/// one more set of them per account by a suffix: every one of these is
/// cleared from a proxied run's environment, in any case, and only
/// [`telegram_proxy_env`] sets any.
pub(crate) const TELEGRAM_PROXY_ENV_PREFIX: &str = "TELEGRAM_PROXY_";
/// Where Shopify CLI is told its proxy: its own HTTP agent reads these and
/// none of [`PROXY_ENV`], which reach it only through a Node.js that knows
/// [`NODE_PROXY_ENV`] (22.21 or later; the CLI takes 22.12). Set beside
/// [`PROXY_ENV`], and cleared in any case.
pub(crate) const SHOPIFY_PROXY_ENV: [&str; 2] = ["SHOPIFY_HTTP_PROXY", "SHOPIFY_HTTPS_PROXY"];
/// That agent's [`NO_PROXY_ENV`]: cleared in any case and never set.
pub(crate) const SHOPIFY_NO_PROXY_ENV: &str = "SHOPIFY_NO_PROXY";
/// Node's switch for its built-in `fetch` (undici) to read [`PROXY_ENV`]:
/// on for a run with a proxy, never set for one without.
pub(crate) const NODE_PROXY_ENV: (&str, &str) = ("NODE_USE_ENV_PROXY", "1");

/// How the OS holds a proxied run's network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // each OS builds the others' too, for its tests
pub(crate) enum Net {
    /// macOS: Seatbelt denies every connection but the proxy's port on
    /// `localhost`; the proxy listens on the host's loopback.
    Seatbelt,
    /// Linux: a user and network namespace of the run's own. The run makes
    /// the proxy's listening socket on its own loopback and hands it to the
    /// node, which dials out from the host's.
    UserNetns,
    /// Linux without user namespaces: the proxy on the host's loopback,
    /// Landlock (ABI 4) letting the run connect to its port alone, and no
    /// socket but a TCP one.
    LandlockTcp,
    /// Windows (Phase 3A): an AppContainer with no network capability
    /// (`pill_platform::appcontainer`), loopback included: the offline tier
    /// (W0, [`w0`]). A run that names hosts is held by the proxied tier (W1,
    /// [`w1`]: the install's broker on a loopback port, which the filters of
    /// a one-time administrator setup let its package SID reach and nothing
    /// else), and refused where that setup is not whole
    /// ([`proxied_capability`]). [`net`] says this only on a Windows build
    /// the live N1–N16 matrix passed on ([`offline_capability`]).
    AppContainer,
}

impl Net {
    /// The feature a node says of it in its hello, beside egress
    /// confinement (`#17876` N5): read by the hub alone.
    pub(crate) fn feature(self) -> &'static str {
        match self {
            Net::Seatbelt => pill_proto::integrations_exec::INTEGRATION_EGRESS_SEATBELT_FEATURE,
            Net::UserNetns => pill_proto::integrations_exec::INTEGRATION_EGRESS_USER_NETNS_FEATURE,
            Net::LandlockTcp => pill_proto::integrations_exec::INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE,
            Net::AppContainer => pill_proto::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_FEATURE,
        }
    }
}

/// What this machine holds of a call from elsewhere, as its hello says it
/// ([`holds`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Holds {
    /// How the OS holds its network.
    pub(crate) net: Net,
    /// Whether a run may reach the hosts and address ranges it names:
    /// always, but on Windows,
    /// where that takes the proxied tier's (W1) one-time administrator
    /// setup; without it an offline run alone is held (W0).
    pub(crate) hosts: bool,
    /// Whether it holds a browser for a call from elsewhere
    /// ([`crate::integrations::browser_held`]): macOS's Seatbelt, and Linux
    /// where namespaces of its own can be made whole. Never Windows, nor
    /// Linux held by Landlock's TCP rules alone.
    pub(crate) browser: bool,
}

impl Holds {
    /// The features the hello says of it. Windows without its setup says its
    /// tier, that it holds an MCP server for its session's life, and helper
    /// programs alone, never the sandbox or egress
    /// confinement (`#54761` n2): the hub sends it only what reaches no
    /// network, and one from before knows neither word and sends it nothing.
    pub(crate) fn features(self) -> Vec<&'static str> {
        use pill_proto::integrations_exec::{
            INTEGRATION_EGRESS_APPCONTAINER_MCP_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE, INTEGRATION_EGRESS_CIDRS_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_PORTS_FEATURE,
            INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_REMOTE_BROWSER_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_UNIX_SOCKETS_FEATURE,
        };
        let mut said = Vec::new();
        if self.hosts {
            said.extend([INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_CIDRS_FEATURE, INTEGRATION_EGRESS_PORTS_FEATURE]);
        }
        said.extend([INTEGRATION_EXEC_HELPERS_FEATURE, self.net.feature()]);
        // The one way of holding a run that can name one local socket.
        if self.hosts && self.net == Net::Seatbelt {
            said.push(INTEGRATION_UNIX_SOCKETS_FEATURE);
        }
        // It holds a server itself ([`crate::mcp_host`]); one from before says
        // nothing of it, and is sent none.
        if self.net == Net::AppContainer {
            said.push(INTEGRATION_EGRESS_APPCONTAINER_MCP_FEATURE);
        }
        if self.hosts && self.net == Net::AppContainer {
            said.push(INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE);
        }
        if self.hosts && self.browser && matches!(self.net, Net::Seatbelt | Net::UserNetns) {
            said.push(INTEGRATION_REMOTE_BROWSER_FEATURE);
        }
        said
    }
}

/// What this machine holds of a call from elsewhere now, for the node whose
/// data folder is `data`: none where it can hold none ([`net`]). On Windows
/// the setup is read whole, as before each run ([`proxied_capability`]).
/// Blocks.
pub(crate) fn holds(data: &Path) -> Option<Holds> {
    net().map(|net| Holds { net, hosts: net != Net::AppContainer || proxied_capability(data).is_available(), browser: crate::integrations::browser_held(net) })
}

/// What this machine holds whatever its setup, with nothing slow read: on
/// Windows the offline tier alone (its build's number says it).
pub(crate) fn holds_unread() -> Option<Holds> {
    net().map(|net| Holds { net, hosts: net != Net::AppContainer, browser: crate::integrations::browser_held(net) })
}

/// What `read` finds within `limit`, else `unread`: a hello is not kept
/// waiting for a setup that does not answer. [`holds_otherwise`] finds what
/// it is later.
pub(crate) async fn holds_within(limit: Duration, read: impl Future<Output = Option<Holds>>, unread: impl FnOnce() -> Option<Holds>) -> Option<Holds> {
    match tokio::time::timeout(limit, read).await {
        Ok(holds) => holds,
        Err(_) => unread(),
    }
}

/// Returns once what `read` finds is no longer `said`, twice in a row: a
/// setup that could not be read for a moment is no change.
pub(crate) async fn holds_otherwise<F: Future<Output = Option<Holds>>>(said: Option<Holds>, every: Duration, read: impl Fn() -> F) {
    let mut last = said;
    loop {
        tokio::time::sleep(every).await;
        let now = read().await;
        if now != said && now == last {
            return;
        }
        last = now;
    }
}

/// How this machine holds a proxied run's network, if it can: `None`, and
/// it holds no call from elsewhere at all.
pub(crate) fn net() -> Option<Net> {
    #[cfg(target_os = "macos")]
    {
        crate::setup::runnable(Path::new("/usr/bin/sandbox-exec")).then_some(Net::Seatbelt)
    }
    #[cfg(target_os = "linux")]
    {
        let abi = linux::abi();
        if abi < 1 {
            None
        } else if linux::userns_works() {
            Some(Net::UserNetns)
        } else if abi >= 4 {
            Some(Net::LandlockTcp)
        } else {
            None
        }
    }
    #[cfg(windows)]
    {
        // The offline tier (W0), on a Windows build its live bypass tests
        // passed on ([`offline_capability`]). A run that names a host is
        // held only where the proxied tier's (W1) setup is whole too, asked
        // for each run ([`w1::plan`]).
        offline_capability().is_available().then_some(Net::AppContainer)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

/// The Windows builds the offline tier (W0) has passed its live N1-N16
/// bypass matrix on (wiki `architecture/windows/phase3a/appcontainer-live-matrix`
/// §3: Windows 11 26H2, build 26300, interactive and SSH logons, as a
/// standard user). Another build holds no call from elsewhere until the
/// matrix passes on it too and it is added here.
pub const W0_VERIFIED_BUILDS: &[u32] = &[26300];

/// The offline tier (W0) on a Windows build `build` (`None`: unread):
/// [`pill_platform::PlatformCapability::Available`] on a verified build
/// ([`W0_VERIFIED_BUILDS`]), else blocked, saying why. The proxied tier
/// (W1) needs its administrator setup besides ([`proxied_capability`]).
pub fn offline_capability_on(build: Option<u32>) -> pill_platform::PlatformCapability {
    match build {
        Some(build) if W0_VERIFIED_BUILDS.contains(&build) => pill_platform::PlatformCapability::Available,
        Some(build) => pill_platform::PlatformCapability::blocked(format!(
            "AppContainer confinement has not passed its live bypass tests (N1-N16) on Windows build {build} (passed on: {})",
            W0_VERIFIED_BUILDS.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
        )),
        None => pill_platform::PlatformCapability::blocked("this Windows build cannot be read, so whether AppContainer confinement holds on it is not known"),
    }
}

/// The offline tier (W0) on this machine: [`offline_capability_on`] its
/// Windows build. Blocked off Windows (there the OS's own sandboxes hold a
/// call, [`net`]).
pub fn offline_capability() -> pill_platform::PlatformCapability {
    #[cfg(windows)]
    {
        offline_capability_on(windows_build())
    }
    #[cfg(not(windows))]
    {
        pill_platform::PlatformCapability::blocked("AppContainer confinement is Windows'")
    }
}

/// The proxied tier (W1) on this machine, for the node whose data folder is
/// `data`: held on a build the offline tier is ([`offline_capability`]: W1
/// is that container plus one way out) where the one-time administrator
/// setup is whole now (`pill_platform::appcontainer::pool::capability`: its
/// manifest, every slot's exemption, every filter), else
/// [`pill_platform::PlatformCapability::RequiresAdministratorSetup`]. The
/// offline tier needs none of it.
pub fn proxied_capability(data: &Path) -> pill_platform::PlatformCapability {
    let offline = offline_capability();
    #[cfg(windows)]
    if offline.is_available() {
        return pill_platform::appcontainer::pool::capability(data);
    }
    let _ = data;
    offline
}

/// This Windows build's number (`RtlGetVersion`: the real one, never a
/// compatibility shim's).
#[cfg(windows)]
fn windows_build() -> Option<u32> {
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }
    let mut info = OsVersionInfoW { size: std::mem::size_of::<OsVersionInfoW>() as u32, major: 0, minor: 0, build: 0, platform: 0, service_pack: [0; 128] };
    // SAFETY: a structure of the size it says, filled by the call.
    (unsafe { RtlGetVersion(&mut info) } >= 0 && info.build > 0).then_some(info.build)
}

/// Why this machine cannot hold a proxied run's network (`net` is `None`).
fn cannot_confine() -> String {
    #[cfg(target_os = "linux")]
    {
        if linux::abi() < 1 {
            return "this machine's kernel has no Landlock (Linux 5.13 or later, with landlock among its security modules): a call from another machine or a sandbox is never run unconfined".into();
        }
        "this machine's kernel can hold a call's network in neither a namespace of its own (user namespaces are not allowed here) nor Landlock's TCP rules (Linux 6.7 or later): a call from another machine or a sandbox is never run unconfined".into()
    }
    #[cfg(target_os = "macos")]
    {
        "this Mac has no sandbox-exec: a call from another machine or a sandbox is never run unconfined".into()
    }
    #[cfg(windows)]
    {
        let offline = offline_capability();
        format!(
            "this Windows machine cannot hold an integration's call or MCP server ({}; one with network access also needs a one-time administrator setup): it is never run unconfined",
            offline.reason().unwrap_or("AppContainer confinement is not turned on")
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        "this system has no sandbox pill can hold a call from another machine in: it is never run unconfined".into()
    }
}

/// The run's hosts, each checked again here ([`network_host_check`]):
/// one that is not as the check says it refuses the run (fail closed).
pub(crate) fn hosts_checked(hosts: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for host in hosts {
        let checked = network_host_check(host)?;
        if checked != *host {
            return Err(format!("{checked} was sent written another way: a call from elsewhere is never run with a host the node did not check"));
        }
        if !out.contains(&checked) {
            out.push(checked);
        }
    }
    Ok(out)
}

/// The run's address ranges, each checked again here
/// ([`network_cidr_check`]): one that is not as the check says it, or more
/// than [`NETWORK_CIDRS_MOST`], refuses the run (fail closed).
pub(crate) fn cidrs_checked(cidrs: &[String]) -> Result<Vec<NetworkCidr>, String> {
    if cidrs.len() > NETWORK_CIDRS_MOST {
        return Err(format!("the run names {} address ranges: at most {NETWORK_CIDRS_MOST}", cidrs.len()));
    }
    let mut out: Vec<NetworkCidr> = Vec::new();
    for cidr in cidrs {
        if network_cidr_check(cidr)? != *cidr {
            return Err("an address range was sent written another way: a call from elsewhere is never run with one the node did not check".into());
        }
        let checked = NetworkCidr::parse(cidr)?;
        if !out.contains(&checked) {
            out.push(checked);
        }
    }
    Ok(out)
}

/// Whether a run is of Pill's own Telegram integration: its catalog id and
/// its program.
pub(crate) fn is_telegram(integration_id: &str, program: &str) -> bool {
    integration_id == "telegram" && program == "telegram-mcp"
}

/// The proxy a held Telegram run is told of, in telegram-mcp's own
/// variables: its egress proxy on the loopback, by HTTP `CONNECT`, the
/// address sent as it is (`RDNS` off: Telethon has only addresses), with
/// the run's `credentials` where a broker tells runs apart by them. None for
/// any other integration or program.
pub(crate) fn telegram_proxy_env(integration_id: &str, program: &str, port: u16, credentials: Option<(&str, &str)>) -> Vec<(&'static str, String)> {
    if !is_telegram(integration_id, program) {
        return Vec::new();
    }
    let mut env = vec![
        ("TELEGRAM_PROXY_TYPE", "http".to_owned()),
        ("TELEGRAM_PROXY_HOST", "127.0.0.1".to_owned()),
        ("TELEGRAM_PROXY_PORT", port.to_string()),
        ("TELEGRAM_PROXY_RDNS", "0".to_owned()),
    ];
    if let Some((user, password)) = credentials {
        env.extend([("TELEGRAM_PROXY_USERNAME", user.to_owned()), ("TELEGRAM_PROXY_PASSWORD", password.to_owned())]);
    }
    env
}

/// `env` as a proxied run of `program` is given it: every variable that
/// would say where its traffic goes taken out, whoever set it, then
/// `egress`'s own put in.
pub(crate) fn set_proxy_env(env: &mut std::collections::BTreeMap<String, String>, egress: &Egress, integration_id: &str, program: &str) {
    for name in PROXY_ENV.iter().chain(&NO_PROXY_ENV).chain([&NODE_PROXY_ENV.0]) {
        env.remove(*name);
    }
    env.retain(|name, _| {
        let name = name.to_ascii_uppercase();
        !name.starts_with(TELEGRAM_PROXY_ENV_PREFIX) && !SHOPIFY_PROXY_ENV.contains(&name.as_str()) && name != SHOPIFY_NO_PROXY_ENV
    });
    let telegram = egress.port().map(|port| telegram_proxy_env(integration_id, program, port, egress.proxy_credentials())).unwrap_or_default();
    for (name, value) in egress.env().into_iter().chain(telegram) {
        env.insert(name.to_owned(), value);
    }
}

// ------------------------------------------------------------ the run's proxy

/// One proxied run's network: the hosts and address ranges it may reach, the
/// port its proxy is named at (none for a run that names neither), and the proxy itself
/// once started ([`Egress::started`]). Dropped, its proxy stops accepting
/// and every connection through it ends.
pub(crate) struct Egress {
    hosts: Arc<[String]>,
    cidrs: Arc<[NetworkCidr]>,
    /// The ports it may tunnel to besides 443.
    ports: Arc<[EgressPort]>,
    port: Option<u16>,
    net: Net,
    /// Any host of the public web, for a browser's proxy
    /// ([`Egress::browser`]) and no other.
    public_web: bool,
    /// For one call that drives a browser: the browser's own proxy, which
    /// serves it and outlives it ([`Egress::through`]).
    browsers: Option<Arc<Egress>>,
    /// The proxy's listening socket on the host's loopback, until served.
    listener: Mutex<Option<std::net::TcpListener>>,
    /// The node's and the child's ends of the socket the child's own
    /// listening socket comes back on ([`Net::UserNetns`]), until spawned.
    #[cfg(target_os = "linux")]
    armed: Mutex<Option<(std::os::fd::OwnedFd, std::os::fd::OwnedFd)>>,
    tasks: Mutex<Vec<tokio::task::AbortHandle>>,
    stop: watch::Sender<()>,
    permits: Arc<Semaphore>,
    /// The install's broker and this run's credential, for a run held by
    /// the proxied tier on Windows ([`w1`]): it has no proxy of its own.
    #[cfg(windows)]
    proxied: Option<w1::Proxied>,
    #[cfg(test)]
    test: Option<Arc<TestNet>>,
}

impl std::fmt::Debug for Egress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Egress").field("hosts", &self.hosts.len()).field("cidrs", &self.cidrs.len()).field("port", &self.port).field("net", &self.net).finish_non_exhaustive()
    }
}

impl Drop for Egress {
    fn drop(&mut self) {
        for task in self.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain(..) {
            task.abort();
        }
        // `stop` goes with `self`: every connection's `changed()` ends.
    }
}

impl Egress {
    /// A proxied run's network as this machine holds it, its hosts, address
    /// ranges and declared ports checked again; its proxy's socket bound
    /// where it listens on the host's loopback (on Windows the broker of the
    /// node whose data folder is
    /// `install`, [`w1::plan`]). Fails closed: a machine that cannot hold
    /// it, a host, range or port not as checked, a socket that cannot be
    /// bound, and the run does not run.
    pub(crate) fn plan(hosts: &[String], cidrs: &[String], ports: &[EgressPort], install: &Path) -> Result<Egress, String> {
        let net = net().ok_or_else(cannot_confine)?;
        #[cfg(windows)]
        if !hosts.is_empty() || !cidrs.is_empty() {
            return w1::plan(hosts, cidrs, ports, install);
        }
        let _ = install;
        Egress::plan_with(hosts, cidrs, ports, net)
    }

    /// [`Egress::plan`], held as `net` says.
    pub(crate) fn plan_with(hosts: &[String], cidrs: &[String], ports: &[EgressPort], net: Net) -> Result<Egress, String> {
        let hosts = hosts_checked(hosts)?;
        let cidrs = cidrs_checked(cidrs)?;
        egress_ports_check(ports)?;
        let offline = hosts.is_empty() && cidrs.is_empty();
        if net == Net::AppContainer && !offline {
            // Held by the install's broker alone ([`w1::plan`]), never by a
            // proxy on a port of its own that no filter holds the run to.
            return Err("a call from another machine that reaches the network is held on Windows by the proxied tier alone: it is never run unconfined".into());
        }
        let (port, listener) = if offline {
            (None, None)
        } else if net == Net::UserNetns {
            // Free in a namespace made for this run alone.
            (Some(49152 + (uuid::Uuid::new_v4().as_u128() % (65000 - 49152 + 1)) as u16), None)
        } else {
            let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(|err| format!("the run's network proxy could not listen: {err}"))?;
            listener.set_nonblocking(true).map_err(|err| format!("the run's network proxy could not listen: {err}"))?;
            let port = listener.local_addr().map_err(|err| format!("the run's network proxy could not listen: {err}"))?.port();
            (Some(port), Some(listener))
        };
        let (stop, _) = watch::channel(());
        Ok(Egress {
            hosts: hosts.into(),
            cidrs: cidrs.into(),
            ports: ports.into(),
            port,
            net,
            public_web: false,
            browsers: None,
            listener: Mutex::new(listener),
            #[cfg(target_os = "linux")]
            armed: Mutex::new(None),
            tasks: Mutex::new(Vec::new()),
            stop,
            permits: Arc::new(Semaphore::new(CONNECTIONS_MOST)),
            #[cfg(windows)]
            proxied: None,
            #[cfg(test)]
            test: None,
        })
    }

    /// A browser's own proxy, on `listener` (its loopback's, or the host's,
    /// as `net` holds it), let to any host of the public web
    /// ([`Policy::public_web`]). It serves every call that drives the browser
    /// ([`Egress::through`]) until it is dropped or stopped.
    pub(crate) fn browser(listener: std::net::TcpListener, net: Net) -> Result<Egress, String> {
        if !matches!(net, Net::Seatbelt | Net::UserNetns) {
            return Err("this machine cannot hold a browser for another machine or a sandbox".into());
        }
        let port = listener.local_addr().map_err(|err| format!("the browser's network proxy could not listen: {err}"))?.port();
        let mut egress = Egress::plan_with(&[], &[], &[], net)?;
        egress.port = Some(port);
        egress.public_web = true;
        egress.permits = Arc::new(Semaphore::new(BROWSER_CONNECTIONS_MOST));
        egress.listener = Mutex::new(Some(listener));
        Ok(egress)
    }

    /// The network of one call that drives the browser `browser` is of: that
    /// proxy and no other, which goes on when the call ends.
    pub(crate) fn through(browser: &Arc<Egress>) -> Result<Egress, String> {
        let mut egress = Egress::plan_with(&[], &[], &[], browser.net)?;
        egress.port = browser.port;
        egress.browsers = Some(browser.clone());
        Ok(egress)
    }

    /// Ends the proxy and every connection through it, whoever still holds
    /// it.
    pub(crate) fn stop(&self) {
        for task in self.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain(..) {
            task.abort();
        }
        let _ = self.stop.send(());
    }

    /// The port its proxy is named at: none for a run that names no host
    /// and no address range.
    pub(crate) fn port(&self) -> Option<u16> {
        self.port
    }

    /// The user and password its proxy asks for: where runs share the
    /// install's broker (Windows, [`w1`]); a proxy one run alone can reach
    /// asks for none.
    pub(crate) fn proxy_credentials(&self) -> Option<(&str, &str)> {
        #[cfg(windows)]
        {
            self.proxied.as_ref().map(w1::Proxied::credentials)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// How the OS holds its network.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn net(&self) -> Net {
        self.net
    }

    /// The variables its program is given, set after every other and never
    /// overridden: the proxy, for every scheme, and nothing exempt from it
    /// ([`NO_PROXY_ENV`] is left unset, never empty). None, and none of
    /// them set, for a run that names no host.
    pub(crate) fn env(&self) -> Vec<(&'static str, String)> {
        let Some(port) = self.port else { return Vec::new() };
        let url = format!("http://127.0.0.1:{port}");
        // The broker tells runs apart by a credential each.
        #[cfg(windows)]
        let url = self.proxied.as_ref().map_or(url, |proxied| proxied.url(port));
        PROXY_ENV.iter().chain(&SHOPIFY_PROXY_ENV).map(|name| (*name, url.clone())).chain([(NODE_PROXY_ENV.0, NODE_PROXY_ENV.1.to_owned())]).collect()
    }

    /// The child's end of a new socket its own listening socket comes back
    /// on ([`Net::UserNetns`] with a proxy): handed over between fork and
    /// exec, received by [`Egress::started`]. None otherwise.
    #[cfg(target_os = "linux")]
    pub(crate) fn arm(&self) -> Result<Option<std::os::fd::RawFd>, String> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        if self.net != Net::UserNetns || self.port.is_none() {
            return Ok(None);
        }
        let mut fds = [0i32; 2];
        // SAFETY: socketpair(2) fills two descriptors, owned below.
        if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, fds.as_mut_ptr()) } != 0 {
            return Err(format!("the run's network could not be made: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: both were just made, and are owned here alone.
        let (parent, child) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let raw = child.as_raw_fd();
        *self.armed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((parent, child));
        Ok(Some(raw))
    }

    /// Starts its proxy once its child is spawned: on the host's loopback,
    /// or on the listening socket the child made in its own namespace and
    /// handed back. A run that names no host starts none. Fails closed: the
    /// caller drops (and so kills) the child.
    pub(crate) fn started(&self) -> Result<(), String> {
        if let Some(browsers) = &self.browsers {
            return browsers.started();
        }
        let Some(_) = self.port else { return Ok(()) };
        let listener = self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        #[cfg(target_os = "linux")]
        let listener = match (listener, self.armed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()) {
            (Some(listener), _) => Some(listener),
            (None, Some((parent, child))) => {
                drop(child);
                Some(linux::received_listener(&parent).map_err(|err| format!("the run's network proxy did not start: {err}"))?)
            }
            (None, None) => None,
        };
        let Some(listener) = listener else { return Ok(()) };
        let runtime = tokio::runtime::Handle::try_current().map_err(|_| "the run's network proxy has no runtime to run on".to_owned())?;
        let _entered = runtime.enter();
        listener.set_nonblocking(true).map_err(|err| format!("the run's network proxy did not start: {err}"))?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|err| format!("the run's network proxy did not start: {err}"))?;
        let task = runtime.spawn(serve(listener, self.policy()));
        self.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(task.abort_handle());
        Ok(())
    }

    /// What its proxy holds every connection to.
    fn policy(&self) -> Policy {
        Policy {
            hosts: self.hosts.clone(),
            cidrs: self.cidrs.clone(),
            ports: self.ports.clone(),
            permits: self.permits.clone(),
            public_web: self.public_web,
            stop: self.stop.subscribe(),
            gate: None,
            #[cfg(test)]
            test: self.test.clone(),
        }
    }

    /// What starting the run in the proxied tier takes ([`w0::start`]):
    /// none for a run held any other way.
    #[cfg(windows)]
    pub(crate) fn ticket(&self) -> Option<w1::Ticket> {
        self.proxied.as_ref().map(|proxied| proxied.ticket(self.policy()))
    }

    /// Whether an MCP server's session held in the proxied tier would find a
    /// place there now; `None` for a run held any other way.
    #[cfg(windows)]
    pub(crate) fn session_fits(&self) -> Option<bool> {
        self.proxied.as_ref().map(w1::Proxied::session_fits)
    }

    /// Resolves and dials as `test` says, for an offline test.
    #[cfg(test)]
    pub(crate) fn with_test_net(mut self, test: Arc<TestNet>) -> Egress {
        self.test = Some(test);
        self
    }
}

/// Where a test dials ([`TestNet::dial`]) an address that never answers.
#[cfg(test)]
pub(crate) const NEVER_ANSWERS: SocketAddr = SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), 0);

/// A test's own network: what a name resolves to, where a pinned address
/// is really dialed, and every address it was asked to dial.
#[cfg(test)]
pub(crate) struct TestNet {
    pub resolve: Resolve,
    pub dial: Box<dyn Fn(SocketAddr) -> SocketAddr + Send + Sync>,
    /// This machine's own networks, as [`own_networks`] says them.
    pub networks: Vec<(IpAddr, u8)>,
    pub lookups: std::sync::atomic::AtomicUsize,
    pub dialed: Mutex<Vec<SocketAddr>>,
}

/// A test's resolver: a name to the addresses it gives.
#[cfg(test)]
pub(crate) type Resolve = Box<dyn Fn(&str) -> Vec<IpAddr> + Send + Sync>;

/// What one run's proxy holds every connection to.
#[derive(Clone)]
struct Policy {
    hosts: Arc<[String]>,
    /// The address ranges a tunnel alone may be opened into
    /// ([`Policy::address`]).
    cidrs: Arc<[NetworkCidr]>,
    ports: Arc<[EgressPort]>,
    permits: Arc<Semaphore>,
    /// A browser's: any name of the public web is one it may reach, on
    /// [`PROXY_PORTS`] alone. What a name leads to is held as every run's is,
    /// and to none of this machine's own networks besides ([`on_link`]); an
    /// address is still never reached by itself.
    public_web: bool,
    stop: watch::Receiver<()>,
    /// Who may use it, asked for every request where runs share one broker
    /// ([`w1`]); none for a proxy one run alone can reach.
    gate: Option<Gate>,
    #[cfg(test)]
    test: Option<Arc<TestNet>>,
}

/// Whether a request carrying this `Proxy-Authorization` may pass.
type Gate = Arc<dyn Fn(Option<&str>) -> Result<(), Refusal> + Send + Sync>;

type Body = BoxBody<Bytes, hyper::Error>;

/// A refusal: a status and a reason that names nothing of the request.
type Refusal = (StatusCode, &'static str);

fn said(status: StatusCode, why: &'static str) -> Response<Body> {
    let mut response = Response::new(Full::new(Bytes::from_static(why.as_bytes())).map_err(|never| match never {}).boxed());
    *response.status_mut() = status;
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    response.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
    response
}

impl Policy {
    /// `host` resolved once.
    async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, Refusal> {
        #[cfg(test)]
        if let Some(test) = &self.test {
            test.lookups.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            return Ok((test.resolve)(host).into_iter().map(|ip| SocketAddr::new(ip, port)).collect());
        }
        match tokio::time::timeout(WAIT, tokio::net::lookup_host((host, port))).await {
            Ok(Ok(found)) => Ok(found.collect()),
            Ok(Err(_)) => Err((StatusCode::BAD_GATEWAY, "pill: the host's name does not resolve\n")),
            Err(_) => Err((StatusCode::GATEWAY_TIMEOUT, "pill: the host's name did not resolve in time\n")),
        }
    }

    /// How a tunnel to `port` is held to TLS, or why there is none: 443 from
    /// its first byte whatever the run declares, a declared port as it says.
    fn tunnels(&self, port: u16) -> Result<EgressPortSecurity, Refusal> {
        if port == TUNNEL_PORT {
            return Ok(EgressPortSecurity::Tls);
        }
        match self.ports.iter().find(|one| one.port == port) {
            Some(one) => Ok(one.security),
            None if self.ports.is_empty() => Err((StatusCode::FORBIDDEN, "pill: CONNECT is only allowed on port 443\n")),
            None => Err((StatusCode::FORBIDDEN, "pill: CONNECT is only allowed on port 443 and the ports the integration names\n")),
        }
    }

    /// Where `host:port` may be reached, or why not: a host of the run's
    /// (never an address), resolved once, every address it gives public. The
    /// port is the caller's to have checked ([`Policy::tunnels`],
    /// [`PROXY_PORTS`]).
    async fn target(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, Refusal> {
        if host.starts_with('[') || host.parse::<IpAddr>().is_ok() {
            return Err((StatusCode::FORBIDDEN, "pill: an address is never reached, only a host the integration names\n"));
        }
        if !self.public_web && !host_matches_allowlist(host, &self.hosts) {
            return Err((StatusCode::FORBIDDEN, "pill: this host is not one the integration may reach\n"));
        }
        let found = self.resolve(host, port).await?;
        if found.is_empty() {
            return Err((StatusCode::BAD_GATEWAY, "pill: the host's name does not resolve\n"));
        }
        if found.iter().any(|addr| !ip_is_public(addr.ip())) {
            return Err((StatusCode::FORBIDDEN, "pill: the host resolves to a private, loopback or link-local address\n"));
        }
        // A name of anybody's choosing: a machine beside this one, or this one
        // by its own public address, is not the public web's either, and a
        // firewall that keeps the web out would not keep this proxy out.
        // Asked of every address each one leads to, and not only as written.
        if self.public_web && found.iter().flat_map(|addr| leads_to(addr.ip())).any(|ip| !ip_is_public(ip) || is_platform_host(ip) || self.on_link(ip)) {
            return Err((StatusCode::FORBIDDEN, "pill: the host resolves to an address of this machine's own network\n"));
        }
        Ok(found)
    }

    /// Where a tunnel to the address `ip` goes, or why not: a public one
    /// ([`ip_is_public`]) inside a range the run names, of its own family
    /// (never IPv4 written as IPv6). No name is looked up.
    fn address(&self, ip: IpAddr) -> Result<SocketAddr, Refusal> {
        if self.cidrs.is_empty() || !ip_is_public(ip) || !self.cidrs.iter().any(|cidr| cidr.contains(ip)) {
            return Err((StatusCode::FORBIDDEN, "pill: this address is not one the integration may reach\n"));
        }
        Ok(SocketAddr::new(ip, TUNNEL_PORT))
    }

    /// Whether `ip` is on one of this machine's own networks ([`on_link`]).
    fn on_link(&self, ip: IpAddr) -> bool {
        #[cfg(test)]
        if let Some(test) = &self.test {
            return on_link(ip, &test.networks);
        }
        // Not known is not public.
        own_networks().is_none_or(|networks| on_link(ip, &networks))
    }

    /// A connection to one of `found`, the addresses checked: never a name
    /// resolved again. The first to answer, whichever it is: one that says
    /// nothing (an IPv6 one, where this machine's network carries none) holds
    /// up the next by [`NEXT_ADDRESS`] alone, one that refuses by nothing, and
    /// all of them together have [`WAIT`]. The rest are let go.
    async fn dial(&self, found: &[SocketAddr]) -> Result<TcpStream, Refusal> {
        let attempt = async {
            let mut left = by_turns(found).into_iter().peekable();
            let mut trying = FuturesUnordered::new();
            loop {
                if trying.len() < ADDRESSES_AT_ONCE
                    && let Some(addr) = left.next()
                {
                    trying.push(self.connect(addr));
                }
                let another = left.peek().is_some() && trying.len() < ADDRESSES_AT_ONCE;
                tokio::select! {
                    biased;
                    went = trying.next() => match went {
                        Some(Ok(stream)) => {
                            let _ = stream.set_nodelay(true);
                            return Some(stream);
                        }
                        Some(Err(_)) => {}
                        None => return None,
                    },
                    () = tokio::time::sleep(NEXT_ADDRESS), if another => {}
                }
            }
        };
        match tokio::time::timeout(WAIT, attempt).await {
            Ok(Some(stream)) => Ok(stream),
            Ok(None) => Err((StatusCode::BAD_GATEWAY, "pill: the host could not be reached\n")),
            Err(_) => Err((StatusCode::GATEWAY_TIMEOUT, "pill: the host could not be reached in time\n")),
        }
    }

    /// A connection to `addr`, one of those checked.
    async fn connect(&self, addr: SocketAddr) -> std::io::Result<TcpStream> {
        #[cfg(test)]
        if let Some(test) = &self.test {
            test.dialed.lock().unwrap().push(addr);
            let to = (test.dial)(addr);
            if to == NEVER_ANSWERS {
                return std::future::pending().await;
            }
            return TcpStream::connect(to).await;
        }
        TcpStream::connect(addr).await
    }
}

/// `found` in the order it is tried: as the system gave it, but for IPv6 and
/// IPv4 taking turns, the first one's kind first, so a kind this machine's
/// network does not carry never comes before all of the other.
fn by_turns(found: &[SocketAddr]) -> Vec<SocketAddr> {
    let first = found.first().is_some_and(SocketAddr::is_ipv6);
    let (one, other): (Vec<SocketAddr>, Vec<SocketAddr>) = found.iter().partition(|addr| addr.is_ipv6() == first);
    let (mut one, mut other) = (one.into_iter(), other.into_iter());
    let mut turns = Vec::with_capacity(found.len());
    while turns.len() < found.len() {
        turns.extend(one.next());
        turns.extend(other.next());
    }
    turns
}

/// Every address a connection to `ip` may come out at: itself and, where it is
/// an IPv6 one that carries an IPv4 one (mapped, compatible, translated,
/// NAT64's, 6to4's, Teredo's server and client, ISATAP's), that one too, as a
/// translator or a tunnel on the way would send it there.
fn leads_to(ip: IpAddr) -> Vec<IpAddr> {
    let mut all = vec![ip];
    let IpAddr::V6(v6) = ip else { return all };
    let part = v6.segments();
    let v4 = |high: u16, low: u16| IpAddr::from((u32::from(high) << 16 | u32::from(low)).to_be_bytes());
    let tail = v4(part[6], part[7]);
    // `::a.b.c.d`, `::ffff:a.b.c.d` and `::ffff:0:a.b.c.d`.
    let mapped = part[..4] == [0; 4] && matches!(part[4..6], [0, 0] | [0, 0xffff] | [0xffff, 0]);
    // NAT64's own (`64:ff9b::/96`) and local (`64:ff9b:1::/48`) prefixes. (A
    // network's own prefix cannot be told from any other address.)
    let nat64 = part[..2] == [0x64, 0xff9b];
    // An interface numbered by its IPv4 address, in any network (RFC 5214).
    let isatap = matches!(part[4], 0 | 0x200) && part[5] == 0x5efe;
    if mapped || nat64 || isatap {
        all.push(tail);
    }
    if part[0] == 0x2002 {
        all.push(v4(part[1], part[2]));
    }
    if part[..2] == [0x2001, 0] {
        all.extend([v4(part[2], part[3]), v4(!part[6], !part[7])]);
    }
    all
}

/// An address outside every private range that a cloud answers its own
/// machines at, with their credentials: Azure's `168.63.129.16`.
fn is_platform_host(ip: IpAddr) -> bool {
    ip == IpAddr::from([168, 63, 129, 16])
}

/// Whether `ip` is in one of `networks`, each an address and how many of its
/// bits name the network. ([`leads_to`] reads an IPv4 one written as IPv6.)
fn on_link(ip: IpAddr, networks: &[(IpAddr, u8)]) -> bool {
    networks.iter().any(|(network, bits)| match (ip, network) {
        // (A whole family, `/0`, names no network.)
        (_, _) if *bits == 0 => false,
        (IpAddr::V4(ip), IpAddr::V4(network)) => (u32::from(ip) ^ u32::from(*network)).checked_shr(32 - u32::from(*bits).min(32)).unwrap_or(0) == 0,
        (IpAddr::V6(ip), IpAddr::V6(network)) => (u128::from(ip) ^ u128::from(*network)).checked_shr(128 - u32::from(*bits).min(128)).unwrap_or(0) == 0,
        _ => false,
    })
}

/// Every address of this machine's interfaces and how many of its bits name
/// its network, asked anew each time (a laptop moves). None where they cannot
/// be read, or one of them not whole: not known is not public.
#[cfg(unix)]
fn own_networks() -> Option<Vec<(IpAddr, u8)>> {
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills a list that is walked, and freed once, below.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return None;
    }
    let mut networks = Some(Vec::new());
    let mut at = first;
    while !at.is_null() {
        // SAFETY: an entry of the list, not freed yet, and its two addresses,
        // each null or one the system made in it.
        let (next, address, mask) = unsafe { ((*at).ifa_next, socket_address(&(*at).ifa_addr), socket_address(&(*at).ifa_netmask)) };
        at = next;
        // One of another family (a link's own) names no network.
        if !address.is_some_and(|address| [libc::AF_INET, libc::AF_INET6].contains(&family(address))) {
            continue;
        }
        match (network_of(address.unwrap_or_default(), mask), &mut networks) {
            (Some(network), Some(networks)) => networks.push(network),
            _ => networks = None,
        }
    }
    // SAFETY: the list getifaddrs gave, freed once.
    unsafe { libc::freeifaddrs(first) };
    networks
}

/// The bytes of the socket address `at` is of, as many as are there: what it
/// says of itself on a BSD, whose addresses are often shorter than their
/// type (a mask is cut after its last byte that is not zero), and never more
/// than its type holds; elsewhere its type, which is the least the system
/// makes. None where it is null.
///
/// # Safety
/// `at` is null or a socket address the system made, alive as long as `at` is
/// borrowed.
#[cfg(unix)]
unsafe fn socket_address(at: &*mut libc::sockaddr) -> Option<&[u8]> {
    if at.is_null() {
        return None;
    }
    let start = at.cast::<u8>().cast_const();
    #[cfg(any(target_vendor = "apple", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
    // SAFETY: its first byte is its length, the one byte always there.
    let len = usize::from(unsafe { *start }).min(std::mem::size_of::<libc::sockaddr_in6>()).max(1);
    #[cfg(not(any(target_vendor = "apple", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly")))]
    let len = {
        // SAFETY: its family, which every one starts with; read unaligned.
        match libc::c_int::from(unsafe { std::ptr::read_unaligned(start.cast::<libc::sa_family_t>()) }) {
            libc::AF_INET => std::mem::size_of::<libc::sockaddr_in>(),
            libc::AF_INET6 => std::mem::size_of::<libc::sockaddr_in6>(),
            _ => std::mem::size_of::<libc::sa_family_t>(),
        }
    };
    // SAFETY: `len` bytes of it are there, as said above.
    Some(unsafe { std::slice::from_raw_parts(start, len) })
}

/// The family a socket address of those bytes says it is of; none (`0`) where
/// it is cut before that.
#[cfg(unix)]
fn family(address: &[u8]) -> libc::c_int {
    let at = std::mem::offset_of!(libc::sockaddr, sa_family);
    let mut said = [0u8; std::mem::size_of::<libc::sa_family_t>()];
    match address.get(at..at + said.len()) {
        Some(bytes) => said.copy_from_slice(bytes),
        None => return 0,
    }
    libc::c_int::from(libc::sa_family_t::from_ne_bytes(said))
}

/// The address in the socket address `address`, and how many of its bits name
/// its network, by the socket address `mask`: each only the bytes that are
/// there. A mask's missing end is zeros, which is how it was cut; no mask, or
/// one of no bits, is the one address alone. None where either cannot be what
/// it is said to be: an address cut short, or a mask of another family (one
/// of none, `0` or all ones, is how a BSD leaves it out).
#[cfg(unix)]
fn network_of(address: &[u8], mask: Option<&[u8]>) -> Option<(IpAddr, u8)> {
    let family_of = family(address);
    let (at, len) = match family_of {
        libc::AF_INET => (std::mem::offset_of!(libc::sockaddr_in, sin_addr), 4),
        libc::AF_INET6 => (std::mem::offset_of!(libc::sockaddr_in6, sin6_addr), 16),
        _ => return None,
    };
    let bytes = address.get(at..at + len)?;
    let ip = match <[u8; 4]>::try_from(bytes) {
        Ok(v4) => IpAddr::from(v4),
        Err(_) => IpAddr::from(<[u8; 16]>::try_from(bytes).ok()?),
    };
    let whole = (len * 8) as u8;
    let Some(mask) = mask else { return Some((ip, whole)) };
    let unsaid = cfg!(target_vendor = "apple") && [0, 0xff].contains(&family(mask));
    if family(mask) != family_of && !unsaid {
        return None;
    }
    let mut bits = [0u8; 16];
    let there = mask.get(at..).unwrap_or_default();
    let there = there.get(..len).unwrap_or(there);
    bits[..there.len()].copy_from_slice(there);
    let ones = u128::from_be_bytes(bits).leading_ones() as u8;
    Some((ip, if ones == 0 { whole } else { ones.min(whole) }))
}

/// No browser is held here ([`Egress::browser`]).
#[cfg(not(unix))]
fn own_networks() -> Option<Vec<(IpAddr, u8)>> {
    None
}

/// Accepts the run's connections, at most [`CONNECTIONS_MOST`] at once.
async fn serve(listener: tokio::net::TcpListener, policy: Policy) {
    loop {
        let Ok(permit) = policy.permits.clone().acquire_owned().await else { return };
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        let mut stop = policy.stop.clone();
        let connection = connection(stream, policy.clone(), Arc::new(permit));
        tokio::spawn(async move {
            tokio::select! {
                _ = connection => {}
                _ = stop.changed() => {}
            }
        });
    }
}

/// One client connection: HTTP/1.1, its head read within [`WAIT`].
async fn connection(stream: TcpStream, policy: Policy, permit: Arc<OwnedSemaphorePermit>) {
    let service = hyper::service::service_fn(move |request: Request<Incoming>| {
        let (policy, permit) = (policy.clone(), permit.clone());
        async move { Ok::<_, std::convert::Infallible>(answer(request, policy, permit).await) }
    });
    let _ = hyper::server::conn::http1::Builder::new().timer(TokioTimer::new()).header_read_timeout(WAIT).serve_connection(TokioIo::new(stream), service).with_upgrades().await;
}

async fn answer(mut request: Request<Incoming>, policy: Policy, permit: Arc<OwnedSemaphorePermit>) -> Response<Body> {
    if let Some(gate) = &policy.gate {
        // Asked before anything of the request is looked at. The credential
        // is this hop's: taken off here, so it is neither sent on nor taken
        // for one going out in cleartext ([`credential_header`]).
        let mut given = request.headers().get_all(header::PROXY_AUTHORIZATION).iter();
        let one = match (given.next(), given.next()) {
            (Some(value), None) => value.to_str().ok(),
            _ => None,
        };
        if let Err((status, why)) = gate(one) {
            let mut refused = said(status, why);
            if status == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
                refused.headers_mut().insert(header::PROXY_AUTHENTICATE, HeaderValue::from_static("Basic realm=\"pill\""));
            }
            return refused;
        }
        request.headers_mut().remove(header::PROXY_AUTHORIZATION);
    }
    let answered = if request.method() == Method::CONNECT { tunnel(request, &policy, permit).await } else { forward(request, &policy, permit).await };
    answered.unwrap_or_else(|(status, why)| {
        // Never what was asked for: only why it was not given.
        tracing::debug!(status = status.as_u16(), "a run's proxy refused a request: {}", why.trim_end());
        said(status, why)
    })
}

/// The address `host` (a `CONNECT` authority's) is written as, if it is one:
/// an IPv4 one, or an IPv6 one in brackets. None for a name; refused where
/// it is neither (an address malformed, with a zone, or IPv6 bare).
fn address_literal(host: &str) -> Result<Option<IpAddr>, Refusal> {
    let bad = (StatusCode::BAD_REQUEST, "pill: CONNECT takes host:port\n");
    if let Some(inner) = host.strip_prefix('[') {
        let ip = inner.strip_suffix(']').and_then(|inner| inner.parse::<std::net::Ipv6Addr>().ok()).ok_or(bad)?;
        return Ok(Some(IpAddr::V6(ip)));
    }
    if host.contains(['[', ']', ':', '%']) {
        return Err(bad);
    }
    Ok(host.parse::<std::net::Ipv4Addr>().ok().map(IpAddr::V4))
}

/// `CONNECT host:port`: checked, dialed, then the bytes both ways until
/// either side ends or the run's proxy stops. To a name, TLS alone goes
/// through; to an address of a range the run names, whatever it carries.
async fn tunnel(request: Request<Incoming>, policy: &Policy, permit: Arc<OwnedSemaphorePermit>) -> Result<Response<Body>, Refusal> {
    let uri = request.uri();
    let bad = (StatusCode::BAD_REQUEST, "pill: CONNECT takes host:port\n");
    let authority = uri.authority().filter(|_| uri.scheme().is_none() && uri.path_and_query().is_none_or(|p| p.as_str().is_empty() || p.as_str() == "/")).ok_or(bad)?;
    if authority.as_str().contains('@') {
        return Err(bad);
    }
    let port = authority.port_u16().ok_or(bad)?;
    // An opaque tunnel on 80 would carry cleartext `Authorization` past
    // [`forward`]'s plain-HTTP check (`#19020` P1-3).
    let security = policy.tunnels(port)?;
    let host = authority.host().to_owned();
    let (found, security) = match address_literal(&host)? {
        // An address of the run's ranges, on 443 alone: a declared port is
        // for the run's hosts by name.
        Some(ip) if port == TUNNEL_PORT => (vec![policy.address(ip)?], None),
        Some(_) => return Err((StatusCode::FORBIDDEN, "pill: an address is only reached on port 443\n")),
        None => (policy.target(&host, port).await?, Some(security)),
    };
    let mut upstream = policy.dial(&found).await?;
    let upgrading = hyper::upgrade::on(request);
    let mut stop = policy.stop.clone();
    let public_web = policy.public_web;
    tokio::spawn(async move {
        let _permit = permit;
        let work = async move {
            let Ok(upgraded) = upgrading.await else { return };
            let mut client = TokioIo::new(upgraded);
            // TLS alone goes through to a name (`#20890` R1 P2-1): Node's
            // `fetch` tunnels a plain `http://` request too (undici's
            // `ProxyAgent`), so a tunnel on 443 would carry a cleartext
            // `Authorization`. And TLS to the host asked for alone, on every
            // port: another behind the same address would be reached by its
            // SNI. Anything else ends the tunnel with nothing sent on. To an
            // address of a built-in's own ranges the protocol is its own
            // (MTProto), and passed on as it is.
            let hello = match security {
                None => Vec::new(),
                Some(EgressPortSecurity::Tls) => match tokio::time::timeout(WAIT, hello_for(&mut client, &host, public_web)).await {
                    Ok(Some(hello)) => hello,
                    _ => return,
                },
                // SMTP turns to TLS in the clear: that exchange and nothing
                // else goes first, or the tunnel ends.
                Some(EgressPortSecurity::SmtpStarttls) => match starttls::turn(&mut client, &mut upstream, &host, WAIT, STARTTLS_TOTAL_WAIT).await {
                    Ok(hello) => hello,
                    Err(why) => {
                        tracing::debug!("a run's STARTTLS tunnel was ended before TLS: {why}");
                        return;
                    }
                },
            };
            if tokio::io::AsyncWriteExt::write_all(&mut upstream, &hello).await.is_err() {
                return;
            }
            let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        };
        tokio::select! {
            _ = work => {}
            _ = stop.changed() => {}
        }
    });
    Ok(Response::new(Full::new(Bytes::new()).map_err(|never| match never {}).boxed()))
}

/// What `client` sent up to the end of its ClientHello (and with it), if that
/// is for `host`; `None` for anything else, or when it ends first.
///
/// `public_web`: a browser's. Chrome says every hello carries an encrypted
/// one, a real one or not (GREASE), and never which: only the name it shows is
/// held to `host`. What an encrypted one could reach behind that address is
/// one more host of the public web, which is what a browser may reach anyway.
async fn hello_for<S: tokio::io::AsyncRead + Unpin>(client: &mut S, host: &str, public_web: bool) -> Option<Vec<u8>> {
    let mut sent = Vec::new();
    let mut part = [0u8; 4096];
    loop {
        match tokio::io::AsyncReadExt::read(client, &mut part).await {
            Ok(n) if n > 0 => sent.extend_from_slice(&part[..n]),
            _ => return None,
        }
        if let Some(mut hello) = pill_proto::client_hello::read(&sent).ok()? {
            hello.encrypted &= !public_web;
            return hello.is_for(host).is_ok().then_some(sent);
        }
    }
}

/// The headers that are one connection's, never passed on: those named in
/// `Connection`, and the standard hop-by-hop ones.
fn strip_hop_by_hop(headers: &mut HeaderMap) {
    let named: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(',').map(str::trim).filter(|name| !name.is_empty()).filter_map(|name| HeaderName::from_bytes(name.as_bytes()).ok()).collect::<Vec<_>>())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in ["connection", "proxy-connection", "keep-alive", "proxy-authorization", "proxy-authenticate", "te", "trailer", "transfer-encoding", "upgrade"] {
        headers.remove(name);
    }
}

/// A plain `http://` request, or an absolute-form `https://` one (axios
/// sends HTTPS to an `http://` proxy so, never with `CONNECT`): checked (its
/// `Host` the host it is sent to), dialed, its TLS made here for `https`
/// (the web's roots, SNI the checked host, HTTP/1.1 alone), sent on in
/// origin form without the hops' headers, and its answer passed back as it
/// is: a redirect is the client's, never followed here.
async fn forward(request: Request<Incoming>, policy: &Policy, permit: Arc<OwnedSemaphorePermit>) -> Result<Response<Body>, Refusal> {
    let uri = request.uri().clone();
    let secure = match uri.scheme_str() {
        Some("http") => false,
        Some("https") => true,
        _ => return Err((StatusCode::BAD_REQUEST, "pill: only http:// and https:// requests are forwarded\n")),
    };
    let authority = uri.authority().ok_or((StatusCode::BAD_REQUEST, "pill: the request names no host\n"))?.clone();
    if authority.as_str().contains('@') {
        return Err((StatusCode::FORBIDDEN, "pill: an address with a user in it is never forwarded\n"));
    }
    let default_port = if secure { 443 } else { 80 };
    let port = authority.port_u16().unwrap_or(default_port);
    if let Some(value) = request.headers().get(header::HOST) {
        let named = value.to_str().ok().and_then(|text| text.parse::<hyper::http::uri::Authority>().ok());
        if !named.is_some_and(|named| named.host().eq_ignore_ascii_case(authority.host()) && named.port_u16().unwrap_or(default_port) == port && !named.as_str().contains('@')) {
            return Err((StatusCode::BAD_REQUEST, "pill: the request's Host names another host than it is sent to\n"));
        }
    }
    // A credential never goes out in cleartext (`#19020` P1-3): refused
    // before any lookup or connection.
    // Not a browser's: it holds none of the person's, and a site's own
    // cookies go back to it as any browser sends them.
    if !secure && !policy.public_web && request.headers().keys().any(credential_header) {
        return Err((StatusCode::FORBIDDEN, "pill: credential headers are never sent over plain HTTP\n"));
    }
    // A declared port is a tunnel's alone: no request goes to one.
    if !PROXY_PORTS.contains(&port) {
        return Err((StatusCode::FORBIDDEN, "pill: only ports 80 and 443 are reached\n"));
    }
    let found = policy.target(authority.host(), port).await?;
    let upstream = policy.dial(&found).await?;
    let (mut parts, body) = request.into_parts();
    strip_hop_by_hop(&mut parts.headers);
    parts.headers.insert(header::HOST, HeaderValue::from_str(authority.as_str()).map_err(|_| (StatusCode::BAD_REQUEST, "pill: the request names no host\n"))?);
    parts.uri = uri.path_and_query().map_or("/", |path| path.as_str()).parse().map_err(|_| (StatusCode::BAD_REQUEST, "pill: the request's path is not one\n"))?;
    parts.version = hyper::Version::HTTP_11;
    let request = Request::from_parts(parts, body);
    if secure {
        let tls = tls_to(authority.host(), upstream).await?;
        send_on(tls, request, policy, permit).await
    } else {
        send_on(upstream, request, policy, permit).await
    }
}

/// The headers that carry a credential: never sent over plain `http://`
/// ([`forward`]). Bare `token`, Honeycomb's team key and JFrog's API key
/// by name (`#21275` Minor 2). Each written with `-`: a name is read with
/// its `_` as `-` ([`credential_header`]), so `api_key` is `api-key`.
const CREDENTIAL_HEADERS: &[&str] = &[
    "authorization", "proxy-authorization", "x-authorization", "authentication", "cookie", "private-token", "apikey", "api-key", "token", "ocp-apim-subscription-key", "x-sentry-auth", "x-csrf-token", "x-xsrf-token", "dd-api-key", "dd-application-key", "xi-api-key",
    "x-goog-api-key", "x-github-token", "x-supabase-api-key", "x-honeycomb-team", "x-jfrog-art-api", "x-amz-security-token", "x-amz-credential",
];

/// The endings of a header's name that carry a credential
/// (`x-api-key`, `x-vault-token`, `x-client-secret`).
const CREDENTIAL_HEADER_ENDINGS: &[&str] = &["-token", "-api-key", "-apikey", "-auth", "-secret", "-password", "-credential", "-credentials", "-key"];

/// Ending as a credential does, yet none: a request's own id, WebSocket's
/// handshake nonce.
const NOT_CREDENTIAL_HEADERS: &[&str] = &["idempotency-key", "x-idempotency-key", "sec-websocket-key"];

/// Whether a header carries a credential: one of [`CREDENTIAL_HEADERS`],
/// or a name ending as one does ([`CREDENTIAL_HEADER_ENDINGS`]) but
/// [`NOT_CREDENTIAL_HEADERS`]. `HeaderName`s are lowercase; each `_` is
/// read as `-` (`access_token`, `x_api_key` as `access-token`,
/// `x-api-key`; `idempotency_key` as `idempotency-key`, `#22128` Minor 3).
fn credential_header(name: &HeaderName) -> bool {
    let name = name.as_str();
    let dashed;
    let name = if name.contains('_') {
        dashed = name.replace('_', "-");
        dashed.as_str()
    } else {
        name
    };
    CREDENTIAL_HEADERS.contains(&name) || (!NOT_CREDENTIAL_HEADERS.contains(&name) && CREDENTIAL_HEADER_ENDINGS.iter().any(|end| name.ends_with(end)))
}

/// `request` sent over `io` (the pinned connection, or TLS over it), and
/// its answer, the hops' headers left out.
async fn send_on<S>(io: S, request: Request<Incoming>, policy: &Policy, permit: Arc<OwnedSemaphorePermit>) -> Result<Response<Body>, Refusal>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, link) = hyper::client::conn::http1::handshake::<_, Incoming>(TokioIo::new(io)).await.map_err(|_| (StatusCode::BAD_GATEWAY, "pill: the host could not be reached\n"))?;
    let mut stop = policy.stop.clone();
    tokio::spawn(async move {
        let _permit = permit;
        tokio::select! {
            _ = link => {}
            _ = stop.changed() => {}
        }
    });
    let answered = sender.send_request(request).await.map_err(|_| (StatusCode::BAD_GATEWAY, "pill: the host did not answer\n"))?;
    let (mut parts, body) = answered.into_parts();
    strip_hop_by_hop(&mut parts.headers);
    Ok(Response::from_parts(parts, body.boxed()))
}

/// The TLS the proxy makes for an absolute-form `https://` request: the
/// web's roots (`webpki-roots`, never the machine's own store or a caller's
/// word), TLS 1.2 and 1.3, HTTP/1.1 alone, and no session resumed: no
/// ticket or session one run's handshake made is ever offered for
/// another's.
pub(crate) fn tls_config() -> Arc<tokio_rustls::rustls::ClientConfig> {
    static CONFIG: std::sync::OnceLock<Arc<tokio_rustls::rustls::ClientConfig>> = std::sync::OnceLock::new();
    CONFIG
        .get_or_init(|| {
            use tokio_rustls::rustls;
            let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let mut config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("ring's default protocol versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            // One config serves every run and profile: none resumes a
            // session another's handshake made (`#17876` m4).
            config.resumption = rustls::client::Resumption::disabled();
            Arc::new(config)
        })
        .clone()
}

/// TLS to `host` over the pinned connection `upstream`: its certificate
/// verified for `host`, within [`WAIT`].
async fn tls_to(host: &str, upstream: TcpStream) -> Result<tokio_rustls::client::TlsStream<TcpStream>, Refusal> {
    let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| (StatusCode::BAD_REQUEST, "pill: the request names no host\n"))?;
    let connector = tokio_rustls::TlsConnector::from(tls_config());
    match tokio::time::timeout(WAIT, connector.connect(name, upstream)).await {
        Ok(Ok(tls)) => Ok(tls),
        Ok(Err(_)) => Err((StatusCode::BAD_GATEWAY, "pill: the host's TLS could not be verified\n")),
        Err(_) => Err((StatusCode::GATEWAY_TIMEOUT, "pill: the host's TLS did not finish in time\n")),
    }
}

// --------------------------------------------------------- what it may run

/// The programs a proxied run may run ([`exec_allow`]): files, and the
/// dedicated folders packages were installed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExecAllow {
    pub files: Vec<PathBuf>,
    pub dirs: Vec<PathBuf>,
    /// The program and what its `#!` line runs (two hops), as named: read
    /// by name alone, never what the sandbox lets run (`files` is).
    pub program_chain: Vec<PathBuf>,
    /// The same of each helper program.
    pub helper_chains: Vec<PathBuf>,
}

/// Each path as given and as the system names it (links followed), once.
fn named_both_ways(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for path in paths {
        for one in [std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone()), path] {
            if !out.contains(&one) {
                out.push(one);
            }
        }
    }
    out
}

/// The shared `bin` folders: never run from, nor (on Linux) read, by a
/// proxied run. The system's, Homebrew's, pill's own installs' links, the
/// person's own (`~/.local/bin`, `~/.cargo/bin`, `~/bin`), and every one on
/// its `PATH`; each as given and with links followed.
pub(crate) fn shared_bin_dirs(data: &Path, path: &OsString, home: Option<&Path>) -> Vec<PathBuf> {
    let system = ["/bin", "/sbin", "/usr/bin", "/usr/sbin", "/usr/local/bin", "/usr/local/sbin", "/opt/homebrew/bin", "/opt/homebrew/sbin", "/home/linuxbrew/.linuxbrew/bin", "/home/linuxbrew/.linuxbrew/sbin", "/snap/bin"].map(PathBuf::from);
    let own = [data.join(crate::integrations::DIR).join(crate::integrations::BIN)];
    let personal: Vec<PathBuf> = home.map(|home| [".local/bin", ".cargo/bin", "bin"].iter().map(|sub| home.join(sub)).collect()).unwrap_or_default();
    let on_path = std::env::split_paths(path).filter(|dir| dir.is_absolute() && dir.parent().is_some());
    named_both_ways(system.into_iter().chain(own).chain(personal).chain(on_path))
}

/// The folders a proxied run never runs from however it is installed: the
/// temporary ones. But for Pill's own `pill-printenv`, which is as trusted as
/// the `pill-node` it is beside, wherever that runs from: an AppImage's is a
/// mount under `/tmp` (`/tmp/.mount_…/usr/bin`), and a Mac app opened from its
/// download may run from `/private/var/folders` (App Translocation).
const TEMPORARY: &[&str] = &["/tmp", "/var/tmp", "/dev/shm", "/private/tmp", "/private/var/tmp", "/private/var/folders", "/run/user"];

/// How long a program's first lines are waited on ([`shebang_parts`]).
const SHEBANG_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The most of a program read for what it is run by: room for a
/// [`polyglot_target`] header naming any path an installer is likely to
/// give. One that does not fit (Linux takes paths of up to 4096 bytes) is
/// refused, never read in part.
const SCRIPT_HEAD: usize = 4096;

/// The interpreter a script's `#!` line names, and the program that one is
/// told to run: `/usr/bin/env`'s (found on `path`), or the Python a
/// `/bin/sh` wrapper starts ([`polyglot_target`]).
///
/// Its first lines are read off the caller's thread and waited on at most
/// [`SHEBANG_WAIT`] ([`crate::fs_probe`]): a script on a disk macOS holds
/// behind its privacy prompt is an error, never waited out, and never taken
/// as naming no interpreter (each caller fails closed on it).
fn shebang_parts(program: &Path, path: &OsString) -> Result<Option<(PathBuf, Option<PathBuf>)>, crate::fs_probe::ProbeTimedOut> {
    shebang_parts_within(program, path, SHEBANG_WAIT)
}

/// [`shebang_parts`], its read waited on at most `wait`.
fn shebang_parts_within(program: &Path, path: &OsString, wait: std::time::Duration) -> Result<Option<(PathBuf, Option<PathBuf>)>, crate::fs_probe::ProbeTimedOut> {
    let reading = program.to_owned();
    let head = crate::fs_probe::probe_bounded(program, wait, move || {
        use std::io::Read;
        let mut head = Vec::new();
        std::fs::File::open(&reading).and_then(|file| file.take(SCRIPT_HEAD as u64).read_to_end(&mut head)).ok()?;
        Some(head)
    })?;
    Ok(head.and_then(|head| shebang_of(&head, path)))
}

/// The interpreter (and the program `env` or a `/bin/sh` wrapper runs) a
/// file's first bytes name.
fn shebang_of(head: &[u8], path: &OsString) -> Option<(PathBuf, Option<PathBuf>)> {
    let line = head.strip_prefix(b"#!")?;
    let line = String::from_utf8_lossy(line.split(|b| *b == b'\n').next()?).into_owned();
    let mut words = line.split_whitespace();
    let first = PathBuf::from(words.next()?);
    if !first.is_absolute() {
        return None;
    }
    if first.file_name().is_some_and(|name| name == "env") {
        let (name, alt_path) = env_command(words);
        let search = alt_path.map_or_else(|| path.clone(), OsString::from);
        let target = name.and_then(|name| {
            if name.contains('/') {
                Some(PathBuf::from(name)).filter(|path| path.is_absolute())
            } else {
                std::env::split_paths(&search).filter(|dir| dir.is_absolute()).find_map(|dir| crate::setup::runnable_as(dir.join(&name)))
            }
        });
        return Some((first, target));
    }
    let target = if first.as_os_str() == "/bin/sh" && words.next().is_none() { polyglot_target(head) } else { None };
    Some((first, target))
}

/// The Python a `#!/bin/sh` wrapper starts, where `head` is exactly the one
/// `uv`, `pip` and `distlib` write in place of a `#!` line the system would
/// not take (its path too long, or with a space in it):
///
/// ```sh
/// #!/bin/sh
/// '''exec' '/long/path/bin/python' "$0" "$@"
/// ' '''
/// ```
///
/// The shell runs the second line; Python reads both as one string. The
/// path is one word, with nothing in it the shell expands, then at most
/// Python's own short flags. None for anything else, a header cut short
/// included (fail closed): the shell alone is then let run.
fn polyglot_target(head: &[u8]) -> Option<PathBuf> {
    let mut lines = head.splitn(4, |b| *b == b'\n').skip(1).map(|line| line.strip_suffix(b"\r").unwrap_or(line));
    let (exec, close) = (std::str::from_utf8(lines.next()?).ok()?, lines.next()?);
    // Whole: a line ends it, or the file does.
    if close != b"' '''" || (lines.next().is_none() && head.len() >= SCRIPT_HEAD) {
        return None;
    }
    let (path, rest) = shell_path(exec.strip_prefix("'''exec' ")?)?;
    let flags = rest.strip_suffix(r#" "$0" "$@""#)?;
    let flag = |word: &str| word.strip_prefix('-').is_some_and(|letters| !letters.is_empty() && letters.bytes().all(|b| b.is_ascii_alphabetic()));
    if !flags.is_empty() && !flags.strip_prefix(' ')?.split(' ').all(flag) {
        return None;
    }
    let path = Some(PathBuf::from(path)).filter(|path| path.is_absolute())?;
    (!path.to_string_lossy().chars().any(char::is_control)).then_some(path)
}

/// The path the shell word `text` starts with is, and what follows it: in
/// single quotes (a quote in it as `'\''` or `'"'"'`), in double quotes
/// (`\"` and `\\` the only escapes), or bare, of characters no shell reads
/// as more than themselves. None for a word written any other way.
fn shell_path(text: &str) -> Option<(String, &str)> {
    let mut path = String::new();
    if let Some(mut rest) = text.strip_prefix('\'') {
        loop {
            let (part, after) = rest.split_once('\'')?;
            path.push_str(part);
            let Some(more) = [r"\''", r#""'"'"#].iter().find_map(|quote| after.strip_prefix(quote)) else { return Some((path, after)) };
            path.push('\'');
            rest = more;
        }
    }
    if let Some(rest) = text.strip_prefix('"') {
        let mut chars = rest.chars();
        loop {
            match chars.next()? {
                '"' => return Some((path, chars.as_str())),
                '\\' => path.push(chars.next().filter(|c| matches!(c, '"' | '\\'))?),
                '$' | '`' => return None,
                c => path.push(c),
            }
        }
    }
    let end = text.find(|c: char| !(c.is_ascii_alphanumeric() || "/._-+@:,~".contains(c))).unwrap_or(text.len());
    Some((text[..end].to_owned(), &text[end..]))
}

/// `root` and what runs it: its `#!` interpreter and the program that one is
/// told to run ([`shebang_parts`]), two hops.
pub(crate) fn interpreter_chain(root: &Path, path: &OsString) -> Vec<PathBuf> {
    let mut chain = vec![root.to_path_buf()];
    let mut current = root.to_path_buf();
    for _ in 0..2 {
        // Not read in time: its interpreter is not let run, so the run
        // fails closed rather than running unconfined.
        let parts = shebang_parts(&current, path).unwrap_or_else(|held| {
            tracing::warn!(program = %current.display(), error = %held, "a program's first lines were not read in time: its interpreter is not let run");
            None
        });
        let Some((interpreter, target)) = parts else { break };
        chain.push(interpreter.clone());
        current = match target {
            Some(target) => {
                chain.push(target.clone());
                target
            }
            None => interpreter,
        };
    }
    chain
}

/// The folders nothing a program names is run from: those the run writes
/// (`writable`) and the temporary ones, each by both its names.
fn kept_folders(writable: &[PathBuf]) -> Vec<PathBuf> {
    named_both_ways(writable.iter().cloned().chain(TEMPORARY.iter().map(PathBuf::from)))
}

/// Whether `file` is in one of `folders`, leads into one, or is reached by
/// way of a link in one: whoever writes there chooses what such a link leads
/// to. A path of more links than are followed is taken as one that is.
fn reached_through(file: &Path, folders: &[PathBuf]) -> bool {
    let under = |path: &Path| folders.iter().any(|dir| path.starts_with(dir));
    let hops = crate::integrations::symlink_hops(file);
    under(file) || std::fs::canonicalize(file).is_ok_and(|real| under(&real)) || hops.iter().any(|hop| under(hop)) || hops.last().is_some_and(|last| !crate::integrations::symlink_hops(last).is_empty())
}

/// [`interpreter_chain`] as far as it may run: `root`, then what it names up
/// to the first in a folder of [`kept_folders`]. That one never runs, so what
/// it names in turn is not `root`'s to run or read.
pub(crate) fn chain_let_run(root: &Path, path: &OsString, writable: &[PathBuf]) -> Vec<PathBuf> {
    let kept = kept_folders(writable);
    let mut first = true;
    interpreter_chain(root, path).into_iter().take_while(|file| std::mem::take(&mut first) || !reached_through(file, &kept)).collect()
}

/// The command `env` runs, as it reads its words (`#19150` Minor 3): its
/// options skipped with the value each takes (`-C`/`--chdir`,
/// `-u`/`--unset`, BSD `-P`, attached or the next word; long ones however
/// shortened), none after `--`, and the `NAME=VALUE` settings before the
/// command. `-S`/`--split-string`'s value is read again as more of `env`'s
/// words, as `env` does (`#!/usr/bin/env -S python3 -u` runs `python3`);
/// `--default-signal`-like ones take a value only after `=`. Also the
/// folders BSD `-P` names to find it on in place of `PATH`.
fn env_command<'a>(words: impl Iterator<Item = &'a str>) -> (Option<String>, Option<String>) {
    let mut pending: std::collections::VecDeque<String> = words.map(str::to_owned).collect();
    let mut alt_path = None;
    let mut options = true;
    while let Some(word) = pending.pop_front() {
        if options && word == "--" {
            options = false;
            continue;
        }
        if let Some(long) = word.strip_prefix("--").filter(|_| options) {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (long, None),
            };
            let shortened = |full: &str| !name.is_empty() && full.starts_with(name);
            if shortened("split-string") {
                if let Some(value) = value {
                    pending.push_front(value);
                }
            } else if (shortened("chdir") || shortened("unset")) && value.is_none() {
                pending.pop_front();
            }
            continue;
        }
        if options && word.starts_with('-') {
            // A cluster (`-iu FOO`, `-C/opt`): the first that takes a value
            // ends it, with the rest of the word or the next one.
            for (at, flag) in word.char_indices().skip(1) {
                if !matches!(flag, 'C' | 'u' | 'S' | 'P') {
                    continue;
                }
                let attached = &word[at + flag.len_utf8()..];
                let value = if attached.is_empty() {
                    if flag == 'S' { None } else { pending.pop_front() }
                } else {
                    Some(attached.to_owned())
                };
                match flag {
                    'S' => {
                        if let Some(value) = value {
                            pending.push_front(value);
                        }
                    }
                    'P' => alt_path = value,
                    _ => {}
                }
                break;
            }
            continue;
        }
        if word.contains('=') {
            // A setting; options end at the first word that is none.
            options = false;
            continue;
        }
        return (Some(word), alt_path);
    }
    (None, alt_path)
}

/// The dynamic loader an ELF program names (`PT_INTERP`): `Ok(None)` for
/// one with none (static) or a file that is no ELF program; `Err` for an
/// ELF program that cannot be read as one.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn elf_interpreter(file: &Path) -> Result<Option<PathBuf>, ()> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(file).map_err(|_| ())?;
    let mut head = [0u8; 64];
    let read = f.read(&mut head).map_err(|_| ())?;
    if read < 4 || head[..4] != *b"\x7fELF" {
        return Ok(None);
    }
    if read < 52 {
        return Err(());
    }
    let wide = match head[4] {
        1 => false,
        2 => true,
        _ => return Err(()),
    };
    let little = match head[5] {
        1 => true,
        2 => false,
        _ => return Err(()),
    };
    let u16_at = |b: &[u8], at: usize| -> u64 {
        let pair = [b[at], b[at + 1]];
        u64::from(if little { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) })
    };
    let u32_at = |b: &[u8], at: usize| -> u64 {
        let quad = [b[at], b[at + 1], b[at + 2], b[at + 3]];
        u64::from(if little { u32::from_le_bytes(quad) } else { u32::from_be_bytes(quad) })
    };
    let u64_at = |b: &[u8], at: usize| -> u64 {
        let mut eight = [0u8; 8];
        eight.copy_from_slice(&b[at..at + 8]);
        if little { u64::from_le_bytes(eight) } else { u64::from_be_bytes(eight) }
    };
    if wide && read < 64 {
        return Err(());
    }
    let (phoff, phentsize, phnum) = if wide { (u64_at(&head, 0x20), u16_at(&head, 0x36), u16_at(&head, 0x38)) } else { (u32_at(&head, 0x1c), u16_at(&head, 0x2a), u16_at(&head, 0x2c)) };
    let least = if wide { 56 } else { 32 };
    if phentsize < least || phnum > 512 {
        return Err(());
    }
    let mut table = vec![0u8; (phentsize * phnum) as usize];
    f.seek(SeekFrom::Start(phoff)).map_err(|_| ())?;
    f.read_exact(&mut table).map_err(|_| ())?;
    for entry in table.chunks_exact(phentsize as usize) {
        if u32_at(entry, 0) != 3 {
            continue;
        }
        let (offset, size) = if wide { (u64_at(entry, 8), u64_at(entry, 32)) } else { (u32_at(entry, 4), u32_at(entry, 16)) };
        if size == 0 || size > 4096 {
            return Err(());
        }
        let mut name = vec![0u8; size as usize];
        f.seek(SeekFrom::Start(offset)).map_err(|_| ())?;
        f.read_exact(&mut name).map_err(|_| ())?;
        let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
        let text = std::str::from_utf8(&name[..end]).map_err(|_| ())?;
        let path = PathBuf::from(text);
        return if path.is_absolute() { Ok(Some(path)) } else { Err(()) };
    }
    Ok(None)
}

/// The system's dynamic loaders, for an ELF program whose own could not be
/// read (`/lib*/ld-linux*.so*`, `/lib*/ld-musl*.so*`).
#[cfg(target_os = "linux")]
fn system_loaders() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in ["/lib", "/lib64", "/lib32", "/libx32", "/usr/lib", "/usr/lib64"] {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if (name.starts_with("ld-linux") || name.starts_with("ld-musl")) && name.contains(".so") {
                out.push(entry.path());
            }
        }
    }
    out
}

/// Where macOS's `/bin/sh` finds the shell it runs.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SELECT_SH: &str = "/private/var/select/sh";

/// What macOS's re-exec shims among `files` run in turn, each refused under
/// `(deny process-exec*)` unless allowed too: `/bin/sh`'s shell (the one
/// `select_sh` links to, else `/bin/bash`) where the program's own chain
/// (`program_chain`) names `/bin/sh`, and for an Xcode shim (a file
/// right in `/usr/bin`, no link out of it) the tool `xcrun` names for it.
/// Never `xcrun` itself, nor anything `xcrun` says is in `/usr/bin` again.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn shim_targets(program_chain: &[PathBuf], files: &[PathBuf], select_sh: &Path, xcrun: &dyn Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    let usr_bin = Path::new("/usr/bin");
    let mut out: Vec<PathBuf> = Vec::new();
    // `/bin/sh`'s shell only for the program's own chain: never a helper's
    // (`#18273` R1 P2-1; a helper whose `#!` names a shell is refused).
    if program_chain.iter().any(|file| file == Path::new("/bin/sh")) {
        out.push(std::fs::canonicalize(select_sh).unwrap_or_else(|_| PathBuf::from("/bin/bash")));
    }
    for file in files {
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else { continue };
        if file.parent() != Some(usr_bin) || name == "xcrun" {
            continue;
        }
        if std::fs::canonicalize(file).ok().is_some_and(|real| real.parent() != Some(usr_bin)) {
            continue;
        }
        if let Some(tool) = xcrun(name).filter(|tool| tool.is_absolute() && tool.parent() != Some(usr_bin) && tool.file_name().is_some_and(|n| n != "xcrun"))
            && !out.contains(&tool)
        {
            out.push(tool);
        }
    }
    out
}

/// Programs right in macOS's `/usr/bin` that are never an Xcode shim:
/// `xcrun` is never asked for them (`#17876` m1). One left out is only
/// asked; one wrongly here is refused its target (fail closed).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const NOT_SHIMS: &[&str] = &[
    "env", "true", "false", "basename", "dirname", "id", "uname", "which", "printenv", "sandbox-exec", "xcrun", "xcode-select", "sw_vers", "security", "osascript", "open", "ssh", "scp", "sftp", "curl", "login", "sudo", "su", "nohup", "xargs", "tr", "head", "tail", "wc", "sort", "uniq", "tee", "touch",
    "mktemp", "stat", "readlink", "realpath", "sleep", "test", "expr", "getconf", "locale", "logger", "ditto", "plutil", "defaults", "codesign", "pbcopy", "pbpaste",
];

/// How long `xcrun -f` may take before it is given up (and killed): its
/// tool then runs nowhere (`#17876` m1).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const XCRUN_WAIT: Duration = Duration::from_secs(2);

/// What `command` printed when it ends well within `wait` (`Ok(Some)`),
/// `Ok(None)` when it ends otherwise; `Err` when it cannot start or does
/// not end in time (it is killed).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn stdout_within(mut command: std::process::Command, wait: Duration) -> Result<Option<Vec<u8>>, ()> {
    use std::io::Read;
    command.stdout(std::process::Stdio::piped());
    let mut child = crate::process::spawn_std(&mut command).map_err(|_| ())?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = Vec::new();
                child.stdout.take().ok_or(())?.take(64 * 1024).read_to_end(&mut out).map_err(|_| ())?;
                return Ok(status.success().then_some(out));
            }
            Ok(None) if started.elapsed() < wait => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(());
            }
        }
    }
}

/// What `xcrun` said of each tool, by developer folder and tool: asked
/// once per node, never on every call from elsewhere (`#17876` m1). A tool
/// `xcrun` did not answer for in time is not kept, and is asked again.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn xcrun_cached(developer: &Path, tool: &str, ask: impl FnOnce() -> Result<Option<PathBuf>, ()>) -> Option<PathBuf> {
    type Kept = std::collections::HashMap<(PathBuf, String), Option<PathBuf>>;
    static KEPT: std::sync::OnceLock<Mutex<Kept>> = std::sync::OnceLock::new();
    let kept = KEPT.get_or_init(Mutex::default);
    let key = (developer.to_path_buf(), tool.to_owned());
    if let Some(found) = kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
        return found.clone();
    }
    let found = ask().ok()?;
    kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, found.clone());
    found
}

/// The tool `xcrun -f <tool>` names, asked only where a developer folder
/// is there (with none, `xcrun` would offer to install one), never for a
/// program that is no shim ([`NOT_SHIMS`]), kept by developer folder and
/// tool ([`xcrun_cached`]) and given [`XCRUN_WAIT`] to answer.
#[cfg(target_os = "macos")]
fn macos_xcrun(tool: &str) -> Option<PathBuf> {
    if NOT_SHIMS.contains(&tool) {
        return None;
    }
    let developer = std::env::var_os("DEVELOPER_DIR").map(PathBuf::from).or_else(|| std::fs::read_link("/var/db/xcode_select_link").ok()).unwrap_or_else(|| PathBuf::from("/Library/Developer/CommandLineTools"));
    if !developer.is_dir() {
        return None;
    }
    xcrun_cached(&developer, tool, || {
        let mut command = std::process::Command::new("/usr/bin/xcrun");
        command.args(["-f", tool]).env_clear().env("PATH", "/usr/bin:/bin").stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        if let Some(dir) = std::env::var_os("DEVELOPER_DIR") {
            command.env("DEVELOPER_DIR", dir);
        }
        // Not answered in time: not kept, asked again next time.
        let Some(out) = stdout_within(command, XCRUN_WAIT)? else { return Ok(None) };
        let found = PathBuf::from(String::from_utf8_lossy(&out).trim());
        Ok((found.is_absolute() && found.exists()).then_some(found))
    })
}

/// The macOS framework's version `file` is in
/// (`Python3.framework/Versions/3.9`): its `Resources/Python.app` is run by
/// the program beside it.
pub(crate) fn framework_version(file: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = file.components().collect();
    let at = parts.iter().rposition(|part| part.as_os_str().to_string_lossy().ends_with(".framework"))?;
    (parts.get(at + 1)?.as_os_str() == "Versions" && parts.len() > at + 3).then(|| parts[..at + 3].iter().collect())
}

/// The dedicated folder a package was installed in, holding `file`: pill's
/// own install (`<data>/integrations/installs/<id>/<version>`), a Homebrew
/// keg (`Cellar/<name>/<version>`), a virtualenv (its `pyvenv.cfg`'s
/// folder) or an npm package (`node_modules/<name>`, `@scope/name`).
fn package_dir(file: &Path, installs: &Path) -> Option<PathBuf> {
    if let Ok(rest) = file.strip_prefix(installs) {
        let mut parts = rest.components();
        if let (Some(id), Some(version), Some(_)) = (parts.next(), parts.next(), parts.next()) {
            return Some(installs.join(id).join(version));
        }
        return None;
    }
    let parts: Vec<_> = file.components().collect();
    if let Some(at) = parts.iter().rposition(|part| part.as_os_str() == "Cellar")
        && parts.len() > at + 3
    {
        return Some(parts[..at + 3].iter().collect());
    }
    if let Some(version) = framework_version(file) {
        return Some(version);
    }
    if let Some(at) = parts.iter().rposition(|part| part.as_os_str() == "node_modules") {
        let scoped = parts.get(at + 1).is_some_and(|part| part.as_os_str().to_string_lossy().starts_with('@'));
        let end = at + if scoped { 3 } else { 2 };
        if parts.len() > end {
            return Some(parts[..end].iter().collect());
        }
    }
    file.ancestors().skip(1).take(4).find(|dir| dir.join("pyvenv.cfg").is_file()).map(Path::to_path_buf)
}

/// The Python each uv tool installed in `dir` (a version's own folder)
/// runs on: the `home` its `tools/<tool>/pyvenv.cfg` names, links followed
/// (uv names a minor version's junction). On Windows a tool's own `.exe`
/// starts its environment's `python.exe`, which starts that one and loads
/// its library from beside it, in the person's `AppData`, where no
/// container reads. Only a folder that is a Python's own, by its
/// `python.exe` and `Lib\os.py`; any other is left out.
#[cfg(any(windows, test))]
fn uv_base_pythons(dir: &Path) -> Vec<PathBuf> {
    use std::io::Read;
    let mut out: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(dir.join(crate::integrations::UV_TOOLS)).into_iter().flatten().flatten() {
        let cfg = entry.path().join("pyvenv.cfg");
        if !std::fs::symlink_metadata(&cfg).is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        let mut text = String::new();
        if std::fs::File::open(&cfg).and_then(|file| file.take(crate::integrations::PYVENV_CFG_MOST).read_to_string(&mut text)).is_err() {
            continue;
        }
        let home = text.lines().filter_map(|line| line.split_once('=')).find(|(key, _)| key.trim() == "home").map(|(_, value)| PathBuf::from(value.trim()));
        let Some(real) = home.filter(|home| home.is_absolute()).and_then(|home| std::fs::canonicalize(home).ok()) else { continue };
        if real.join("python.exe").is_file() && real.join("Lib").join("os.py").is_file() && !out.contains(&real) {
            out.push(real);
        }
    }
    out
}

/// What a proxied run may run: its program (found, links followed), the
/// interpreter its `#!` line names and the program that one is told to run
/// ([`interpreter_chain`]), on Linux the dynamic loader each names; and the
/// dedicated folder a package holding one of them was installed in
/// ([`package_dir`]). Never a folder it writes (`writable`), a temporary
/// folder, a shared `bin` ([`shared_bin_dirs`]), the person's home or a
/// folder directly in it, nor one that holds any of those or pill's data.
///
/// Each of `helpers` (the manifest's `runtime.exec_helpers`, found by
/// [`helpers_found`]) is held as the program is: the file, its `#!`
/// interpreter, its loader and shim targets, and its package's folder
/// under the same rules (never Pill's own `pill-printenv`'s, one file
/// alone); only the program itself is ever run from a folder it writes, and
/// only it and `pill-printenv` from a temporary one ([`TEMPORARY`]).
pub(crate) fn exec_allow(program: &Path, helpers: &[PathBuf], path: &OsString, data: &Path, home: Option<&Path>, writable: &[PathBuf]) -> ExecAllow {
    let shared = shared_bin_dirs(data, path, home);
    let homes: Vec<PathBuf> = home.map(|home| named_both_ways([home.to_path_buf()])).unwrap_or_default();
    let datas = named_both_ways([data.to_path_buf()]);
    let written: Vec<PathBuf> = named_both_ways(writable.iter().cloned());
    let kept = kept_folders(writable);
    let under_kept = |p: &Path| kept.iter().any(|dir| p.starts_with(dir));
    // The program itself, wherever it was found (`Runner::find` keeps it
    // apart from the profiles); anything it names, never from a folder
    // written or a temporary one.
    let own = named_both_ways([program.to_path_buf()]);
    // Pill's own `pill-printenv`, as `helpers_found` gave it (from beside
    // `pill-node` alone): that very file, never another of its name (a
    // script's interpreter).
    let pills = named_both_ways(helpers.iter().filter(|helper| is_secret_env_helper(helper)).cloned());
    let pills_own = |file: &PathBuf| pills.contains(file) && !written.iter().any(|dir| file.starts_with(dir));
    let let_run = |file: &PathBuf| own.contains(file) || pills_own(file) || !reached_through(file, &kept);
    // Each chain whole, by name, for what looks for a program in it
    // (ImageMagick's policy: seeing more is the safe side); but run only up
    // to the first kept out, whose own `#!` line, links, loader and shim
    // targets then name nothing (`#83714` P2-1).
    let program_chain = interpreter_chain(program, path);
    let helper_chains: Vec<Vec<PathBuf>> = helpers.iter().map(|helper| interpreter_chain(helper, path)).collect();
    let run_of = |chain: &[PathBuf]| -> Vec<PathBuf> { chain.iter().take_while(|file| let_run(file)).cloned().collect() };
    let program_run = run_of(&program_chain);
    let mut files: Vec<PathBuf> = program_run.iter().cloned().chain(helper_chains.iter().flat_map(|chain| run_of(chain))).collect();
    // macOS's re-exec shims: `/bin/sh` runs the shell `/private/var/select/sh`
    // names, an Xcode shim in `/usr/bin` the tool `xcrun` finds.
    #[cfg(target_os = "macos")]
    {
        let shims = shim_targets(&program_run, &files, Path::new(SELECT_SH), &macos_xcrun);
        files.extend(shims);
    }
    #[cfg(target_os = "linux")]
    {
        let mut loaders = Vec::new();
        let mut unread = false;
        for file in &files {
            match elf_interpreter(&std::fs::canonicalize(file).unwrap_or_else(|_| file.clone())) {
                Ok(Some(loader)) => loaders.push(loader),
                Ok(None) => {}
                Err(()) => unread = true,
            }
        }
        if unread {
            loaders.extend(system_loaders());
        }
        files.extend(loaders);
    }
    // Held to it before each is named where it leads (a loader or shim target
    // linked out of a folder written) and after (one linked into it).
    files.retain(&let_run);
    // Regular files alone (`#19150` Minor 3): a folder never enters
    // Landlock's `EXECUTE` nor Seatbelt's `process-exec`.
    let files: Vec<PathBuf> = named_both_ways(files).into_iter().filter(|file| file.is_absolute() && file.is_file() && let_run(file)).collect();
    let installs = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf()).join(crate::integrations::DIR).join(crate::integrations::INSTALLS);
    let own_ok = |dir: &Path| {
        dir.is_absolute()
            && dir.parent().is_some()
            && !under_kept(dir)
            && !kept.iter().any(|w| w.starts_with(dir))
            && !homes.iter().any(|home| home.starts_with(dir) || dir.parent() == Some(home.as_path()))
            && !datas.iter().any(|data| data.starts_with(dir))
            && !crate::integrations::WALLED_DIRS.iter().any(|guarded| datas.iter().any(|data| dir.starts_with(data.join(crate::integrations::DIR).join(guarded))))
    };
    let dir_ok = |dir: &Path| own_ok(dir) && !shared.iter().any(|bin| bin.starts_with(dir));
    let mut dirs: Vec<PathBuf> = Vec::new();
    // Pill's own `pill-printenv` is its one file, whatever Pill itself was
    // installed as (a Homebrew keg): nothing beside it runs.
    for file in files.iter().filter(|file| !is_secret_env_helper(file)) {
        let real = std::fs::canonicalize(file).unwrap_or_else(|_| file.clone());
        if let Some(dir) = package_dir(&real, &installs).filter(|dir| dir_ok(dir))
            && !dirs.contains(&dir)
        {
            dirs.push(dir);
        }
    }
    // A Python of the machine's own is on the `PATH` by its very folder (and
    // its `Scripts`), which is no shared `bin`: held to the rest alone.
    #[cfg(windows)]
    {
        let pythons: Vec<PathBuf> = dirs.iter().filter(|dir| dir.starts_with(&installs)).flat_map(|dir| uv_base_pythons(dir)).filter(|dir| own_ok(dir)).collect();
        for python in pythons {
            if !dirs.contains(&python) {
                dirs.push(python);
            }
        }
    }
    ExecAllow { files, dirs, program_chain, helper_chains: helper_chains.concat() }
}

/// Where `name` is found as a run's helper program, as the node finds its
/// program: the node's own install (`own_bin`), else the first runnable
/// one on its `PATH` (absolute folders alone), as named.
pub(crate) fn find_on_path(name: &str, own_bin: &Path, path: &OsString) -> Option<PathBuf> {
    std::iter::once(own_bin.to_path_buf()).chain(std::env::split_paths(path).filter(|dir| dir.is_absolute())).find_map(|dir| crate::setup::runnable_as(dir.join(name)))
}

/// Whether `file` is named as Pill's own `pill-printenv` (any case, with or
/// without `.exe`): the one helper found beside `pill-node` alone and held as
/// one file, never with the folder it is in.
pub(crate) fn is_secret_env_helper(file: &Path) -> bool {
    file.file_name().is_some_and(|name| pill_proto::integrations_exec::is_secret_env_helper_name(&name.to_string_lossy()))
}

/// Whether `file` is the very file (device and inode) an `env` on `path`,
/// `/usr/bin` or `/bin` is: one program that is many by the name it is
/// called by (`coreutils`, BusyBox), whatever this name of it is. One that
/// cannot be read is an error, never taken as another file.
#[cfg(unix)]
fn is_env(file: &Path, path: &OsString) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let id = |meta: &std::fs::Metadata| (meta.dev(), meta.ino());
    let this = id(&std::fs::metadata(file)?);
    let folders = std::env::split_paths(path).chain(["/usr/bin", "/bin"].map(PathBuf::from)).filter(|dir| dir.is_absolute());
    for env in folders.map(|dir| dir.join("env")) {
        match std::fs::metadata(&env) {
            Ok(meta) if id(&meta) == this => return Ok(true),
            Ok(_) => {}
            Err(err) if matches!(err.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory | std::io::ErrorKind::PermissionDenied) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(false)
}

#[cfg(not(unix))]
fn is_env(_file: &Path, _path: &OsString) -> std::io::Result<bool> {
    Ok(false)
}

/// A call from elsewhere's helper programs (`runtime.exec_helpers`), each
/// checked again ([`exec_helper_check`]: the hub's word is never taken),
/// found on the node ([`find_on_path`]), and with links followed still a
/// helper ([`exec_helper_check`] on its real name: `node` linked to a
/// shell is refused) and not the same file as `env` ([`is_env`]: a
/// multicall program hard-linked under a helper's name), never in a folder
/// the run writes, a temporary one or `guarded` (pill's profiles, secrets,
/// runs and outputs). Any that is not refuses the run (fail closed); each
/// once, as named.
///
/// Pill's own `pill-printenv` is `secret_env_helper`, the one beside
/// `pill-node` ([`crate::integrations::pill_printenv_bin`]), and never one
/// found on the `PATH` or in `own_bin`: a call whose machine has none is
/// refused. It is checked as any other, but that it may be in a temporary
/// folder, as `pill-node` itself then is ([`TEMPORARY`]).
pub(crate) fn helpers_found(helpers: &[String], own_bin: &Path, path: &OsString, writable: &[PathBuf], guarded: &[PathBuf], secret_env_helper: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    if helpers.len() > pill_proto::integrations_exec::EXEC_HELPERS_MOST {
        return Err(format!("a call from elsewhere names more than {} helper programs: it is never run", pill_proto::integrations_exec::EXEC_HELPERS_MOST));
    }
    let written: Vec<PathBuf> = named_both_ways(writable.iter().chain(guarded).cloned());
    let kept: Vec<PathBuf> = named_both_ways(writable.iter().chain(guarded).cloned().chain(TEMPORARY.iter().map(PathBuf::from)));
    let mut out: Vec<PathBuf> = Vec::new();
    for name in helpers {
        exec_helper_check(name)?;
        let pills_own = is_secret_env_helper(Path::new(name));
        let found = if pills_own {
            secret_env_helper.map(Path::to_path_buf).ok_or_else(|| format!("{name}, which hands this integration its secret, is not installed beside pill-node on this machine: update or reinstall pill.dev there"))?
        } else {
            find_on_path(name, own_bin, path).ok_or_else(|| format!("{name}, a helper program this integration runs, is not installed on this machine"))?
        };
        let real = std::fs::canonicalize(&found).map_err(|err| format!("{name}: {err}"))?;
        let real_name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // The system's `printenv` is named only by a hub that was not told of
        // Pill's own: a machine whose update did not bring it yet.
        let next_step = if name == pill_proto::integrations_exec::SYSTEM_SECRET_ENV_HELPER { ". Update pill.dev on this machine once more, or reinstall it: it then uses its own pill-printenv instead" } else { "" };
        if let Err(why) = exec_helper_check(&real_name) {
            return Err(format!("{name} is {}: {why}{next_step}", real.display()));
        }
        if is_env(&real, path).map_err(|err| format!("{name}: {err}"))? {
            return Err(format!("{name} is the same file as env on this machine: a helper is never a program that starts any other{next_step}"));
        }
        let (never_from, said) = if pills_own { (&written, "a folder a run writes or pill's own") } else { (&kept, "a folder a run writes, a temporary one or pill's own") };
        if [&found, &real].iter().any(|file| never_from.iter().any(|dir| file.starts_with(dir))) {
            return Err(format!("{name} is in {said}: a helper is never run from there"));
        }
        // A helper that is a script (an asdf or pyenv shim, a `#!/bin/sh`
        // wrapper): what its `#!` line runs is held as the helper is, two
        // hops, `/usr/bin/env`'s target included; a shell or a launcher
        // there refuses the run (`#18273` R1 P2-1).
        let mut current = real.clone();
        for _ in 0..2 {
            // Not read in time: refused, never taken as no script
            // (`#18273`'s shell and launcher checks are never skipped).
            let parts = shebang_parts(&current, path).map_err(|held| format!("{name} could not be checked: {held}"))?;
            let Some((interpreter, target)) = parts else { break };
            let names_env = interpreter.file_name().is_some_and(|n| n == "env");
            let next = if names_env {
                let Some(target) = target else {
                    return Err(format!("{name} is a script whose `#!` line names /usr/bin/env without a program found here: a helper is never run that way"));
                };
                target
            } else {
                interpreter
            };
            let next_real = std::fs::canonicalize(&next).unwrap_or_else(|_| next.clone());
            for one in [&next, &next_real] {
                let one_name = one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Err(why) = exec_helper_check(&one_name) {
                    return Err(format!("{name} is a script run by {}: {why}", one.display()));
                }
                if kept.iter().any(|dir| one.starts_with(dir)) {
                    return Err(format!("{name} is a script run from a folder a run writes, a temporary one or pill's own: a helper is never run that way"));
                }
            }
            if is_env(&next_real, path).map_err(|err| format!("{name}: {err}"))? {
                return Err(format!("{name} is a script run by {}, the same file as env on this machine: a helper is never run that way", next.display()));
            }
            current = next_real;
        }
        if !out.contains(&found) {
            out.push(found);
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ Seatbelt

pub(crate) fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""))
}

/// The Keychain's Mach services, never looked up by a proxied run
/// (`com.apple.trustd` stays, for TLS).
pub(crate) const KEYCHAIN_SERVICES: &[&str] = &["com.apple.SecurityServer", "com.apple.securityd.xpc", "com.apple.secd", "com.apple.security.agent", "com.apple.security.authhost", "com.apple.security.KeychainStoring", "com.apple.ctkd.token-client"];
/// The resolver's Mach services: a proxied run resolves no name itself.
pub(crate) const DNS_SERVICES: &[&str] = &["com.apple.dnssd.service", "com.apple.mDNSResponder", "com.apple.mDNSResponderHelper"];

/// Whether this system's sandbox can let a proxied run reach one local
/// socket and no other by its path. Seatbelt can. Linux cannot: Landlock
/// has no rule for a pathname `AF_UNIX` `connect()`, and seccomp cannot read
/// the path it is given, so its filter refuses every such socket.
pub(crate) fn supports_unix_socket_allowlist() -> bool {
    cfg!(target_os = "macos")
}

/// Whether a local socket's path may be let out to as it stands: nothing is
/// there yet (its listener is just starting), or what is there is no link and
/// has no other name (a hard link: a name here for a socket elsewhere). Any
/// other error looking at it is a no.
pub(crate) fn socket_is_its_own(socket: &Path) -> bool {
    match std::fs::symlink_metadata(socket) {
        Ok(meta) => {
            #[cfg(unix)]
            let linked = std::os::unix::fs::MetadataExt::nlink(&meta) > 1;
            #[cfg(not(unix))]
            let linked = false;
            !meta.file_type().is_symlink() && !linked
        }
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Each path the rule for one local socket names: its folder as given and as
/// the system names it, the socket's own name after it. None for a path that
/// is not absolute, steps back (`..`), ends in more than its name (a `/`), is
/// not UTF-8, holds a NUL or a line break, or is not its own
/// ([`socket_is_its_own`]): a socket's link is never followed.
pub(crate) fn unix_socket_literals(socket: &Path) -> Vec<PathBuf> {
    use std::path::Component;
    let steps_only_down = socket.components().all(|part| !matches!(part, Component::ParentDir | Component::CurDir));
    let (Some(folder), Some(Component::Normal(name))) = (socket.parent(), socket.components().next_back()) else { return Vec::new() };
    // `components` passes over a last `/`, which `lstat` would follow a link by.
    let ends_in_its_name = folder.join(name).as_os_str() == socket.as_os_str();
    if !socket.is_absolute() || !steps_only_down || !ends_in_its_name || !plain_path(socket) {
        return Vec::new();
    }
    // Its folder may not be there yet (`/var/run/app`, its daemon down): named
    // as the system will name it, by the deepest folder above that is.
    let mut named: Vec<PathBuf> = Vec::new();
    for folder in as_far_as_real(folder).into_iter().chain([folder.to_path_buf()]) {
        let path = folder.join(name);
        if !named.contains(&path) {
            named.push(path);
        }
    }
    if !named.iter().all(|path| socket_is_its_own(path)) {
        return Vec::new();
    }
    named.into_iter().filter(|path| plain_path(path)).collect()
}

/// Whether a rule can name `path` as it is: UTF-8, with no NUL or line break.
pub(crate) fn plain_path(path: &Path) -> bool {
    path.to_str().is_some_and(|text| !text.contains(['\0', '\r', '\n']))
}

/// `path` as the system names it as far as it is there, links followed, and
/// what is not there yet after that as given (`/var/run/gone/x` is
/// `/private/var/run/gone/x` on macOS).
pub(crate) fn as_far_as_real(path: &Path) -> Option<PathBuf> {
    path.ancestors().find_map(|above| {
        let real = std::fs::canonicalize(above).ok()?;
        let rest = path.strip_prefix(above).ok()?;
        Some(if rest.as_os_str().is_empty() { real } else { real.join(rest) })
    })
}

/// The local sockets a proxied run may connect to, found and checked once,
/// as the run is made ready: what its Seatbelt profile says of them is
/// written from here as it stands, and no link is followed again. One moved
/// since leads the run nowhere: Seatbelt holds a connection to the path it
/// really ends at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LocalSockets {
    /// The exact paths it is let out to.
    pub(crate) named: Vec<PathBuf>,
    /// Those, every link on the way to their folders, and each folder above
    /// any of them: looked up alone, never read or listed.
    pub(crate) looked_up: Vec<PathBuf>,
}

impl LocalSockets {
    /// Let out to `named`, each a path already checked, reached by the links
    /// `hops`.
    pub(crate) fn add(&mut self, named: Vec<PathBuf>, hops: &[PathBuf]) {
        for path in named.iter().chain(hops).flat_map(|path| path.ancestors()) {
            if !self.looked_up.iter().any(|known| known == path) {
                self.looked_up.push(path.to_path_buf());
            }
        }
        for path in named {
            if !self.named.contains(&path) {
                self.named.push(path);
            }
        }
    }

    /// `sockets` as they are now, each that [`unix_socket_literals`] names,
    /// whoever's data they are in.
    #[cfg(all(test, unix))]
    pub(crate) fn found(sockets: &[PathBuf]) -> LocalSockets {
        let mut out = LocalSockets::default();
        for socket in sockets {
            let named = unix_socket_literals(socket);
            if !named.is_empty() {
                out.add(named, &socket.parent().map(crate::integrations::symlink_hops).unwrap_or_default());
            }
        }
        out
    }
}

/// The Seatbelt rules for a proxied run's network and programs, after its
/// files' ([`crate::integrations`]'s `seatbelt_profile`): no connection in
/// or out and nothing bound, save its proxy's port on `localhost` when it
/// has one and a connection out to each of `unix_sockets`, the exact paths
/// already checked ([`LocalSockets::named`]) as they are given, and then no
/// hard link made, so no other socket is given such a path; no lookup of the Keychain's or the resolver's
/// services; no program run but `exec`'s (the last matching rule wins).
pub(crate) fn seatbelt_rules(proxy_port: Option<u16>, unix_sockets: &[PathBuf], exec: &ExecAllow) -> String {
    let mut rules = String::from("(deny network-outbound)\n(deny network-inbound)\n(deny network-bind)\n");
    if let Some(port) = proxy_port {
        rules.push_str(&format!("(allow network-outbound (remote tcp \"localhost:{port}\"))\n"));
    }
    for path in unix_sockets {
        rules.push_str(&format!("(allow network-outbound (literal {}))\n", quoted(path)));
    }
    // Neither `file-write*` nor `network-outbound` covers it.
    if !unix_sockets.is_empty() {
        rules.push_str("(deny file-link)\n");
    }
    let names = |services: &[&str]| services.iter().map(|name| format!("(global-name \"{name}\")")).collect::<Vec<_>>().join(" ");
    rules.push_str(&format!("(deny mach-lookup {})\n", names(KEYCHAIN_SERVICES)));
    rules.push_str(&format!("(deny mach-lookup {})\n", names(DNS_SERVICES)));
    rules.push_str("(deny process-exec*)\n");
    let allowed: Vec<String> = named_both_ways(exec.files.iter().cloned())
        .iter()
        .map(|file| format!("(literal {})", quoted(file)))
        .chain(named_both_ways(exec.dirs.iter().cloned()).iter().map(|dir| format!("(subpath {})", quoted(dir))))
        .collect();
    if !allowed.is_empty() {
        rules.push_str(&format!("(allow process-exec* {})\n", allowed.join(" ")));
    }
    rules
}

// --------------------------------------------------------------------- Linux

/// Linux: Landlock (files, TCP from ABI 4, scopes from ABI 6), a seccomp
/// filter, and a user and network namespace of the run's own where the
/// kernel allows one. Made ready in the node ([`child_plan`]), applied in
/// the child between fork and exec ([`enter`]): system calls alone, on
/// data made before the fork.
#[cfg(target_os = "linux")]
pub(crate) mod linux {
    use std::path::Path;

    pub(crate) use pill_platform::confinement::linux::*;

    use super::{Egress, Net};
    use crate::integrations::Confine;

    /// The ruleset for `confine`, its network held as `net` says: the
    /// system's folders and the program's read, never run; its own folders
    /// written, never run from; only `exec_files` and `exec_dirs` run; its
    /// own process's `/proc` entry read; TCP connections to `port` alone
    /// (ABI 4: none at all without one, nothing bound); no abstract socket
    /// or signal outside it (ABI 6). [`Net::LandlockTcp`] needs ABI 4.
    pub(crate) fn plan(confine: &Confine, net: Net, port: Option<u16>) -> Result<Plan, String> {
        let abi = abi();
        if abi < 1 {
            return Err("this machine's kernel has no Landlock (Linux 5.13 or later, with landlock among its security modules): a call from another machine or a sandbox is never run unconfined".into());
        }
        if net == Net::LandlockTcp && abi < 4 {
            return Err("this machine's kernel has no Landlock TCP rules (Linux 6.7 or later) and no user namespaces: a call from another machine or a sandbox is never run unconfined".into());
        }
        let policy = pill_platform::confinement::ConfinementPolicy {
            write: confine.write.clone(),
            read: confine.read.clone(),
            private: Vec::new(),
            exec_files: confine.exec_files.clone(),
            exec_dirs: confine.exec_dirs.clone(),
            no_read: confine.no_read.clone(),
            proxy_port: port,
        };
        run_plan(&policy, abi)
    }

    /// The plan for a proxied run held as `egress` says. For a namespace
    /// with a proxy, the socket its listening socket comes back on is made
    /// now ([`Egress::arm`]).
    pub(crate) fn child_plan(confine: &Confine, egress: &Egress) -> Result<ChildPlan, String> {
        let landlock = plan(confine, egress.net(), egress.port())?;
        let userns = match egress.net() {
            Net::UserNetns => {
                let listen = match (egress.port(), egress.arm()?) {
                    (Some(port), Some(sock)) => Some((port, sock)),
                    _ => None,
                };
                Some(UserNs::new(listen))
            }
            Net::LandlockTcp => None,
            Net::Seatbelt => return Err("Seatbelt is macOS's: a call from elsewhere is never run unconfined".into()),
            Net::AppContainer => return Err("AppContainer is Windows': a call from elsewhere is never run unconfined".into()),
        };
        Ok(ChildPlan { landlock, filter: filter(), userns })
    }

    /// The command a proxied run starts on Linux: its program, its child
    /// confined as [`enter`] says before it runs it.
    pub(crate) fn command(program: &Path, args: &[String], confine: &Confine, egress: &Egress) -> Result<tokio::process::Command, String> {
        let mut command = tokio::process::Command::new(program);
        command.args(args);
        // A call that drives a browser: in the browser's own namespaces.
        if let Some(browser) = &confine.browser {
            let plan = browser.plan(confine)?;
            // SAFETY: as below.
            unsafe {
                command.pre_exec(move || enter_browser(&plan));
            }
            return Ok(command);
        }
        let plan = child_plan(confine, egress)?;
        // SAFETY: the closure runs in the child between fork and exec, and
        // makes only system calls on data made before the fork: no
        // allocation, no lock.
        unsafe {
            command.pre_exec(move || enter(&plan));
        }
        Ok(command)
    }
}

/// Windows' offline tier (W0): a call from elsewhere that names no host,
/// held in an AppContainer of its own ([`w0`]).
pub mod w0;
/// Windows' proxied tier (W1): one that names hosts, held in the same
/// container with the install's broker its one way out ([`w1`]).
pub mod w1;

#[cfg(test)]
mod tests;
