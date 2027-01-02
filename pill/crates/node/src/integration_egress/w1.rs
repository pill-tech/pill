//! The proxied tier on Windows (W1, Phase 3B, wiki
//! `architecture/windows/phase3a/appcontainer-live-matrix` §4): a call from
//! elsewhere that names hosts runs in the offline tier's container
//! ([`super::w0`]: the same grants, refused roots, Job, desktop, ledger and
//! teardown) with one way out, the node's broker on the loopback, which
//! lets it reach its own hosts alone.
//!
//! - **A one-time administrator setup** makes the way out
//!   (`pill-node setup-windows-confinement`, [`cli`];
//!   `pill_platform::appcontainer::pool`): a pool of package SIDs, their
//!   loopback exemption, and filters that let each reach
//!   `127.0.0.1:<port>` over TCP and block everything else, over IPv4 and
//!   IPv6. Checked again before every run, filters included; not whole, and
//!   the run is refused while the offline tier goes on working.
//! - **A slot each** ([`Ticket`], `pool::Lease`): a run holds one package
//!   SID alone, so no two runs may open each other's processes or folders.
//!   All taken, a run waits [`LEASE_WAIT`], then is refused; none is ever
//!   shared. A slot goes to the next run only once every process of the last
//!   has ended, its grants are off, its profile is made afresh and, after
//!   all that, its ledger is removed. One that cannot be cleaned keeps its
//!   ledger, and stays out of use until a start of the node's puts it right
//!   ([`reconcile`]).
//!   An MCP server holds its slot for its whole session, so such runs may
//!   hold only some of them ([`Ticket::for_session`]): a call that ends by
//!   itself never waits for a server that does not.
//! - **One broker** ([`Broker`]), as the filters name one port: opened with
//!   the pool, on that port alone. Another program on it, and no run that
//!   names a host starts: never another port, which no filter names.
//!   A connection is its run's by the process that owns it, which must be in
//!   that run's Job; anyone else's is closed unread. So many at once may
//!   wait to be told apart ([`TELLING_MOST`]), and so many of one run's to
//!   be served, so neither a program outside nor one run crowds out the
//!   others. Every request must
//!   carry that run's own credential besides (256 random bits, in the
//!   run's proxy variables alone), and is then held to that run's hosts
//!   and address ranges exactly as every other system's proxy holds one ([`super`]).
//!
//! `NO_PROXY` is left unset, as everywhere ([`super::NO_PROXY_ENV`]): a
//! program that goes round its proxy reaches nothing.

#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}};
use std::time::{Duration, Instant};

#[cfg(windows)]
use hyper::StatusCode;
#[cfg(windows)]
use pill_platform::appcontainer::{Attribution, Job, Patience, Refusal as NotTheirs, RunToken, connection_owner, in_rounds, pool};
#[cfg(windows)]
use std::net::SocketAddr;

#[cfg(windows)]
use tokio::sync::Semaphore;

#[cfg(windows)]
use super::{Egress, Net, Policy, w0};

/// The folder under `<data>/integrations` a pool run's ledger is kept in:
/// its own, as the offline tier's start-up sweep takes any other name in
/// its folder for another's and removes it.
pub(crate) const LEDGERS: &str = "appcontainer-pool";
/// How long a run waits for a slot when every one is taken.
#[cfg(windows)]
pub(crate) const LEASE_WAIT: Duration = Duration::from_secs(20);

/// The most connections whose run is still being told at once: past it none
/// is accepted, and the rest wait in the system's own queue.
#[cfg(windows)]
const TELLING_MOST: usize = 64;
/// The most connections one run may have waiting for one of its own
/// ([`super::CONNECTIONS_MOST`]) to end: past it they are closed.
#[cfg(windows)]
const WAITING_MOST: usize = 64;

/// The folder a node's pool runs' ledgers are kept in: one per slot at
/// most, named by its profile.
pub(crate) fn ledger_dir(install: &Path) -> PathBuf {
    install.join(crate::integrations::DIR).join(LEDGERS)
}

// ------------------------------------------------------------------ broker

