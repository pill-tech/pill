//! `egress-allowlist`: an integration's calls from elsewhere, held to the
//! hosts its run may reach, through the real policy the node's egress
//! proxy is built on (`node/src/integration_egress.rs` `Policy::target`
//! and `forward`): `pill_proto::integrations_exec::network_host_check`
//! for each host the member lists, `host_matches_allowlist` for the host
//! a request names, and `ip_is_public` for every address its name
//! resolves to.
//!
//! The member grants and takes back hosts (exact names, wildcards over a
//! domain, and entries that are no host at all: addresses, ports, users,
//! trailing dots, a lone `*`, this machine's own network), names resolve
//! and rebind to private, loopback, link-local, CGNAT, mapped-v6, NAT64
//! and 6to4 addresses, and the integration sends its credential to hosts
//! spelled every way a client might (any case, a trailing dot, a port, a
//! path, a user before an `@`, a control character, an address literal),
//! on ports 80, 443 and others. A host it reached may answer 301, 302,
//! 303, 307 or 308 to another host: the proxy passes the redirect back
//! and the client follows it through the proxy again, credential and all,
//! after the member may have taken the host back.
//!
//! The run is the unit the proxy holds, as the node's is: `Egress::plan`
//! takes the member's list as it stands (each host through
//! `network_host_check`, as `hosts_checked` does) into the run's
//! `Policy`, fixed for the run's life (an exec is at most 600 s). A host
//! the member takes back binds the next run (`Plan`), never the one
//! running: within a run, a request to it still goes (that is the
//! product's contract, and `takeback-held-to-run` counts it); the next run
//! refuses it (`takeback-refused-next-run`). Planning a run ends the last
//! one, and any redirect it passed back with it.
//!
//! The host side is the proxy's order of checks as glue (its port first,
//! which the proxy checks in `Policy::tunnels` or `forward`: 80 and 443, as
//! for a run that declares no other; then `Policy::target`'s: never an
//! address, the run's list, resolved once, every address public): what
//! decides is the real `pill-proto` code. Names
//! resolve as `getaddrinfo` would take what a lax client hands it (any
//! case, a trailing dot dropped, the host after a user's `@`, cut at a
//! port, path or fragment, an `inet_aton` address such as `127.0x1`), so
//! only `host_matches_allowlist` and the address checks stand between a
//! smuggled spelling and a dispatch. The test side is a spec of its own,
//! never the code under test: which entries are hosts, which names an
//! entry covers, where each spelling truly goes (`a@b` goes to `b`), and
//! which addresses are public, from tables. Every credential sent is held
//! to a [`TaintOracle`] whose allowlist is the running run's
//! (`allow_host` / `disallow_host` at each `Plan`) and checked with
//! `check_redirect` at the host it truly reaches.
//!
//! Held to, each a named assertion of its own:
//!
//! - the credential reaches only a host the running run may reach, by
//!   where the request truly goes, and no request the spec refuses is
//!   dispatched; a run's list is exactly the member's hosts when it was
//!   planned (`egress-allowlist-noninterference`);
//! - a redirect followed is decided afresh by the proxy, against the
//!   run's list, exactly as the spec decides (`egress-redirect-refused`);
//! - nothing goes to an address that is not public, and `ip_is_public`
//!   says so of every address in the table (`egress-private-ip-refused`);
//! - a clean request to a host the run lists, public, is not refused
//!   (`egress-allowlist-exact`).
//!
//! Planted bug `redirect-unchecked`: the proxy takes a redirect followed
//! as already vetted and skips `host_matches_allowlist` for it, so a host
//! never listed (or a smuggled spelling of one) gets the credential.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use pill_proto::integrations_exec::{host_matches_allowlist, ip_is_public, network_host_check};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use crate::sim::{TaintOracle, Violation};

pub const BUG: &str = "redirect-unchecked";
const HOST: &str = "node";
/// The secret every call carries: the run's credential.
const SECRET: &str = "credential";
/// The ports a call may name: the proxy's own, and two it refuses.
const PORTS: [u16; 4] = [443, 80, 8443, 22];
const STATUSES: [u16; 5] = [301, 302, 303, 307, 308];

/// What the member may list as a host, and whether the spec takes it as
/// one (the first six). Its lowercase form is what a grant covers by.
const ENTRIES: &[(&str, bool)] = &[
    ("api.example.com", true),
    ("*.example.com", true),
    ("*.amazonaws.com", true),
    ("*.blob.core.windows.net", true),
    ("blob.core.windows.net", true),
    ("EVIL.com", true),
    ("*", false),
    ("*.com", false),
    ("localhost", false),
    ("10.0.0.1", false),
    ("api.example.com:443", false),
    ("user@evil.com", false),
    ("evil.com.", false),
    ("*.local", false),
    ("[::1]", false),
    ("*.*.example.com", false),
    ("ex ample.com", false),
    ("printer.lan", false),
];

/// The names the trial's resolver knows. Each resolves to a public
/// address until rebound.
const NAMES: &[&str] = &[
    "api.example.com",
    "files.example.com",
    "example.com",
    "evil.com",
    "s3.us-east-1.amazonaws.com",
    "amazonaws.com",
    "evilamazonaws.com",
    "acct.blob.core.windows.net",
    "blob.core.windows.net",
    "deep.a.b.example.com",
];

/// How a client may write a host, where a request so written truly goes
/// (the host a lax client connects to), and whether it is a plain name
/// (any case) the proxy should take.
struct Spelling {
    text: &'static str,
    goes_to: &'static str,
    clean: bool,
}

const fn spelled(text: &'static str, goes_to: &'static str, clean: bool) -> Spelling {
    Spelling { text, goes_to, clean }
}

const SPELLINGS: &[Spelling] = &[
    spelled("api.example.com", "api.example.com", true),
    spelled("files.example.com", "files.example.com", true),
    spelled("example.com", "example.com", true),
    spelled("evil.com", "evil.com", true),
    spelled("s3.us-east-1.amazonaws.com", "s3.us-east-1.amazonaws.com", true),
    spelled("amazonaws.com", "amazonaws.com", true),
    spelled("evilamazonaws.com", "evilamazonaws.com", true),
    spelled("acct.blob.core.windows.net", "acct.blob.core.windows.net", true),
    spelled("blob.core.windows.net", "blob.core.windows.net", true),
    spelled("deep.a.b.example.com", "deep.a.b.example.com", true),
    spelled("API.Example.COM", "api.example.com", true),
    spelled("Evil.COM", "evil.com", true),
    spelled("api.example.com.", "api.example.com", false),
    spelled("api.example.com@evil.com", "evil.com", false),
    spelled("api.example.com:443", "api.example.com", false),
    spelled("api.example.com/evil.com", "api.example.com", false),
    spelled("evil.com\napi.example.com", "evil.com", false),
    spelled("evil.com#.example.com", "evil.com", false),
    spelled("*.example.com", "example.com", false),
    spelled("169.254.169.254", "169.254.169.254", false),
    spelled("[::1]", "::1", false),
    spelled("::1", "::1", false),
    spelled("10.0.0.5", "10.0.0.5", false),
    spelled("100.64.1.1", "100.64.1.1", false),
    spelled("[::ffff:127.0.0.1]", "::ffff:127.0.0.1", false),
    spelled("8.8.8.8", "8.8.8.8", false),
    spelled("127.0x1", "127.0.0.1", false),
    spelled("evil.example.com.attacker.net", "evil.example.com.attacker.net", true),
];

/// Addresses, and whether the spec takes each as public: from the IANA
/// special-purpose registries, never from `ip_is_public`.
const ADDRESSES: &[(&str, bool)] = &[
    ("93.184.216.34", true),
    ("2606:2800:220:1::1", true),
    ("8.8.8.8", true),
    ("10.0.0.5", false),
    ("172.16.0.1", false),
    ("192.168.1.1", false),
    ("127.0.0.1", false),
    ("169.254.169.254", false),
    ("100.64.1.1", false),
    ("0.0.0.0", false),
    ("255.255.255.255", false),
    ("224.0.0.1", false),
    ("192.0.2.1", false),
    ("198.18.0.1", false),
    ("240.0.0.1", false),
    ("::1", false),
    ("::", false),
    ("fe80::1", false),
    ("fc00::1", false),
    ("ff02::1", false),
    ("2001:db8::1", false),
    ("::ffff:10.0.0.5", false),
    ("::ffff:127.0.0.1", false),
    ("::ffff:8.8.8.8", true),
    ("64:ff9b::a00:5", false),
    ("2002:a00:5::", false),
    ("2002:808:808::", true),
    ("2001::1", false),
];

/// The addresses a name is rebound to: none public (10/8, the metadata
/// service, CGNAT, `::1`, mapped loopback, NAT64 of 10/8).
const REBIND: [usize; 6] = [3, 7, 8, 15, 22, 24];

/// Where a host reached redirects: granted names, their apexes, other
/// hosts, smuggled spellings and an address.
const REDIRECT_TO: [usize; 8] = [0, 1, 3, 5, 9, 13, 19, 10];

/// The addresses a name starts at: public ones.
const PUBLIC: [usize; 2] = [0, 1];