/// The install's broker, for as long as the node runs.
#[cfg(windows)]
pub(crate) struct Broker {
    data: PathBuf,
    pool: Arc<pool::Pool>,
    port: u16,
    routes: Mutex<Vec<Arc<Admitted>>>,
    ids: AtomicU64,
}

/// A run the broker answers.
#[cfg(windows)]
struct Admitted {
    id: u64,
    who: Attribution,
    policy: Policy,
    waiting: Arc<Semaphore>,
}

/// This node's broker, once opened. One node per data folder, so one.
#[cfg(windows)]
static BROKER: Mutex<Option<Arc<Broker>>> = Mutex::new(None);

#[cfg(windows)]
impl Broker {
    /// The broker of the install whose data folder is `data`, opened the
    /// first time it is asked for: its pool, then its port.
    fn open(data: &Path) -> Result<Arc<Broker>, String> {
        let mut open = BROKER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(broker) = &*open {
            if broker.data != data {
                return Err("this node's broker is another data folder's: a call that reaches the network is never run unconfined".into());
            }
            return Ok(broker.clone());
        }
        let clean = |profile: &pill_platform::appcontainer::Profile| {
            let clean = put_right(data, profile.name());
            if !clean {
                tracing::warn!(profile = profile.name(), "a place for integration calls stays out of use: an earlier run's leavings are still to be taken off");
            }
            clean
        };
        let pool = pool::Pool::open(data, &clean).map_err(|err| not_set_up(&err))?;
        for why in pool.unusable() {
            tracing::warn!("a place for integration calls stays out of use: its profile could not be made: {why}");
        }
        let port = pool.setup().port;
        // This port or none: no filter lets the pool reach another, and
        // another program on it must never be what the pool reaches.
        let listener = pool::bind_broker(port).map_err(|err| format!("the network broker for integration calls could not listen on 127.0.0.1:{port} (is another program on it?): {err}. No call that reaches the network is run"))?;
        // Threads of its own: it outlives whichever runtime asked first.
        let started = |err: std::io::Error| format!("the network broker for integration calls could not start: {err}");
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("pill-broker").enable_all().build().map_err(started)?;
        // Listening before anything counts it open: one that failed here is
        // tried again by the next run, never taken for one that holds the port.
        let listener = {
            let _entered = runtime.enter();
            listener.set_nonblocking(true).and_then(|()| tokio::net::TcpListener::from_std(listener)).map_err(started)?
        };
        let broker = Arc::new(Broker { data: data.to_path_buf(), pool, port, routes: Mutex::default(), ids: AtomicU64::new(0) });
        let serving = broker.clone();
        std::thread::Builder::new().name("pill-broker".into()).spawn(move || runtime.block_on(serving.serve(listener))).map_err(started)?;
        tracing::info!(port, slots = broker.pool.setup().slots.len(), "the network broker for integration calls listens");
        *open = Some(broker.clone());
        Ok(broker)
    }