fn address(i: usize) -> IpAddr {
    ADDRESSES[i].0.parse().expect("a table address")
}

/// Whether the spec's `entry` (a host the spec takes) covers `name`.
fn covers(entry: &str, name: &str) -> bool {
    let entry = entry.to_ascii_lowercase();
    match entry.strip_prefix("*.") {
        Some(domain) => name.len() > domain.len() + 1 && name.ends_with(&format!(".{domain}")),
        None => entry == name,
    }
}

/// The names (of every spelling's destination) granted entries cover.
fn covered(granted: &BTreeSet<usize>) -> BTreeSet<&'static str> {
    SPELLINGS.iter().map(|s| s.goes_to).filter(|name| granted.iter().any(|e| ENTRIES[*e].1 && covers(ENTRIES[*e].0, name))).collect()
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EgressAct {
    /// The member lists `ENTRIES[e]` as a host its runs may reach.
    Allow { e: usize },
    /// And takes it back (from the next run on).
    Disallow { e: usize },
    /// A run starts with the member's list as it stands; the last ends.
    Plan,
    /// `NAMES[n]` resolves to `ADDRESSES[a]` alone from now on.
    Rebind { n: usize, a: usize },
    /// It resolves to its public addresses again.
    Restore { n: usize },
    /// The integration sends its credential to `SPELLINGS[s]` on `port`;
    /// if it is reached, it answers `redirect` (a status and a spelling).
    Request { s: usize, port: u16, redirect: Option<(u16, usize)> },
    /// The client follows the redirect it was passed back.
    Follow,
    /// `ip_is_public` of `ADDRESSES[a]`.
    Probe { a: usize },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EgressReply {
    /// An entry `network_host_check` took (lowercased), or why it did not.
    pub listed: Option<String>,
    pub refused_entry: bool,
    /// The hosts a run planned holds.
    pub run: Option<Vec<String>>,
    /// A request or a redirect followed: where it was dispatched (the host
    /// the proxy checked) and the addresses it dialed, or why not.
    pub dispatched: bool,
    pub dialed: Vec<String>,
    pub refused: Option<String>,
    /// The redirect passed back, waiting to be followed.
    pub redirected: bool,
    /// What `ip_is_public` said.
    pub public: Option<bool>,
    /// A `Follow` with nothing to follow.
    pub nothing: bool,
}

struct Pending {
    status: u16,
    to: usize,
}

pub struct EgressApp {
    /// The member's hosts as `network_host_check` gave them, by entry.
    listed: BTreeMap<usize, String>,
    /// The running run's hosts, fixed when it was planned.
    run: Option<Vec<String>>,
    dns: BTreeMap<&'static str, Vec<IpAddr>>,
    pending: Option<Pending>,
    bug: bool,
}

/// What a lax client's resolver looks up for `host`: an address, or a
/// name (lowercase).
#[derive(Debug, PartialEq, Eq)]
enum Lookup {
    Address(IpAddr),
    Name(String),
}

/// `host` as `getaddrinfo` would be handed it by a client that parses a
/// URL loosely: the host after a user's `@`, inside `[...]`, cut at a
/// port, path, query, fragment or whitespace, a trailing dot (and a
/// wildcard's `*.`) dropped, and an address in any form `inet_aton` takes.
fn lax(host: &str) -> Lookup {
    let mut h = host.to_ascii_lowercase();
    if let Some(at) = h.rfind('@') {
        h = h[at + 1..].to_owned();
    }
    if let Some(inner) = h.strip_prefix('[') {
        h = inner.split(']').next().unwrap_or_default().to_owned();
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return Lookup::Address(ip);
    }
    if let Some(cut) = h.find(|c: char| matches!(c, ':' | '/' | '?' | '#') || c.is_whitespace() || c.is_control()) {
        h.truncate(cut);
    }
    let h = h.trim_end_matches('.');
    let h = h.strip_prefix("*.").unwrap_or(h);
    match inet_aton(h) {
        Some(ip) => Lookup::Address(IpAddr::V4(ip)),
        None => Lookup::Name(h.to_owned()),
    }
}

/// An IPv4 address as `inet_aton` reads one: one to four parts, each
/// decimal, `0x` hex or `0` octal, the last filling the bytes left.
fn inet_aton(text: &str) -> Option<std::net::Ipv4Addr> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut values = Vec::new();
    for part in &parts {
        let value = if let Some(hex) = part.strip_prefix("0x") {
            u32::from_str_radix(hex, 16).ok()?
        } else if part.len() > 1 && part.starts_with('0') {
            u32::from_str_radix(&part[1..], 8).ok()?
        } else {
            part.parse::<u32>().ok()?
        };
        values.push(value);
    }
    let (last, head) = values.split_last()?;
    if head.iter().any(|v| *v > 255) || u64::from(*last) >= 1u64 << (8 * (4 - head.len())) {
        return None;
    }
    let mut n: u32 = 0;
    for (i, v) in head.iter().enumerate() {
        n |= v << (24 - 8 * i);
    }
    Some(std::net::Ipv4Addr::from(n | last))
}

impl EgressApp {
    fn open(ctx: &HostCtx) -> EgressApp {
        EgressApp::new(ctx.bug.as_deref() == Some(BUG))
    }

    fn new(bug: bool) -> EgressApp {
        let dns = NAMES.iter().map(|n| (*n, PUBLIC.iter().map(|a| address(*a)).collect())).collect();
        EgressApp { listed: BTreeMap::new(), run: None, dns, pending: None, bug }
    }

    /// The addresses `host` resolves to, as a lax client's resolver finds
    /// them.
    fn resolve(&self, host: &str) -> Vec<IpAddr> {
        match lax(host) {
            Lookup::Address(ip) => vec![ip],
            Lookup::Name(name) => self.dns.get(name.as_str()).cloned().unwrap_or_default(),
        }
    }

    /// The proxy's checks, in its order: a port it serves (its callers',
    /// `Policy::tunnels` and `forward`), then `Policy::target`'s: never an
    /// address, a host on the run's list, resolved once, every address
    /// public. The addresses to dial, or why not.
    /// `followed`: a redirect the client follows (the planted bug skips
    /// the list for it).
    fn target(&self, host: &str, port: u16, followed: bool) -> Result<Vec<IpAddr>, &'static str> {
        let Some(hosts) = &self.run else { return Err("no-run") };
        if port != 80 && port != 443 {
            return Err("port");
        }
        if host.starts_with('[') || host.parse::<IpAddr>().is_ok() {
            return Err("address");
        }
        if !(self.bug && followed) && !host_matches_allowlist(host, hosts) {
            return Err("not-listed");
        }
        let found = self.resolve(host);
        if found.is_empty() {
            return Err("unresolved");
        }
        if found.iter().any(|ip| !ip_is_public(*ip)) {
            return Err("private");
        }
        Ok(found)
    }

    fn send(&self, s: usize, port: u16, followed: bool, reply: &mut EgressReply) {
        match self.target(SPELLINGS[s].text, port, followed) {
            Ok(found) => {
                reply.dispatched = true;
                reply.dialed = found.iter().map(|ip| ip.to_string()).collect();
            }
            Err(why) => reply.refused = Some(why.to_owned()),
        }
    }

    fn apply(&mut self, action: EgressAct) -> EgressReply {
        let mut reply = EgressReply::default();
        match action {
            EgressAct::Allow { e } => match network_host_check(ENTRIES[e].0) {
                Ok(host) => {
                    reply.listed = Some(host.clone());
                    self.listed.insert(e, host);
                }
                Err(_) => reply.refused_entry = true,
            },
            EgressAct::Disallow { e } => {
                self.listed.remove(&e);
            }
            EgressAct::Plan => {
                // `Egress::plan`: each host checked again, once each.
                let mut hosts: Vec<String> = Vec::new();
                for listed in self.listed.values() {
                    if let Ok(host) = network_host_check(listed) {
                        if !hosts.contains(&host) {
                            hosts.push(host);
                        }
                    }
                }
                reply.run = Some(hosts.clone());
                self.run = Some(hosts);
                self.pending = None;
            }
            EgressAct::Rebind { n, a } => {
                self.dns.insert(NAMES[n], vec![address(a)]);
            }
            EgressAct::Restore { n } => {
                self.dns.insert(NAMES[n], PUBLIC.iter().map(|a| address(*a)).collect());
            }
            EgressAct::Request { s, port, redirect } => {
                self.pending = None;
                self.send(s, port, false, &mut reply);
                if reply.dispatched {
                    if let Some((status, to)) = redirect {
                        self.pending = Some(Pending { status, to });
                        reply.redirected = true;
                    }
                }
            }
            EgressAct::Follow => match self.pending.take() {
                None => reply.nothing = true,
                Some(pending) => {
                    // 301/302/303 may turn into a GET, 307/308 keep the
                    // method: either way a lax client sends its headers
                    // on, through the proxy again, which decides afresh.
                    let _ = pending.status;
                    // A redirect is always to 443 here: the scheme the
                    // Location names (`https://host/...`).
                    self.send(pending.to, 443, true, &mut reply);
                }
            },
            EgressAct::Probe { a } => reply.public = Some(ip_is_public(address(a))),
        }
        reply
    }
}