    fn routes(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Admitted>>> {
        self.routes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The run whose Job holds the process that owns the connection
    /// `client` → `broker`, and that process. Blocks: the machine's table of
    /// connections is read, once.
    fn whose(&self, client: SocketAddr, broker: SocketAddr) -> Option<(Arc<Admitted>, u32)> {
        let pid = connection_owner(client, broker).ok()?;
        // Copied out: no Windows call is made under the lock.
        let routes: Vec<Arc<Admitted>> = self.routes().clone();
        routes.into_iter().find(|run| run.who.holds(pid).is_ok()).map(|run| (run, pid))
    }

    async fn serve(self: Arc<Self>, listener: tokio::net::TcpListener) {
        let telling = Arc::new(Semaphore::new(TELLING_MOST));
        loop {
            // Before one is accepted, as every other system's proxy does.
            let Ok(told) = telling.clone().acquire_owned().await else { return };
            let (stream, client) = match listener.accept().await {
                Ok(accepted) => accepted,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            };
            let broker = self.clone();
            tokio::spawn(async move {
                let Ok(local) = stream.local_addr() else { return };
                let whose = tokio::task::spawn_blocking(move || broker.whose(client, local)).await;
                // No run's process: closed with nothing read or said.
                let Ok(Some((run, pid))) = whose else {
                    tracing::debug!("a connection to the network broker was no integration run's: closed");
                    return;
                };
                // Its run's to count from here on.
                let Ok(waiting) = run.waiting.clone().try_acquire_owned() else {
                    tracing::debug!("a run has too many connections waiting at the network broker: closed");
                    return;
                };
                drop(told);
                let _ = stream.set_nodelay(true);
                let mut policy = run.policy.clone();
                let mut stop = policy.stop.clone();
                // Each request again, with its credential: the process that
                // made the connection may have left the run since.
                policy.gate = Some(Arc::new(move |header| {
                    run.who.admits(pid, header).map_err(|why| {
                        tracing::debug!("a request to the network broker was refused: {why}");
                        match why {
                            NotTheirs::Token => (StatusCode::PROXY_AUTHENTICATION_REQUIRED, "pill: the proxy credential is missing or not this run's\n"),
                            _ => (StatusCode::FORBIDDEN, "pill: this connection is not the run's\n"),
                        }
                    })
                }));
                let connection = async {
                    // The run's own share, so one run never takes another's.
                    let Ok(Ok(permit)) = tokio::time::timeout(super::WAIT, policy.permits.clone().acquire_owned()).await else { return };
                    drop(waiting);
                    super::connection(stream, policy, Arc::new(permit)).await;
                };
                tokio::select! {
                    _ = connection => {}
                    _ = stop.changed() => {}
                }
            });
        }
    }
}

/// Whether nothing of an earlier run's is left to take off the slot whose
/// profile is `name`: it has no ledger. One that cannot be looked for
/// counts as there.
#[cfg(windows)]
pub(crate) fn put_right(data: &Path, name: &str) -> bool {
    std::fs::symlink_metadata(ledger_dir(data).join(format!("{name}.json"))).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
}

/// Why a run that names a host is refused where the setup is not whole.
#[cfg(windows)]
fn not_set_up(why: &std::io::Error) -> String {
    format!("this Windows machine cannot hold an integration's call or MCP server that reaches the network (RequiresAdministratorSetup: {why}): it is never run unconfined. Run `pill-node setup-windows-confinement` on it once as an administrator, then retry")
}

/// A planned run's hold on the broker: its credential, made before it
/// starts (its environment carries it).
#[cfg(windows)]
pub(crate) struct Proxied {
    broker: Arc<Broker>,
    token: RunToken,
}

#[cfg(windows)]
impl Proxied {
    /// The proxy its program is given, its credential in it.
    pub(crate) fn url(&self, port: u16) -> String {
        self.token.proxy_url(port)
    }

    /// The same credential as a user and a password, for a program that
    /// takes them apart.
    pub(super) fn credentials(&self) -> (&str, &str) {
        self.token.proxy_credentials()
    }

    /// Whether an MCP server's session would find a slot now.
    pub(super) fn session_fits(&self) -> bool {
        self.broker.pool.session_fits()
    }

    pub(super) fn ticket(&self, policy: Policy) -> Ticket {
        Ticket { broker: self.broker.clone(), token: self.token.clone(), policy, wait: LEASE_WAIT, until: None, session: false }
    }
}

/// A run's network in the proxied tier: the broker's port and a credential
/// of its own. Refused, saying what is missing, unless the setup is whole.
#[cfg(windows)]
pub(super) fn plan(hosts: &[String], cidrs: &[String], ports: &[super::EgressPort], install: &Path) -> Result<Egress, String> {
    let mut egress = Egress::plan_with(&[], &[], ports, Net::AppContainer)?;
    egress.hosts = super::hosts_checked(hosts)?.into();
    egress.cidrs = super::cidrs_checked(cidrs)?.into();
    let broker = Broker::open(install)?;
    let token = RunToken::new().map_err(|err| format!("the run's proxy credential could not be made: {err}"))?;
    egress.port = Some(broker.port);
    egress.proxied = Some(Proxied { broker, token });
    Ok(egress)
}

/// What starting a run in the proxied tier takes.
#[cfg(windows)]
pub(crate) struct Ticket {
    broker: Arc<Broker>,
    token: RunToken,
    policy: Policy,
    /// How long it waits for a slot.
    wait: Duration,
    /// When the call it is for is given up on, where that is known.
    until: Option<Instant>,
    /// Whether it is an MCP server's, which stays for its session.
    session: bool,
}

/// Refuses a run whose call is over by `now`: it would be killed as it
/// starts.
pub(crate) fn in_time(until: Option<Instant>, now: Instant) -> Result<(), String> {
    match until {
        Some(until) if now >= until => Err("this call's time was up before it could start (places for integration calls with network access may all have been taken): timed out, and nothing was run. Try again shortly".into()),
        _ => Ok(()),
    }
}

/// Refuses a run whose profile was removed before it started.
pub(crate) fn still_wanted(called_off: bool) -> Result<(), String> {
    if called_off { Err("this call was called off before it could start: nothing was run".into()) } else { Ok(()) }
}

/// How often a wait for a place looks whether its run is still wanted.
const LEASE_TURN: Duration = Duration::from_millis(100);

/// What `lease` gives, asked again every [`LEASE_TURN`] while all are taken
/// (`None`), `wait` at most in all, and as long as its run is not
/// `called_off`: the last time says why there is none.
pub(crate) fn leased_in_turns<L, E>(wait: Duration, now: impl Fn() -> Instant, called_off: impl Fn() -> bool, mut lease: impl FnMut(Duration) -> Result<L, E>, taken: impl Fn(&E) -> bool, said: impl Fn(E) -> String) -> Result<L, String> {
    let began = now();
    loop {
        still_wanted(called_off())?;
        let left = wait.saturating_sub(now().saturating_duration_since(began));
        match lease(left.min(LEASE_TURN)) {
            Err(why) if taken(&why) && left > LEASE_TURN => {}
            leased => return leased.map_err(said),
        }
    }
}

/// What `lease` gives, while there is time left to use it: asked for only
/// before `until`, and handed to `give_back`, unused, where it came too late
/// or for a run `called_off` meanwhile.
pub(crate) fn leased_in_time<L>(until: Option<Instant>, now: impl Fn() -> Instant, called_off: impl Fn() -> bool, lease: impl FnOnce() -> Result<L, String>, give_back: impl FnOnce(L)) -> Result<L, String> {
    in_time(until, now())?;
    let leased = lease()?;
    match in_time(until, now()).and_then(|()| still_wanted(called_off())) {
        Ok(()) => Ok(leased),
        Err(late) => {
            give_back(leased);
            Err(late)
        }
    }
}

#[cfg(windows)]
impl Ticket {
    /// The same for an MCP server, which holds its slot for its whole
    /// session: one of those such runs may hold
    /// ([`pool::Pool::lease_session`]).
    pub(crate) fn for_session(mut self) -> Ticket {
        self.session = true;
        self
    }

    /// The same, waiting no longer for a slot than the call itself may take
    /// from now, and starting nothing after that: whoever asked for it waits
    /// no longer either.
    pub(crate) fn within(mut self, call: Duration) -> Ticket {
        self.wait = self.wait.min(call);
        self.until = Instant::now().checked_add(call);
        self
    }

    /// Waits for a slot past the end of its call, as a test needs to have one
    /// come free too late.
    #[cfg(test)]
    pub(crate) fn waiting(mut self, wait: Duration) -> Ticket {
        self.wait = wait;
        self
    }

    /// When the call's time is up ([`Ticket::within`]).
    pub(crate) fn until(&self) -> Option<Instant> {
        self.until
    }

    /// A slot for the run: waits up to [`LEASE_WAIT`] for one
    /// ([`Ticket::within`]), once the setup is found whole again. One that
    /// comes free only as the call's time runs out is given back as it was.
    /// Blocks, no longer than until its run is `called_off`.
    pub(crate) fn lease(&self, called_off: &dyn Fn() -> bool) -> Result<pool::Lease, String> {
        let said = |why| match why {
            pool::NoLease::NotReady(err) => not_set_up(&err),
            // No setup is missing: every place is taken, or none is left.
            why => why.to_string(),
        };
        let taken = |why: &pool::NoLease| matches!(why, pool::NoLease::Taken(_) | pool::NoLease::SessionsFull { .. });
        let lease = || leased_in_turns(self.wait, Instant::now, called_off, |wait| if self.session { self.broker.pool.lease_session(wait) } else { self.broker.pool.lease(wait) }, taken, said);
        leased_in_time(self.until, Instant::now, called_off, lease, pool::Lease::give_back)
    }

    /// Lets the processes of `job` use the broker with the run's
    /// credential, until the [`Route`] is dropped.
    pub(crate) fn admit(self, job: Arc<Job>) -> Route {
        let id = self.broker.ids.fetch_add(1, Ordering::Relaxed);
        self.broker.routes().push(Arc::new(Admitted { id, who: Attribution::bind(self.token, job), policy: self.policy, waiting: Arc::new(Semaphore::new(WAITING_MOST)) }));
        Route { broker: self.broker, id }
    }
}

/// A run the broker answers, until dropped.
#[cfg(windows)]
pub(crate) struct Route {
    broker: Arc<Broker>,
    id: u64,
}

#[cfg(windows)]
impl Drop for Route {
    fn drop(&mut self) {
        self.broker.routes().retain(|run| run.id != self.id);
    }
}

// --------------------------------------------------------------- reconcile

/// Puts right, at the node's start and before any run, what pool runs a
/// crash cut short: each slot's ledger's grants revoked, its profile made
/// afresh, its ledger removed. The pool's profiles stay (only their
/// contents go), unless an administrator has taken the setup down since:
/// then this user's go too, which that administrator could not reach.
/// Never fails the start: what could not be put right is said, holds up
/// nothing after it, and its slot stays out of use. Waits for what another
/// program holds no longer in all than for one ([`Patience`]).
#[cfg(windows)]
pub fn reconcile(install: &Path) -> (Vec<String>, Vec<String>) {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    let dir = ledger_dir(install);
    // As the offline tier's: all of them once before any is waited for.
    let mut slots: Vec<(String, PathBuf, Option<PathBuf>)> = Vec::new();
    for name in pool::monikers(install) {
        let _ = std::fs::remove_file(dir.join(format!("{name}.json.partial")));
        let path = dir.join(format!("{name}.json"));
        let book = match w0::read_ledger(&path, &|profile| profile.eq_ignore_ascii_case(&name)) {
            Ok(Some(book)) => book,
            Ok(None) => {
                // Whole or not at all ([`w0::write_ledger`]), so not one of
                // ours: what it was granted cannot be known. Kept.
                failed.push(format!("{}: not a ledger", path.display()));
                continue;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                failed.push(format!("{}: not read ({err}), kept for the next start", path.display()));
                continue;
            }
        };
        let left = w0::revoke_all(&book);
        if !left.is_empty() {
            failed.extend(left);
            continue;
        }
        slots.push((name, path, None));
    }
    let mut patience = Patience::new();
    let mut stuck: Vec<String> = Vec::new();
    for ((name, path, aside), emptied) in in_rounds(slots, &mut patience, std::thread::sleep, |(name, _, aside)| pool::refresh(name, &mut Patience::none(), aside)) {
        w0::say_moved(&name, &aside);
        match emptied.and_then(|()| std::fs::remove_file(&path)) {
            Ok(()) => done.push(name),
            Err(err) => {
                failed.push(format!("{name}: {err}"));
                stuck.push(name);
            }
        }
    }
    // But those just tried and said.
    let keep: Vec<&str> = stuck.iter().map(String::as_str).collect();
    match pool::forget(install, &keep, &mut patience) {
        Ok(swept) => {
            w0::say_moved("a pool taken down", &swept.moved);
            done.extend(swept.deleted);
            failed.extend(swept.failed);
        }
        Err(err) => failed.push(format!("the pool's profiles: {err}")),
    }
    (done, failed)
}

// --------------------------------------------------------------------- cli

/// What `setup-windows-confinement` was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cli {
    pub(crate) what: What,
    pub(crate) data: Option<PathBuf>,
    pub(crate) pool_size: Option<usize>,
    pub(crate) port: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum What {
    Setup,
    Status,
    Teardown,
}

const USAGE: &str = "usage: pill-node setup-windows-confinement [--data <the node's data folder>] [--pool-size 4..8] [--port 1024..49151] [--status | --teardown]
  Run once by an administrator (an elevated prompt), so integration calls from other machines may reach the hosts they name and nothing else.
  --data      the node's data folder, as the node itself is given it (else PILL_NODE_DATA)
  --status    says what is set up, changing nothing (needs no administrator)
  --teardown  takes it all down again";

pub(crate) fn parse_cli(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli { what: What::Setup, data: None, pool_size: None, port: None };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        let what = match name {
            "--status" => Some(What::Status),
            "--teardown" => Some(What::Teardown),
            _ => None,
        };
        if let Some(what) = what {
            if inline.is_some() || cli.what != What::Setup {
                return Err(format!("{arg}: one of --status and --teardown, once"));
            }
            cli.what = what;
            continue;
        }
        if !["--data", "--pool-size", "--port"].contains(&name) {
            return Err(format!("{arg}: not known"));
        }
        let value = inline.or_else(|| args.next().cloned()).filter(|value| !value.is_empty()).ok_or_else(|| format!("{name} takes a value"))?;
        match name {
            "--data" => cli.data = Some(PathBuf::from(value)),
            "--pool-size" => cli.pool_size = Some(value.parse().ok().filter(|size| (4..=8).contains(size)).ok_or_else(|| format!("--pool-size is 4 to 8, not {value}"))?),
            _ => cli.port = Some(value.parse().ok().filter(|port| (1024..=49151).contains(port)).ok_or_else(|| format!("--port is 1024 to 49151, not {value}"))?),
        }
    }
    if cli.what != What::Setup && (cli.pool_size.is_some() || cli.port.is_some()) {
        return Err("--pool-size and --port are setup's alone".into());
    }
    Ok(cli)
}

/// `pill-node setup-windows-confinement`: the exit code (0 done, or, for
/// `--status`, set up whole; 1 not; 2 not understood).
#[cfg(windows)]
pub fn cli(args: &[String]) -> i32 {
    let cli = match parse_cli(args) {
        Ok(cli) => cli,
        Err(why) => {
            eprintln!("pill-node: {why}\n{USAGE}");
            return 2;
        }
    };
    let Some(data) = cli.data.or_else(|| std::env::var_os("PILL_NODE_DATA").filter(|data| !data.is_empty()).map(PathBuf::from)) else {
        eprintln!("pill-node: which node's? Name its data folder with --data (or PILL_NODE_DATA)\n{USAGE}");
        return 2;
    };
    // An install is known by its data folder's path: a folder that is not
    // there is a slip, and would be set up for no node.
    if !data.is_absolute() || (cli.what == What::Setup && !data.is_dir()) {
        eprintln!("pill-node: {} is not a node's data folder (an absolute path to one that is there)", data.display());
        return 2;
    }
    println!("data folder: {}", data.display());
    let mut moved = Vec::new();
    let done = match cli.what {
        What::Setup => pool::setup(&data, cli.pool_size, cli.port, &mut moved).map(drop),
        What::Teardown => pool::teardown(&data, &mut moved),
        What::Status => Ok(()),
    };
    for path in &moved {
        println!("moved away, as this user may not delete it (an administrator has to): {}", path.display());
    }
    let mut status = pool::status(&data);
    if cli.what == What::Teardown && done.is_ok() {
        // It was found, and is gone: that nothing is there now says no more.
        status.unsure = None;
    }
    print!("{}", status.text());
    match (cli.what, done) {
        (_, Err(err)) => {
            eprintln!("pill-node: {err}");
            1
        }
        (What::Status, Ok(())) => i32::from(status.ready.is_err()),
        (What::Setup, Ok(())) => {
            println!("set up: integration calls from other machines may now reach the hosts they name");
            0
        }
        (What::Teardown, Ok(())) if status.machine_wide() => {
            eprintln!("pill-node: something of the setup is still there");
            1
        }
        (What::Teardown, Ok(())) => {
            println!("taken down: nothing of the setup is left");
            0
        }
    }
}