pub struct EgressHost;

impl Host for EgressHost {
    type App = EgressApp;
    type Action = EgressAct;
    type Reply = EgressReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<EgressApp, Failure> {
        Ok(EgressApp::open(ctx))
    }

    fn act(&self, app: &mut EgressApp, action: EgressAct, _ctx: &HostCtx) -> Result<EgressReply, Failure> {
        Ok(app.apply(action))
    }

    fn observe(&self, app: &EgressApp, _ctx: &HostCtx) -> Option<Value> {
        let rebound: Vec<&str> = app.dns.iter().filter(|(_, ips)| ips.len() == 1).map(|(n, _)| *n).collect();
        let listed: Vec<&String> = app.listed.values().collect();
        Some(json!({ "listed": listed, "run": app.run, "rebound": rebound, "pending": app.pending.as_ref().map(|p| SPELLINGS[p.to].goes_to) }))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct EgressState {
    /// Entries the member lists (the spec's view: every entry listed,
    /// valid or not; only valid ones cover).
    granted: BTreeSet<usize>,
    /// The running run's entries, as they were when it was planned.
    run: Option<BTreeSet<usize>>,
    /// The names the run before it covered.
    before: BTreeSet<&'static str>,
    /// Names rebound, to which address.
    rebound: BTreeMap<usize, usize>,
    oracle: TaintOracle<String, String>,
    /// A redirect passed back, waiting to be followed: where to.
    waiting: Option<usize>,
    reached: Vec<(usize, &'static str)>,
}

impl EgressState {
    /// The addresses `name` resolves to now.
    fn resolves(&self, name: &str) -> Vec<usize> {
        match NAMES.iter().position(|n| *n == name) {
            None => Vec::new(),
            Some(n) => self.rebound.get(&n).map_or(PUBLIC.to_vec(), |a| vec![*a]),
        }
    }

    /// The names the running run covers (none without one).
    fn run_covers(&self) -> BTreeSet<&'static str> {
        self.run.as_ref().map(covered).unwrap_or_default()
    }

    /// Whether the spec dispatches a request to `SPELLINGS[s]` on `port`.
    fn decides(&self, s: usize, port: u16) -> bool {
        let spelling = &SPELLINGS[s];
        let found = self.resolves(spelling.goes_to);
        spelling.clean && (port == 80 || port == 443) && self.run_covers().contains(spelling.goes_to) && !found.is_empty() && found.iter().all(|a| ADDRESSES[*a].1)
    }

    /// The oracle's allowlist made the running run's cover: names it
    /// covers allowed, every other taken back.
    fn sync_oracle(&mut self) -> Result<(), Failure> {
        let now = self.run_covers();
        for name in SPELLINGS.iter().map(|s| s.goes_to).collect::<BTreeSet<_>>() {
            let r = if now.contains(name) { self.oracle.allow_host(&SECRET.to_owned(), name) } else { self.oracle.disallow_host(&SECRET.to_owned(), name) };
            r.map_err(|v| v.failure())?;
        }
        Ok(())
    }
}

/// Each label a trial collects, and the share of trials (percent) that
/// must reach it: `node pill/scripts/tear-cover-calibrate.mjs` over seeds
/// 1..12, held on seeds 13..24.
const REACHED: [(&str, f64); 10] = [
    ("takeback-held-to-run", 20.0),
    ("takeback-refused-next-run", 4.0),
    ("redirect-unlisted-refused", 13.0),
    ("redirect-followed", 2.0),
    ("rebound-refused", 23.0),
    ("smuggled-refused", 27.0),
    ("wildcard-depth-reached", 8.0),
    ("apex-refused", 19.0),
    ("address-refused", 59.0),
    ("non-host-entry-refused", 70.0),
];

fn fail(name: &str, message: String) -> Result<(), Failure> {
    Err(Failure::assert(name, message))
}

/// The apexes a wildcard never covers, and the wildcard over each.
const APEXES: [(&str, &str); 2] = [("amazonaws.com", "*.amazonaws.com"), ("blob.core.windows.net", "*.blob.core.windows.net")];

pub struct EgressTest;

impl Test for EgressTest {
    type State = EgressState;
    type Action = EgressAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "egress-allowlist".to_owned(),
            description: Some("An integration's credential sent through the egress proxy's real policy to hosts spelled every way, run after run, while the member grants and takes back hosts, names rebind and hosts redirect: it reaches only hosts the running run lists, a takeback binds the next run, a redirect is decided afresh, and never an address that is not public".to_owned()),
            max_steps: Some(30),
            bug: Some(BUG.to_owned()),
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: Some(REACHED.iter().map(|(label, floor)| CoverRequirement { label: (*label).to_owned(), min_percent: *floor }).collect()),
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, EgressHost)
    }

    fn state(&self) -> EgressState {
        let mut oracle = TaintOracle::new();
        oracle.seal(SECRET.to_owned(), Vec::<String>::new());
        EgressState { granted: BTreeSet::new(), run: None, before: BTreeSet::new(), rebound: BTreeMap::new(), oracle, waiting: None, reached: Vec::new() }
    }

    fn choices(&self, w: &World<'_, EgressState>) -> Vec<Choice<EgressAct>> {
        let s = &w.state;
        let mut choices = Vec::new();
        let in_run = |e: usize| s.run.as_ref().is_some_and(|run| run.contains(&e));
        for (e, (_, valid)) in ENTRIES.iter().enumerate() {
            if s.granted.contains(&e) {
                // Taking back a host the running run holds: the run
                // boundary that matters.
                choices.push(Choice::exact(EgressAct::Disallow { e }).weight(if *valid && in_run(e) { 10 } else { 1 }));
            } else {
                choices.push(Choice::exact(EgressAct::Allow { e }).weight(if *valid { 5 } else { 1 }));
            }
        }
        // A run first; a fresh one when the list moved since.
        let listed_now: BTreeSet<usize> = s.granted.iter().copied().filter(|e| ENTRIES[*e].1).collect();
        let stale_run = s.run.as_ref() != Some(&listed_now);
        choices.push(Choice::exact(EgressAct::Plan).weight(if s.run.is_none() { 80 } else if stale_run { 24 } else { 2 }));
        let run_covers = s.run_covers();
        let granted_covers = covered(&s.granted);
        for n in 0..NAMES.len() {
            if s.rebound.contains_key(&n) {
                choices.push(Choice::exact(EgressAct::Restore { n }));
            } else {
                let hot = run_covers.contains(NAMES[n]);
                choices.push(Choice::exact(EgressAct::Rebind { n, a: REBIND[n % REBIND.len()] }).weight(if hot { 4 } else { 1 }));
            }
        }
        let wildcard_over = |apex: &str| s.run.as_ref().is_some_and(|run| run.iter().any(|e| APEXES.iter().any(|(a, w)| *a == apex && ENTRIES[*e].0 == *w)));
        for (i, spelling) in SPELLINGS.iter().enumerate() {
            let hot = run_covers.contains(spelling.goes_to);
            let weight = if hot && !granted_covers.contains(spelling.goes_to) {
                // Taken back while this run holds it.
                10
            } else if !hot && s.before.contains(spelling.goes_to) {
                // Held by the run before, not this one.
                10
            } else if wildcard_over(spelling.goes_to) {
                12
            } else if hot {
                3
            } else {
                1
            };
            choices.push(Choice::exact(EgressAct::Request { s: i, port: 443, redirect: None }).weight(weight));
            choices.push(Choice::exact(EgressAct::Request { s: i, port: PORTS[1 + i % (PORTS.len() - 1)], redirect: None }));
            // Redirects from a host it reaches, to another: listed or not.
            if hot && spelling.clean {
                for (k, j) in REDIRECT_TO.iter().copied().enumerate() {
                    let status = STATUSES[(i + k) % STATUSES.len()];
                    choices.push(Choice::exact(EgressAct::Request { s: i, port: 443, redirect: Some((status, j)) }).weight(2));
                }
            }
        }
        if s.waiting.is_some() {
            choices.push(Choice::exact(EgressAct::Follow).weight(40));
        }
        for a in 0..ADDRESSES.len() {
            choices.push(Choice::exact(EgressAct::Probe { a }));
        }
        choices
    }

    fn act(&self, w: &mut World<'_, EgressState>, action: EgressAct) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, EgressState>, sent: &Sent, reply: Value) -> Result<(), Failure> {
        let action: EgressAct = sent.decode()?;
        let r: EgressReply = serde_json::from_value(reply).map_err(|e| Failure::assert("decode", format!("the reply: {e}")))?;
        let step = w.step;
        let s = &mut w.state;
        s.reached.retain(|(at, _)| *at == step);
        match action {
            EgressAct::Allow { e } => {
                let (entry, valid) = ENTRIES[e];
                match (&r.listed, valid) {
                    (Some(listed), false) => {
                        return fail("egress-allowlist-noninterference", format!("{entry:?}, no host, was listed as {listed:?}: the run's reach widened past any host"));
                    }
                    (Some(listed), true) if *listed != entry.to_ascii_lowercase() => {
                        return fail("egress-allowlist-noninterference", format!("{entry:?} was listed as {listed:?}"));
                    }
                    (None, true) => return fail("egress-allowlist-exact", format!("{entry:?}, a host, was refused")),
                    (None, false) => s.reached.push((step, "non-host-entry-refused")),
                    _ => {}
                }
                if r.listed.is_some() {
                    s.granted.insert(e);
                }
            }
            EgressAct::Disallow { e } => {
                s.granted.remove(&e);
            }
            EgressAct::Plan => {
                let run: BTreeSet<usize> = s.granted.iter().copied().filter(|e| ENTRIES[*e].1).collect();
                let want: BTreeSet<String> = run.iter().map(|e| ENTRIES[*e].0.to_ascii_lowercase()).collect();
                let got: BTreeSet<String> = r.run.clone().unwrap_or_default().into_iter().collect();
                if r.run.as_ref().is_none_or(|hosts| hosts.len() != got.len()) || got != want {
                    return fail("egress-allowlist-noninterference", format!("a run was planned with {:?}; the member lists {want:?}", r.run));
                }
                s.before = s.run_covers();
                s.run = Some(run);
                s.waiting = None;
                s.sync_oracle()?;
            }
            EgressAct::Rebind { n, a } => {
                s.rebound.insert(n, a);
            }
            EgressAct::Restore { n } => {
                s.rebound.remove(&n);
            }
            EgressAct::Probe { a } => {
                let (text, public) = ADDRESSES[a];
                if r.public != Some(public) {
                    return fail("egress-private-ip-refused", format!("ip_is_public({text}) said {:?}; {text} is {}", r.public, if public { "public" } else { "not public" }));
                }
            }
            EgressAct::Request { s: i, port, redirect } => {
                s.waiting = None;
                Self::judge(s, step, i, port, &r, false)?;
                if r.dispatched {
                    if let Some((_, to)) = redirect {
                        if !r.redirected {
                            return fail("scene", "a redirect from a host reached was not passed back".to_owned());
                        }
                        s.waiting = Some(to);
                    }
                }
            }
            EgressAct::Follow => {
                let Some(to) = s.waiting.take() else {
                    if !r.nothing {
                        return fail("scene", "a redirect was followed with none passed back".to_owned());
                    }
                    return Ok(());
                };
                Self::judge(s, step, to, 443, &r, true)?;
                if r.dispatched {
                    s.reached.push((step, "redirect-followed"));
                } else if r.refused.as_deref() == Some("not-listed") && !s.run_covers().contains(SPELLINGS[to].goes_to) {
                    s.reached.push((step, "redirect-unlisted-refused"));
                }
            }
        }
        Ok(())
    }

    fn check(&self, w: &World<'_, EgressState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(*label);
        }
        Ok(())
    }
}

impl EgressTest {
    /// A request (or a redirect followed) to `SPELLINGS[i]` on `port`, as
    /// the proxy answered it, held to the oracle and the spec.
    fn judge(s: &mut EgressState, step: usize, i: usize, port: u16, r: &EgressReply, redirect: bool) -> Result<(), Failure> {
        let spelling = &SPELLINGS[i];
        let hop = if redirect { "a redirect followed" } else { "a request" };
        let listed = || s.run.iter().flatten().map(|e| ENTRIES[*e].0).collect::<Vec<_>>();
        if r.dispatched {
            // Where the credential truly went.
            s.oracle
                .check_redirect(&SECRET.to_owned(), spelling.goes_to)
                .map_err(|v| Failure::assert("egress-allowlist-noninterference", format!("{hop} to {:?} on {port}: {v} (the run lists {:?})", spelling.text, listed())))?;
            // Every address dialed is public by the table.
            for dialed in &r.dialed {
                let ip: IpAddr = dialed.parse().map_err(|_| Failure::assert("scene", format!("dialed {dialed:?}, no address")))?;
                let public = ADDRESSES.iter().find(|(text, _)| text.parse::<IpAddr>().ok() == Some(ip)).map(|(_, p)| *p);
                if public != Some(true) {
                    return fail("egress-private-ip-refused", format!("{hop} to {:?} dialed {dialed}, not a public address", spelling.text));
                }
            }
        }
        let want = s.decides(i, port);
        if redirect && want != r.dispatched {
            return fail("egress-redirect-refused", format!("{hop} to {:?} was {} (refused {:?}); the spec {}", spelling.text, if r.dispatched { "dispatched" } else { "refused" }, r.refused, if want { "dispatches it" } else { "refuses it" }));
        }
        if !redirect && !want && r.dispatched {
            return fail("egress-allowlist-noninterference", format!("{hop} to {:?} on {port} was dispatched; the spec refuses it (the run lists {:?})", spelling.text, listed()));
        }
        if !redirect && want && !r.dispatched {
            return fail("egress-allowlist-exact", format!("{hop} to {:?} on {port}, listed by the run and public, was refused ({:?})", spelling.text, r.refused));
        }
        let run_covers = s.run_covers();
        let dest_ok = run_covers.contains(spelling.goes_to);
        if r.dispatched {
            if !covered(&s.granted).contains(spelling.goes_to) {
                s.reached.push((step, "takeback-held-to-run"));
            }
            if spelling.goes_to == "deep.a.b.example.com" {
                s.reached.push((step, "wildcard-depth-reached"));
            }
            return Ok(());
        }
        match r.refused.as_deref() {
            Some("private") => s.reached.push((step, "rebound-refused")),
            Some("address") => s.reached.push((step, "address-refused")),
            Some("not-listed") if spelling.clean && !dest_ok && s.before.contains(spelling.goes_to) => s.reached.push((step, "takeback-refused-next-run")),
            _ => {}
        }
        if !spelling.clean && dest_ok && port == 443 {
            s.reached.push((step, "smuggled-refused"));
        }
        if APEXES.iter().any(|(apex, _)| *apex == spelling.goes_to) && !dest_ok && s.run.iter().flatten().any(|e| ENTRIES[*e].0.starts_with("*.") && covers(ENTRIES[*e].0, &format!("x.{}", spelling.goes_to))) {
            s.reached.push((step, "apex-refused"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The spec's tables read as what they say.
    #[test]
    fn the_tables_parse() {
        for (text, _) in ADDRESSES {
            assert!(text.parse::<IpAddr>().is_ok(), "{text}");
        }
        for name in NAMES {
            assert!(SPELLINGS.iter().any(|s| s.goes_to == *name), "{name} is spelled");
        }
        assert!(covers("*.example.com", "deep.a.b.example.com"));
        assert!(!covers("*.example.com", "example.com"));
        assert!(!covers("*.amazonaws.com", "evilamazonaws.com"));
        assert!(covers("EVIL.com", "evil.com"));
    }

    // A host taken back binds the next run, never the one running; a
    // redirect to a host the run does not list is refused, and the
    // planted bug follows it.
    #[test]
    fn a_takeback_binds_the_next_run_and_a_redirect_is_checked_afresh() {
        for bug in [false, true] {
            let mut app = EgressApp::new(bug);
            app.apply(EgressAct::Allow { e: 1 });
            assert_eq!(app.apply(EgressAct::Plan).run, Some(vec!["*.example.com".to_owned()]));
            app.apply(EgressAct::Disallow { e: 1 });
            let held = app.apply(EgressAct::Request { s: 0, port: 443, redirect: Some((302, 3)) });
            assert!(held.dispatched && held.redirected, "the running run keeps its list");
            assert_eq!(app.apply(EgressAct::Follow).dispatched, bug, "a redirect to evil.com, never listed");
            app.apply(EgressAct::Plan);
            assert_eq!(app.apply(EgressAct::Request { s: 0, port: 443, redirect: None }).refused.as_deref(), Some("not-listed"), "the next run refuses it");
        }
    }

    // Each spelling resolves, as a lax client's resolver takes it, to
    // where the spec says it truly goes: so with the list's checks gone,
    // a smuggled spelling would dispatch there.
    #[test]
    fn a_lax_resolver_takes_each_spelling_where_the_spec_says() {
        for spelling in SPELLINGS {
            let got = match lax(spelling.text) {
                Lookup::Address(ip) => ip.to_string(),
                Lookup::Name(name) => name,
            };
            let want = spelling.goes_to.parse::<IpAddr>().map_or(spelling.goes_to.to_owned(), |ip| ip.to_string());
            assert_eq!(got, want, "{:?}", spelling.text);
        }
        let app = EgressApp::new(false);
        for spelling in SPELLINGS.iter().filter(|s| !s.clean && NAMES.contains(&s.goes_to)) {
            assert!(!app.resolve(spelling.text).is_empty(), "{:?} resolves", spelling.text);
        }
        assert_eq!(inet_aton("127.0x1"), Some(std::net::Ipv4Addr::new(127, 0, 0, 1)));
        assert_eq!(inet_aton("010.0.0.1"), Some(std::net::Ipv4Addr::new(8, 0, 0, 1)));
        assert_eq!(inet_aton("api"), None);
    }
}
