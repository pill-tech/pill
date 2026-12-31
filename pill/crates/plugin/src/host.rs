//! The plugin host: one process per configured channel, started, stopped
//! and started again when it dies; its network limited to the hosts the
//! member approved; its secrets given only at `configure`; every call
//! checked against what its manifest declares before the plugin sees it;
//! its webhooks verified; its health kept; and what it receives handed to
//! the record through the [`Book`]. A `self_only` channel writes only to
//! the member's own address: the one pairing (or the hub) taught it
//! ([`Host::set_member_address`]), else the channel's own line.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::book::{Book, ChannelSpec, Source};
use crate::manifest::{check_setup_url, Address, Audience, ConversationKind, Feature, Inbound, Manifest, Package, PartKind, Signal};
use crate::protocol::{
    code, method, Backfill, Button, Configure, ConversationRef, Delete, Edit, FetchMedia, Fetched, Health, HealthState, InboundEvent, LocationFix, LocationQuery, LocationRequest, LocationRequested,
    LocationResult, LocationState, Membership, Paired, Pairing, Part, PluginTier, ProfilePhotoResult, Received, Resolved, RpcError, Send, SendState, Sent, SetProfilePhoto, Status, Target, Transport, Typing, Voice, Webhook, WebhookAnswer,
};
use crate::confine::{Exchange, NotTaken, Run};
use crate::proxy::{Proxy, Refusal, Why};
use crate::rpc::{Note, Process};

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Ends at `at`; never, with none.
async fn due(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

/// A reply that did not go out in full: the providers' ids of the messages
/// that surely did, the messages that did not or may not have (as they
/// were shaped), and why. `uncertain`: it stopped at a message the
/// provider may have taken (`error.code` is [`code::UNCERTAIN`]). Nothing
/// sends it again by itself: a caller that sends the same reply again with
/// the same key gives each message the same key as before, so a provider
/// that honours keys never lands one twice; a part of it sent again under
/// another key may.
#[derive(Debug)]
pub struct ReplyFailed {
    pub sent: Vec<String>,
    pub unsent: Vec<String>,
    pub error: RpcError,
    pub uncertain: bool,
}

impl ReplyFailed {
    /// A reply that went out as far as `sent`, and stopped for `error`.
    pub fn new(sent: Vec<String>, unsent: Vec<String>, error: RpcError) -> ReplyFailed {
        let uncertain = error.code == code::UNCERTAIN;
        ReplyFailed { sent, unsent, error, uncertain }
    }
}

/// The words every uncertain send's reason holds, so one read back from
/// the record is known for what it was.
pub const UNCERTAIN_WORDS: &str = "may or may not have arrived";

/// What a send the provider may or may not have taken is told as.
fn uncertain(n: usize) -> RpcError {
    RpcError::new(code::UNCERTAIN, format!("message {} {UNCERTAIN_WORDS}, and nothing after it was sent: look at the conversation before sending it again, so it does not arrive twice", n + 1))
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Folders the built-in plugins' programs are in, looked in before the
    /// `PATH`. The host's own program's folder by default.
    pub built_in_programs: Vec<PathBuf>,
    /// The hub's data folder, which no plugin reads but for its own folder
    /// in it, and where the host keeps what passes between it and them
    /// ([`HOST_FOLDER`]). None: that goes beside the channels' folders.
    pub data: Option<PathBuf>,
    /// How long a call may take.
    pub call_wait: Duration,
    /// How long `configure` may take.
    pub configure_wait: Duration,
    /// How long one channel's start may take in [`Host::start_all`] (its
    /// plugin checked, run, configured and asked how it is): past it the
    /// plugin is stopped and the channel said not started, and the others,
    /// started beside it, are not held.
    pub start_wait: Duration,
    /// Whether a plugin that dies is started again.
    pub restart: bool,
    /// The most times in a row it is started again.
    pub restarts_most: u32,
    /// How long the pause before each of several messages is, a character
    /// of the next message, between `pace_least` and `pace_most`; all the
    /// pauses of one reply together at most `pace_total`. Typing goes
    /// beside the pause, never before it.
    pub pace_per_char: Duration,
    pub pace_least: Duration,
    pub pace_most: Duration,
    pub pace_total: Duration,
    /// The most a typing indicator between messages may hold the next one:
    /// typing is a nicety, given up past this, never waited out.
    pub typing_wait: Duration,
    /// How often a running plugin is asked how it is. Each answer is passed
    /// on, an unchanged one too, with when the next ask is due; a failed
    /// send makes the next ask due at once. None: asked only at start and
    /// when [`Host::health`] is called.
    pub check_every: Option<Duration>,
}

/// The folder in the hub's data where the host keeps files on their way to
/// and from plugins, and a check's throwaway folders: the hub's alone.
pub const HOST_FOLDER: &str = "plugin-host";

/// How long one channel's start may take in [`Host::start_all`], unless the
/// host is told otherwise.
pub const START_WAIT: Duration = Duration::from_secs(25);

/// How often a plugin is asked how it is, unless the host is told otherwise.
pub const CHECK_EVERY: Duration = Duration::from_secs(5 * 60);

impl Default for Options {
    fn default() -> Options {
        let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        Options {
            built_in_programs: beside.into_iter().collect(),
            data: None,
            call_wait: Duration::from_secs(30),
            configure_wait: Duration::from_secs(30),
            start_wait: START_WAIT,
            restart: true,
            restarts_most: 5,
            pace_per_char: Duration::from_millis(20),
            pace_least: Duration::from_millis(300),
            pace_most: Duration::from_millis(1500),
            pace_total: Duration::from_secs(4),
            typing_wait: Duration::from_millis(1500),
            check_every: Some(CHECK_EVERY),
        }
    }
}

/// Why a webhook was not passed on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookRefused {
    /// No such channel here, or one that takes no webhooks.
    NoChannel,
    /// The channel is there, but its plugin is not running: still to start,
    /// starting, started again, or it could not start. For the provider to
    /// post again later, never a channel gone.
    NotRunning,
    Unverified,
    Failed(String),
}

struct Running {
    spec: ChannelSpec,
    manifest: Manifest,
    process: Arc<Process>,
    proxy: Proxy,
    /// Kept in the host's memory only, to verify webhooks.
    webhook_secret: Option<String>,
    /// None until it first says how it is: that first word is news too.
    health: Mutex<Option<Health>>,
    /// Held while a health is kept and told, so that the record hears them
    /// in the order they are kept.
    telling: tokio::sync::Mutex<()>,
    /// From where its proxy's refusals count as lately, as the last ask
    /// left it for the watch and for what the plugin says unasked.
    lately: Mutex<Lately>,
    /// How many refusals its proxy counted as the last ask ended.
    refused_by_ask: AtomicU64,
    /// An ask laid keys said to be refused to a host refused before it began,
    /// and the plugin has not worked since: not done twice.
    keys_excused: AtomicBool,
    /// When it is next asked how it is; none while nothing is due (no
    /// cadence, or it has stopped).
    next_check: Mutex<Option<Instant>>,
    /// A cadence ask is in flight.
    asking: AtomicBool,
    sent: Mutex<VecDeque<Instant>>,
    /// Sends in the last second, for `burst_per_second`.
    burst: tokio::sync::Mutex<VecDeque<Instant>>,
    /// The protocol version agreed at start.
    version: u32,
    /// The providers' ids of the messages it passed on lately: a repeat
    /// (a webhook retried, a stream replayed) is passed on once.
    seen: Mutex<VecDeque<String>>,
    stopping: AtomicBool,
    /// Where files pass between it and the host.
    exchange: Arc<Exchange>,
}

/// How many recent ids a channel remembers to know a repeat.
const SEEN_MOST: usize = 1024;

/// How long a plugin has to set (or clear) its profile photo: an upload
/// and a few calls to the provider (Linq's and Photon's take up to five).
pub const PROFILE_PHOTO_WAIT: Duration = Duration::from_secs(90);

/// The least time between two backfills a channel's pokes start.
pub const POKE_GAP: Duration = Duration::from_secs(5);

/// Backfills started by pokes (webhooks to a channel with no secret),
/// per channel: one at a time, one more owed when poked meanwhile, and
/// never two within the gap.
#[derive(Default)]
pub(crate) struct Pokes {
    by: Mutex<HashMap<String, Poke>>,
}

#[derive(Default)]
struct Poke {
    /// A backfill is going, or waiting its turn.
    busy: bool,
    /// Poked while busy: one more after it.
    again: bool,
    last: Option<tokio::time::Instant>,
}

impl Pokes {
    /// Whether the caller is to start the backfills; while one is going,
    /// one more is owed instead.
    pub(crate) fn poke(&self, channel: &str) -> bool {
        let mut by = locked(&self.by);
        let poke = by.entry(channel.to_owned()).or_default();
        if poke.busy {
            poke.again = true;
            return false;
        }
        poke.busy = true;
        true
    }

    /// Runs `run`, and again while it was poked meanwhile, each at least
    /// `gap` after the one before.
    pub(crate) async fn drain<F: std::future::Future<Output = ()>>(&self, channel: &str, gap: Duration, mut run: impl FnMut() -> F) {
        loop {
            let at = {
                let mut by = locked(&self.by);
                let now = tokio::time::Instant::now();
                by.entry(channel.to_owned()).or_default().last.map_or(now, |last| (last + gap).max(now))
            };
            tokio::time::sleep_until(at).await;
            {
                let mut by = locked(&self.by);
                let poke = by.entry(channel.to_owned()).or_default();
                poke.last = Some(tokio::time::Instant::now());
                poke.again = false;
            }
            run().await;
            let mut by = locked(&self.by);
            let poke = by.entry(channel.to_owned()).or_default();
            if !poke.again {
                poke.busy = false;
                return;
            }
        }
    }
}

pub struct Host {
    book: Arc<dyn Book>,
    options: Options,
    running: Mutex<HashMap<String, Arc<Running>>>,
    restarts: Mutex<HashMap<String, u32>>,
    pokes: Pokes,
    /// Each channel's member address, learned while pairing or set by the
    /// hub: where a `self_only` channel may write, before its own line.
    /// Kept across restarts; gone when the channel is stopped.
    members: Mutex<HashMap<String, Target>>,
    /// Each channel's claims used lately (a pairing phrase, a `/start`
    /// payload), normalized, with when: a message saying one again is a
    /// claim read again, never a message ([`Host::claim_used`]).
    claims: Mutex<HashMap<String, Vec<(String, Instant)>>>,
    /// Itself, for what a poke starts beside the webhook.
    me: Weak<Host>,
}

/// One channel's start in [`Host::start_all_with`], as it ends.
#[derive(Debug)]
pub struct StartedOne<'a> {
    pub channel: &'a str,
    pub result: &'a Result<Health, String>,
    /// How many have ended, this one with them, of how many.
    pub done: usize,
    pub total: usize,
}

/// A plugin being started: killed when dropped, unless it got to running.
struct Starting(Option<Arc<Process>>);

impl Starting {
    fn running(mut self) {
        self.0 = None;
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        if let Some(process) = self.0.take() {
            process.kill();
        }
    }
}

/// [`Host::kept`]: `data` and `key_file`, whole paths.
fn kept(data: Option<&Path>, key_file: Option<&Path>) -> Vec<PathBuf> {
    [data, key_file].into_iter().flatten().filter(|path| !path.as_os_str().is_empty()).map(|path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())).collect()
}

impl Host {
    pub fn new(book: Arc<dyn Book>, options: Options) -> Arc<Host> {
        if let Some(data) = &options.data {
            Exchange::sweep(&data.join(HOST_FOLDER));
        }
        let host = Arc::new_cyclic(|me| Host {
            book,
            options,
            running: Mutex::default(),
            restarts: Mutex::default(),
            pokes: Pokes::default(),
            members: Mutex::default(),
            claims: Mutex::default(),
            me: me.clone(),
        });
        host.book.bound(Arc::downgrade(&host));
        host
    }

    /// Starts every channel the record has; the ones that fail say why.
    /// See [`Host::start_all_with`].
    pub async fn start_all(self: &Arc<Self>) -> Vec<(String, Result<Health, String>)> {
        self.start_all_with(|_| {}).await
    }

    /// Starts every channel the record has, all at once, each within
    /// [`Options::start_wait`]: a plugin that hangs (or is slow) holds only
    /// its own channel, stopped and said not started past its wait, never
    /// the others. `each` is told of every channel as its start ends, in
    /// the order they end. The answers are in the record's order.
    pub async fn start_all_with(self: &Arc<Self>, each: impl FnMut(StartedOne<'_>)) -> Vec<(String, Result<Health, String>)> {
        match self.book.channels().await {
            Ok(channels) => self.start_these_with(channels, each).await,
            Err(why) => vec![(String::new(), Err(why))],
        }
    }

    /// [`Host::start_all_with`] over `channels`, as the record was read by
    /// the caller (who then knows just what was started).
    pub async fn start_these_with(self: &Arc<Self>, channels: Vec<ChannelSpec>, mut each: impl FnMut(StartedOne<'_>)) -> Vec<(String, Result<Health, String>)> {
        let total = channels.len();
        // Dropped (the hub stopped or demoted while they start), the set
        // aborts every start, and each start's plugin is stopped with it.
        let mut starting = tokio::task::JoinSet::new();
        let mut tasks = HashMap::new();
        let mut started: Vec<(String, Option<Result<Health, String>>)> = Vec::with_capacity(total);
        for (at, spec) in channels.into_iter().enumerate() {
            started.push((spec.id.clone(), None));
            let host = self.clone();
            let task = starting.spawn(async move { host.start_within(spec).await });
            tasks.insert(task.id(), at);
        }
        let mut done = 0;
        while let Some(joined) = starting.join_next_with_id().await {
            // A start that panicked is that channel's failure alone.
            let (task, result) = match joined {
                Ok((task, result)) => (task, result),
                Err(err) => (err.id(), Err(format!("its start failed: {err}"))),
            };
            let Some(&at) = tasks.get(&task) else { continue };
            done += 1;
            each(StartedOne { channel: &started[at].0, result: &result, done, total });
            started[at].1 = Some(result);
        }
        started.into_iter().filter_map(|(id, result)| Some((id, result?))).collect()
    }

    /// Starts one channel within [`Options::start_wait`]. See
    /// [`Host::start_with_budget`].
    async fn start_within(self: &Arc<Self>, spec: ChannelSpec) -> Result<Health, String> {
        self.start_with_budget(spec, Some(self.options.start_wait)).await
    }

    /// Starts one channel's plugin: checked, configured and asked how it is.
    pub async fn start(self: &Arc<Self>, spec: ChannelSpec) -> Result<Health, String> {
        self.start_with_budget(spec, None).await
    }

    /// Starts one channel's plugin: checked, run and configured, then asked
    /// how it is, and watched from its answer on (its notes are read after
    /// that answer, as [`keep_known_tier`] needs; meanwhile they wait).
    ///
    /// With a `budget`, the start is bounded by it: one not configured
    /// within it is stopped (and its process killed) and said not started.
    /// One configured is never stopped for being slow to say how it is:
    /// its first answer is waited for only as long as the budget has left,
    /// and past that the channel is said started, its first check still in
    /// flight; the answer lands when it comes (within `call_wait`), and only
    /// then is the plugin watched.
    async fn start_with_budget(self: &Arc<Self>, spec: ChannelSpec, budget: Option<Duration>) -> Result<Health, String> {
        let deadline = budget.map(|budget| tokio::time::Instant::now() + budget);
        let (running, notes) = match budget {
            None => self.configured(spec).await?,
            Some(budget) => match tokio::time::timeout(budget, self.configured(spec)).await {
                Ok(configured) => configured?,
                // Cut before it was running: its process went with the
                // start (`Starting`).
                Err(_) => return Err(format!("did not start within {budget:?}: its plugin was stopped")),
            },
        };
        let first = {
            let (host, running) = (self.clone(), running.clone());
            async move {
                // A cadence ask never goes beside the first.
                running.asking.store(true, Ordering::Release);
                let health = host.ask_health(&running).await;
                running.asking.store(false, Ordering::Release);
                host.watch(running, notes);
                health
            }
        };
        let Some(deadline) = deadline else { return Ok(first.await) };
        let mut first = tokio::spawn(first);
        match tokio::time::timeout_at(deadline, &mut first).await {
            Ok(Ok(health)) => Ok(health),
            Ok(Err(err)) => Err(format!("its first health check failed: {err}")),
            Err(_) => Ok(Health::of(HealthState::Degraded, Some("initial health check still in flight".into()))),
        }
    }

    /// A channel's plugin checked, run and configured, and running: the one
    /// before it stopped first. What is read of the disk is read off the
    /// runtime's workers (a hung mount holds this start alone). Cut part
    /// way, it kills the plugin; it is running only once it returns.
    async fn configured(self: &Arc<Self>, spec: ChannelSpec) -> Result<(Arc<Running>, tokio::sync::mpsc::UnboundedReceiver<Note>), String> {
        self.halt(&spec.id).await;
        let Prepared { package_dir, manifest, program } = {
            let (spec, built_in_programs) = (spec.clone(), self.options.built_in_programs.clone());
            tokio::task::spawn_blocking(move || prepare(&spec, &built_in_programs)).await.map_err(|err| err.to_string())??
        };
        {
            // A member address the plugin's manifest no longer takes is
            // forgotten, not written to.
            let mut members = locked(&self.members);
            if members.get(&spec.id).is_some_and(|member| member_ok(&manifest, member).is_err()) {
                members.remove(&spec.id);
            }
        }
        let exchange = Arc::new(Exchange::new(&self.host_folder(&spec))?);
        let (process, notes, proxy) = crate::confine::start(Run {
            channel: &spec.id,
            program: &program,
            args: &manifest.run.args,
            package: &package_dir,
            data: &spec.data_dir,
            exchange: Some(&exchange),
            approved: &spec.approved,
            built_in: spec.source == Source::BuiltIn,
            kept: &self.kept(),
        })
        .await?;
        // Until it is running, a start cut part way (its wait over, the hub
        // stopped) kills the plugin, never leaves it behind.
        let starting = Starting(Some(process.clone()));
        let mut secrets = serde_json::Map::new();
        for (field, name) in &spec.secrets {
            if let Some(value) = self.book.secret(name) {
                secrets.insert(field.clone(), Value::String(value));
            }
        }
        let webhook_secret = manifest.webhook_secret().and_then(|field| secrets.get(&field.name)).and_then(Value::as_str).map(str::to_owned);
        let configure = Configure {
            channel: spec.id.clone(),
            settings: spec.settings.clone(),
            secrets,
            own_address: spec.own_address.clone(),
            webhook_url: if manifest.permissions.public_webhook { self.book.webhook_url(&spec.id) } else { None },
            data_dir: spec.data_dir.to_string_lossy().into_owned(),
            // Checked sound above, so there is one.
            protocol: manifest.protocol().ok(),
            check_only: false,
        };
        let params = serde_json::to_value(&configure).map_err(|err| err.to_string())?;
        if let Err(err) = process.call(method::CONFIGURE, params, self.options.configure_wait).await {
            let log = process.log();
            process.kill();
            return Err(format!("{} would not configure: {err}{}", manifest.id, last_line(&log)));
        }
        let running = Arc::new(Running {
            spec: spec.clone(),
            manifest,
            process: process.clone(),
            proxy,
            webhook_secret,
            health: Mutex::new(None),
            telling: tokio::sync::Mutex::default(),
            lately: Mutex::default(),
            refused_by_ask: AtomicU64::new(0),
            keys_excused: AtomicBool::new(false),
            next_check: Mutex::new(None),
            asking: AtomicBool::new(false),
            sent: Mutex::default(),
            burst: tokio::sync::Mutex::default(),
            version: configure.protocol.as_ref().map_or(1, |protocol| protocol.version),
            seen: Mutex::default(),
            stopping: AtomicBool::new(false),
            exchange,
        });
        // Nothing is awaited from here on: a start cut is cut before this.
        locked(&self.running).insert(spec.id.clone(), running.clone());
        starting.running();
        Ok((running, notes))
    }

    /// Where the host's own files for a channel go.
    fn host_folder(&self, spec: &ChannelSpec) -> PathBuf {
        match &self.options.data {
            Some(data) => data.join(HOST_FOLDER),
            None => spec.data_dir.parent().unwrap_or(&spec.data_dir).join(HOST_FOLDER),
        }
    }

    /// What of the hub's no plugin reads: its data, and the file its master
    /// key is in where that is elsewhere (`PILL_KEY_FILE`).
    fn kept(&self) -> Vec<PathBuf> {
        kept(self.options.data.as_deref(), std::env::var_os("PILL_KEY_FILE").map(PathBuf::from).as_deref())
    }

    /// Where a plugin's program is.
    fn program(&self, manifest: &Manifest, dir: &Path, source: &Source) -> Result<PathBuf, String> {
        program_of(&self.options.built_in_programs, manifest, dir, source)
    }

    /// Reads a plugin's notifications until it ends, then says so and
    /// starts it again.
    fn watch(self: &Arc<Self>, running: Arc<Running>, mut notes: tokio::sync::mpsc::UnboundedReceiver<Note>) {
        let host = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(500));
            let mut refused_seen = 0;
            loop {
                tokio::select! {
                    note = notes.recv() => match note {
                        Some(note) => host.note(&running, note).await,
                        None => break,
                    },
                    _ = tick.tick() => {
                        let refused = running.proxy.refused().len();
                        // A plugin being stopped says nothing more of how
                        // it is: what it says may be of what came before.
                        if refused > refused_seen && !running.stopping.load(Ordering::Relaxed) {
                            refused_seen = refused;
                            // The refusals are read again beside the health
                            // kept: an ask may have ended since.
                            host.set_health(&running, false, |kept| watched_refusals(&running.manifest, &running.spec, &running.proxy.refused(), *locked(&running.lately), kept)).await;
                        }
                    }
                    _ = due(*locked(&running.next_check)) => {
                        // Nothing more is due until this ask ends: it
                        // counts the next from itself. Asked beside the
                        // loop, so what the plugin sends meanwhile is read,
                        // and one at a time.
                        *locked(&running.next_check) = None;
                        let free = !running.asking.swap(true, Ordering::AcqRel);
                        if free && !running.process.is_gone() && !running.stopping.load(Ordering::Relaxed) {
                            let (host, running) = (host.clone(), running.clone());
                            tokio::spawn(async move {
                                host.ask_health(&running).await;
                                running.asking.store(false, Ordering::Release);
                            });
                        } else if free {
                            running.asking.store(false, Ordering::Release);
                        }
                    }
                }
            }
            // Nothing is asked of it until it is started again.
            *locked(&running.next_check) = None;
            if running.stopping.load(Ordering::Relaxed) {
                return;
            }
            // Gone by itself.
            let status = running.process.exited().map(|code| format!(" (exit {code})")).unwrap_or_default();
            let reason = format!("the plugin stopped{status}{}", last_line(&running.process.log()));
            host.set_health(&running, false, |_| Some(Health::failing(reason))).await;
            let id = running.spec.id.clone();
            let still_ours = locked(&host.running).get(&id).is_some_and(|now| Arc::ptr_eq(now, &running));
            if !still_ours || !host.options.restart {
                return;
            }
            let tries = {
                let mut restarts = locked(&host.restarts);
                let tries = restarts.entry(id.clone()).or_insert(0);
                *tries += 1;
                *tries
            };
            if tries > host.options.restarts_most {
                return;
            }
            tokio::time::sleep(Duration::from_millis(250 * (1 << tries.min(6)))).await;
            let again: std::pin::Pin<Box<dyn std::future::Future<Output = Result<Health, String>> + std::marker::Send>> = Box::pin({
                let host = host.clone();
                let spec = running.spec.clone();
                async move { host.start(spec).await }
            });
            if let Ok(health) = again.await {
                if health.state == HealthState::Ok {
                    locked(&host.restarts).remove(&id);
                }
            }
        });
    }

    async fn note(&self, running: &Running, note: Note) {
        let caps = &running.manifest.capabilities;
        match note.method.as_str() {
            method::RECEIVED => {
                if let Ok(received) = serde_json::from_value::<Received>(note.params) {
                    self.pass_on(running, received).await;
                }
            }
            // Not from one being stopped: a word it sent before it was
            // stopped, read after, may bring back what the record let go.
            method::HEALTH_CHANGED if !running.stopping.load(Ordering::Relaxed) => {
                if let Ok(health) = serde_json::from_value::<Health>(note.params) {
                    // Its own word for a 403 from the proxy is no better
                    // than its answer to `health` (`ask_health`): trouble is
                    // laid to a refusal the last ask counted or one since,
                    // never to one from before; keys, once excused, to none
                    // since ([`Lately`]).
                    let health = if health.state == HealthState::Ok {
                        health
                    } else {
                        let lately = *locked(&running.lately);
                        apply_proxy_refusals(&running.manifest, &running.spec, &running.proxy.refused(), lately, health)
                    };
                    self.set_health(running, false, |kept| Some(keep_known_tier(kept, health))).await;
                }
            }
            method::STATUS if running.version >= 2 => {
                if let Ok(status) = serde_json::from_value::<Status>(note.params) {
                    if !status.id.is_empty() {
                        self.book.status(&running.spec.id, status).await;
                    }
                }
            }
            method::MEMBERSHIP if running.version >= 2 => {
                if let Ok(mut membership) = serde_json::from_value::<Membership>(note.params) {
                    let declared = |target: &Target| caps.addresses.iter().any(|kind| kind.kind == target.kind);
                    if membership.conversation.kind != ConversationKind::Group
                        || !caps.conversation_kinds().contains(&ConversationKind::Group)
                        || membership.conversation.key.as_deref().is_none_or(|key| key.trim().is_empty())
                    {
                        return;
                    }
                    membership.participants.retain(declared);
                    membership.conversation.participants.retain(declared);
                    self.book.membership(&running.spec.id, membership).await;
                }
            }
            method::TYPING if running.version >= 2 && caps.emits.contains(&Signal::Typing) => {
                if let Ok(typing) = serde_json::from_value::<Typing>(note.params) {
                    if caps.addresses.iter().any(|kind| kind.kind == typing.from.kind) {
                        self.book.typing(&running.spec.id, typing).await;
                    }
                }
            }
            _ => {}
        }
    }

    /// A message in, checked against what the plugin declared, passed on
    /// once.
    async fn pass_on(&self, running: &Running, received: Received) {
        let Some(received) = admit(&running.manifest, running.version, received) else { return };
        if let Some(id) = received.id.as_deref().filter(|id| !id.is_empty()) {
            let mut seen = locked(&running.seen);
            if seen.iter().any(|known| known == id) {
                return;
            }
            seen.push_back(id.to_owned());
            while seen.len() > SEEN_MOST {
                seen.pop_front();
            }
        }
        let _ = self.book.received(&running.spec.id, received).await;
    }

    /// Keeps how a plugin is, and passes it on when it changed, or when it
    /// was asked (`checked`): every check is news to the record, which
    /// keeps when it was last checked. With it goes how long until the
    /// next ask, when one is due.
    ///
    /// `made` is given the health kept until now and makes the new one of
    /// it (none: it stays), with nothing kept in between; it must not lock
    /// `running.health` itself.
    async fn set_health(&self, running: &Running, checked: bool, made: impl FnOnce(Option<&Health>) -> Option<Health>) {
        let _telling = running.telling.lock().await;
        // Stopped while it waited its turn: no news of it any more.
        if running.stopping.load(Ordering::Relaxed) {
            return;
        }
        let (health, changed) = {
            let mut kept = locked(&running.health);
            let Some(health) = made(kept.as_ref()) else { return };
            let changed = kept.as_ref() != Some(&health);
            *kept = Some(health.clone());
            (health, changed)
        };
        if changed || checked {
            let next = locked(&running.next_check).map(|at| at.saturating_duration_since(Instant::now()));
            self.book.health(&running.spec.id, health, next).await;
        }
    }

    async fn ask_health(&self, running: &Running) -> Health {
        let answered = running.refused_by_ask.load(Ordering::Relaxed);
        // As it first says how it is, `configure`'s refusals count too.
        let before = if locked(&running.health).is_none() { 0 } else { running.proxy.refusals() };
        let health = match running.process.call(method::HEALTH, json!({}), self.options.call_wait).await {
            Ok(value) => serde_json::from_value::<Health>(value).unwrap_or_else(|err| Health::failing(format!("its health is not one: {err}"))),
            Err(err) => Health::failing(format!("it did not say how it is: {err}")),
        };
        // The proxy keeps what it refused as long as the plugin runs: a file
        // refused last week is no reason for keys refused now, so trouble is
        // laid to a refusal only when one came during this ask. Keys refused
        // may be an answer from memory, of a 403 read since the last ask: so
        // for them one since that ask ended counts too, and none it counted.
        // One that works now was not stopped by what came before. And only
        // once until it works again: a host it tries between every two asks
        // (telemetry, a CDN) would else hide keys truly refused for good.
        let works = works(&health);
        let excused = !works && running.keys_excused.load(Ordering::Relaxed);
        let during = Lately { asked: before, keys: before };
        let lately = if works || excused { during } else { Lately { keys: answered.min(before), ..during } };
        running.refused_by_ask.store(running.proxy.refusals(), Ordering::Relaxed);
        let refused = running.proxy.refused();
        // What it says unasked until the next ask is held to that too: its
        // keys read as this ask read them, whatever is refused meanwhile.
        let spent = excused && !refused.iter().any(|one| one.last > before);
        *locked(&running.lately) = if spent { Lately { keys: u64::MAX, ..lately } } else { lately };
        let read = |lately: Lately, health: Health| apply_proxy_refusals(&running.manifest, &running.spec, &refused, lately, health);
        let as_during = (lately != during).then(|| read(during, health.clone()));
        let health = read(lately, health);
        running.keys_excused.store(excused || as_during.is_some_and(|other| other != health), Ordering::Relaxed);
        // Stopped or gone while it was asked: what it said of going away is
        // no news (the watch says it stopped), and nothing more is due.
        if running.stopping.load(Ordering::Relaxed) || running.process.is_gone() {
            *locked(&running.next_check) = None;
            return health;
        }
        // The next ask is counted from this one, whoever asked; one too far
        // off to count is never.
        *locked(&running.next_check) = self.options.check_every.and_then(|every| Instant::now().checked_add(every));
        self.set_health(running, true, |_| Some(health.clone())).await;
        health
    }

    fn get(&self, channel: &str) -> Result<Arc<Running>, RpcError> {
        locked(&self.running).get(channel).cloned().ok_or_else(|| not_running(channel))
    }

    /// Where a `self_only` channel may write: the member's address, else
    /// the channel's own line.
    fn own_line(&self, running: &Running) -> Option<Target> {
        locked(&self.members).get(&running.spec.id).cloned().or_else(|| running.spec.own_address.clone())
    }

    /// Sets (or with none, forgets) the member's address on a running
    /// channel: a `self_only` channel then writes there, at once, without
    /// its plugin started again. Checked against its manifest: one of its
    /// address kinds, of its form, never a group's.
    pub fn set_member_address(&self, channel: &str, address: Option<Target>) -> Result<(), RpcError> {
        let Some(address) = address else {
            locked(&self.members).remove(channel);
            return Ok(());
        };
        let running = self.get(channel)?;
        member_ok(&running.manifest, &address)?;
        // Only while the same plugin still runs: one stopped meanwhile
        // keeps nothing.
        let mut members = locked(&self.members);
        if !self.still(channel, &running) {
            return Err(not_running(channel));
        }
        members.insert(channel.to_owned(), address);
        Ok(())
    }

    /// Whether `running` is still the channel's plugin.
    fn still(&self, channel: &str, running: &Arc<Running>) -> bool {
        locked(&self.running).get(channel).is_some_and(|now| Arc::ptr_eq(now, running))
    }

    /// The member's address a channel was taught, if any.
    pub fn member_address(&self, channel: &str) -> Option<Target> {
        locked(&self.members).get(channel).cloned()
    }

    /// Asks a channel's plugin how it is now.
    pub async fn health(&self, channel: &str) -> Result<Health, RpcError> {
        let running = self.get(channel)?;
        Ok(self.ask_health(&running).await)
    }

    /// The health last known, without asking.
    pub fn last_health(&self, channel: &str) -> Option<Health> {
        locked(&self.running).get(channel).and_then(|running| locked(&running.health).clone())
    }

    /// Sends, once the host has checked it against what the plugin
    /// declared and the channel's audience and limits. The provider's id.
    pub async fn send(&self, channel: &str, send: Send) -> Result<String, RpcError> {
        self.send_full(channel, send).await.map(|sent| sent.id)
    }

    /// Sends as [`Host::send`] does, and says whether the provider surely
    /// took it (spec 2: `accepted` or `uncertain`).
    pub async fn send_full(&self, channel: &str, send: Send) -> Result<Sent, RpcError> {
        self.send_timed(channel, send).await.map(|(sent, _)| sent)
    }

    /// Sends as [`Host::send_full`] does, with the plugin's own account of
    /// where the send's time went (`timing` in its answer, in ms by phase)
    /// when it gives one.
    pub async fn send_timed(&self, channel: &str, send: Send) -> Result<(Sent, Option<Value>), RpcError> {
        self.send_within(channel, send, None).await
    }

    /// A send, given up after `limit` when one is given, else after the
    /// call's own wait.
    async fn send_within(&self, channel: &str, send: Send, limit: Option<Duration>) -> Result<(Sent, Option<Value>), RpcError> {
        let running = self.get(channel)?;
        let mut send = prepared(&running.manifest, running.version, self.own_line(&running).as_ref(), send)?;
        let counted = send.parts.iter().any(|part| !matches!(part.kind, PartKind::Typing | PartKind::ReadReceipt));
        if counted {
            paced(&running).await?;
        }
        let wait = limit.unwrap_or(self.options.call_wait + media_wait(&send));
        // Its files, as copies it may read: gone again once it answered.
        let mut handed = Vec::new();
        for path in send.parts.iter_mut().filter_map(|part| part.path.as_mut()) {
            handed.push(hand_out(&running, path).await?);
        }
        let params = serde_json::to_value(&send).map_err(|err| RpcError::new(-32603, err.to_string()))?;
        let answer = running.process.call(method::SEND, params, wait).await;
        // A typing given up at its own short wait is no sign the plugin is
        // unwell; any other failure has it asked how it is at once.
        let answer = if limit.is_some() { answer? } else { answer.inspect_err(|_| ask_soon(&running))? };
        let timing = answer.get("timing").filter(|timing| timing.is_object()).cloned();
        let sent = serde_json::from_value::<Sent>(answer.clone()).unwrap_or_else(|_| Sent { id: answer.get("id").and_then(Value::as_str).unwrap_or_default().to_owned(), state: Default::default() });
        Ok((sent, timing))
    }

    /// A reply on a channel in a style: the messages shaped as the style
    /// allows ([`crate::style::shape`]) and sent in order, with a pause
    /// before each after the first, and typing shown in it when the plugin
    /// sends typing. The words go as text where the plugin sends text, else
    /// as speech; a voice only where it lists voices. The provider's ids.
    pub async fn reply(&self, channel: &str, to: Target, messages: &[String], style: &crate::style::Style, voice: Option<String>) -> Result<Vec<String>, RpcError> {
        self.reply_counted(channel, to, messages, style, voice).await.map_err(|failed| failed.error)
    }

    /// A reply as [`Host::reply`] sends it, and when it fails, how far it
    /// got: the ids of the messages that went out and the ones that did
    /// not, so only those are sent again.
    pub async fn reply_counted(&self, channel: &str, to: Target, messages: &[String], style: &crate::style::Style, voice: Option<String>) -> Result<Vec<String>, ReplyFailed> {
        self.reply_full(channel, Reply { voice, ..Reply::new(to, messages, style) }).await
    }

    /// A reply with all spec 2 says of it: the conversation it goes to,
    /// the message it answers, files after the words, and an idempotency
    /// key per message (`<key>:<n>`, files `<key>:f<n>`), so a reply sent
    /// again never lands twice. Typing is shown between messages only
    /// where it works in that conversation and transport. The providers'
    /// ids, the files' last.
    pub async fn reply_full(&self, channel: &str, reply: Reply<'_>) -> Result<Vec<String>, ReplyFailed> {
        let Reply { to, conversation, messages, files, style, voice, reply_to, key, transport, buttons, at_the_wire: wire } = reply;
        let none = |error: RpcError| ReplyFailed::new(Vec::new(), messages.to_vec(), error);
        let running = self.get(channel).map_err(none)?;
        let talk = conversation.as_ref().map_or(ConversationKind::Direct, |conversation| conversation.kind);
        for file in &files {
            allowed_file(&running.manifest, transport, file).map_err(none)?;
        }
        crate::style::check(&running.manifest, style).map_err(|why| none(RpcError::refused(why)))?;
        let shaped = crate::style::shape(&running.manifest, style, messages);
        if shaped.is_empty() && files.is_empty() {
            return Err(none(RpcError::refused("a reply with nothing in it")));
        }
        let Some(kind) = crate::style::words_part(&running.manifest) else {
            return Err(none(RpcError::refused(format!("{} sends neither text nor speech", running.manifest.name))));
        };
        let voice = if running.manifest.capabilities.voices { voice } else { None };
        let caps = &running.manifest.capabilities;
        // Cleared for the rest of the reply once a typing fails or is given
        // up: a provider whose typing stalls costs a reply one wait, never
        // one between every message.
        let mut typing = caps.send.contains(&PartKind::Typing) && caps.has(talk, Feature::Typing) && transport != Some(Transport::Basic);
        // Checked before anything goes: never half a reply sent, then its
        // buttons refused.
        allowed_buttons(&running.manifest, talk, &buttons).map_err(none)?;
        let last = shaped.len() + files.len() - 1;
        let one = |parts: Vec<Part>, voice: Option<String>, reply_to: Option<String>, key: Option<String>, at: Option<usize>| Send {
            to: to.clone(),
            parts,
            voice,
            conversation: conversation.clone(),
            reply_to,
            idempotency_key: key,
            buttons: if at == Some(last) { buttons.clone() } else { Vec::new() },
        };
        let mut ids = Vec::new();
        let mut timing = ReplyTiming::new(shaped.len() + files.len(), key.as_deref());
        let mut paused = Duration::ZERO;
        for (n, text) in shaped.iter().enumerate() {
            if n > 0 {
                // The pause before the next message, typing shown in it:
                // the two at once, so typing costs nothing beside the
                // pause. A typing answered within `typing_wait` has landed
                // before the message goes; one slower is given up there and
                // the message goes without waiting for it (the provider may
                // still show it a moment after). With no pause left in the
                // reply's total, no typing either: the message goes at once.
                let most = self.options.pace_most.max(self.options.pace_least);
                let pause = self.options.pace_per_char.saturating_mul(text.chars().count() as u32).clamp(self.options.pace_least, most).min(self.options.pace_total.saturating_sub(paused));
                let began = Instant::now();
                let typed = async {
                    if typing && !pause.is_zero() {
                        let began = Instant::now();
                        let shown = self.send_within(channel, one(vec![Part::of(PartKind::Typing)], None, None, None, None), Some(self.options.typing_wait)).await.is_ok();
                        (began.elapsed(), shown)
                    } else {
                        (Duration::ZERO, true)
                    }
                };
                let ((typed, shown), ()) = tokio::join!(typed, tokio::time::sleep(pause));
                typing &= shown;
                // The gap as it was, a slow typing's wait too, counts
                // against the reply's total.
                let gap = began.elapsed();
                paused += gap;
                timing.typing += typed;
                timing.pace += gap;
            }
            let part = Part { text: Some(at_the_wire(text, &wire)), ..Part::of(kind) };
            // Only the first message answers the one it replies to.
            let threaded = if n == 0 { reply_to.clone() } else { None };
            // Uncertain: it stops there, and that one counts as not sent.
            let (error, outcome) = match timing.send(self.send_timed(channel, one(vec![part], voice.clone(), threaded, key.as_ref().map(|key| format!("{key}:{n}")), Some(n)))).await {
                Ok(Sent { id, state: SendState::Accepted }) => {
                    ids.push(id);
                    continue;
                }
                Ok(Sent { state: SendState::Uncertain, .. }) => (uncertain(n), "uncertain"),
                Err(error) => (off_the_wire(error, &wire), "failed"),
            };
            timing.log(channel, outcome);
            let mut unsent = shaped[n..].to_vec();
            unsent.extend(files.iter().map(file_words));
            return Err(ReplyFailed::new(ids, unsent, error));
        }
        for (n, file) in files.iter().enumerate() {
            let threaded = if shaped.is_empty() && n == 0 { reply_to.clone() } else { None };
            let (error, outcome) = match timing.send(self.send_timed(channel, one(vec![file.clone()], None, threaded, key.as_ref().map(|key| format!("{key}:f{n}")), Some(shaped.len() + n)))).await {
                Ok(Sent { id, state: SendState::Accepted }) => {
                    ids.push(id);
                    continue;
                }
                Ok(Sent { state: SendState::Uncertain, .. }) => (uncertain(shaped.len() + n), "uncertain"),
                Err(error) => (error, "failed"),
            };
            timing.log(channel, outcome);
            return Err(ReplyFailed::new(ids, files[n..].iter().map(file_words).collect(), error));
        }
        timing.log(channel, "accepted");
        Ok(ids)
    }

    /// Spec 2: a file a plugin named by `media_ref`, downloaded by the
    /// plugin through its own proxy into `dest` (a file the hub made), at
    /// most `max_bytes`. The hub never fetches a plugin's address itself.
    /// What is in `dest` is checked: never more than `max_bytes`.
    pub async fn fetch_media(&self, channel: &str, media_ref: &str, dest: &Path, max_bytes: u64) -> Result<Fetched, RpcError> {
        let running = self.get(channel)?;
        if running.version < 2 {
            return Err(RpcError::refused(format!("{} speaks protocol 1: its files come by address, which pill.dev never fetches itself", running.manifest.name)));
        }
        if media_ref.trim().is_empty() {
            return Err(RpcError::refused("a file with no reference"));
        }
        let max_bytes = running.manifest.capabilities.limits.media_bytes.map_or(max_bytes, |most| most.min(max_bytes));
        // Into a file of the exchange, then copied to `dest` once it is seen
        // to be one: the plugin never holds what the hub reads.
        let passed = {
            let (exchange, dest) = (running.exchange.clone(), dest.to_path_buf());
            tokio::task::spawn_blocking(move || exchange.take_in(&dest)).await.map_err(|err| RpcError::new(-32603, err.to_string()))?.map_err(|err| RpcError::new(-32603, err))?
        };
        let params = serde_json::to_value(FetchMedia { media_ref: media_ref.to_owned(), dest: passed.path.to_string_lossy().into_owned(), max_bytes })
            .map_err(|err| RpcError::new(-32603, err.to_string()))?;
        let wait = self.options.call_wait + bytes_wait(max_bytes);
        let answer = running.process.call(method::FETCH_MEDIA, params, wait).await?;
        let mut fetched: Fetched = serde_json::from_value(answer).map_err(|err| RpcError::new(-32603, format!("its answer is not one: {err}")))?;
        let to = dest.to_path_buf();
        let taken = tokio::task::spawn_blocking(move || crate::confine::taken(&passed.path, &to, max_bytes)).await.map_err(|err| RpcError::new(-32603, err.to_string()))?;
        fetched.size = match taken {
            Ok(size) => size,
            Err(why) => {
                let _ = std::fs::remove_file(dest);
                return Err(match why {
                    NotTaken::Refused(why) => RpcError::refused(why),
                    NotTaken::TooLarge => RpcError::refused(format!("the file is larger than {max_bytes} bytes")),
                    NotTaken::Failed(why) => RpcError::new(code::PROVIDER, format!("it fetched nothing: {why}")),
                });
            }
        };
        Ok(fetched)
    }

    /// Spec 2: asks a plugin that backfills for what came in since `since`
    /// (it missed webhooks while the hub was away). What it answers goes
    /// through the same checks and the same repeat filter as any
    /// `received`; how many were passed to the check.
    pub async fn backfill(&self, channel: &str, since: i64) -> Result<usize, RpcError> {
        let running = self.get(channel)?;
        if running.version < 2 || !running.manifest.capabilities.backfill {
            return Err(RpcError::refused(format!("{} does not backfill", running.manifest.name)));
        }
        let params = serde_json::to_value(Backfill { since }).map_err(|err| RpcError::new(-32603, err.to_string()))?;
        let answer = running.process.call(method::BACKFILL, params, Duration::from_secs(120)).await?;
        let received: Vec<Received> = serde_json::from_value(answer.get("received").cloned().unwrap_or_else(|| json!([]))).unwrap_or_default();
        let count = received.len();
        let mut received = received;
        received.sort_by_key(|one| one.at);
        for one in received {
            self.pass_on(&running, one).await;
        }
        Ok(count)
    }

    /// A running channel's manifest.
    pub fn manifest(&self, channel: &str) -> Option<Manifest> {
        locked(&self.running).get(channel).map(|running| running.manifest.clone())
    }

    /// The protocol version a running channel's plugin speaks.
    pub fn version(&self, channel: &str) -> Option<u32> {
        locked(&self.running).get(channel).map(|running| running.version)
    }

    pub async fn list_voices(&self, channel: &str) -> Result<Vec<Voice>, RpcError> {
        let running = self.get(channel)?;
        if !running.manifest.capabilities.voices {
            return Err(RpcError::refused(format!("{} has no voices", running.manifest.name)));
        }
        let answer = running.process.call(method::LIST_VOICES, json!({}), self.options.call_wait).await?;
        serde_json::from_value(answer.get("voices").cloned().unwrap_or(Value::Null)).map_err(|err| RpcError::new(-32603, format!("its voices are not a list of voices: {err}")))
    }

    /// Whether an address can be reached on a channel. One of a kind the
    /// plugin does not use, or that is not one, is not asked about.
    pub async fn resolve(&self, channel: &str, address: Target) -> Result<Resolved, RpcError> {
        let running = self.get(channel)?;
        if let Err(why) = running.manifest.address_ok(address.kind, &address.address) {
            return Ok(Resolved { reachable: false, reason: Some(why) });
        }
        if running.manifest.capabilities.reaches() == Audience::SelfOnly {
            if let Err(why) = reaches(&running.manifest, self.own_line(&running).as_ref(), &address) {
                return Ok(Resolved { reachable: false, reason: Some(why.message) });
            }
        }
        let answer = running.process.call(method::RESOLVE, json!({ "address": address }), self.options.call_wait).await?;
        serde_json::from_value(answer).map_err(|err| RpcError::new(-32603, format!("its answer is not one: {err}")))
    }

    pub async fn pair_start(&self, channel: &str) -> Result<Pairing, RpcError> {
        let running = self.get(channel)?;
        let answer = running.process.call(method::PAIR_START, json!({}), self.options.call_wait).await?;
        let mut pairing: Pairing = serde_json::from_value(answer.get("show").cloned().unwrap_or(Value::Null)).map_err(|err| RpcError::new(-32603, format!("nothing to show: {err}")))?;
        // Shown to the member: kept short and on one line, and a blank one
        // is none.
        pairing.code = pairing.code.map(|code| one_line(&code, PAIRING_CODE_MOST)).filter(|code| !code.trim().is_empty());
        pairing.to = pairing.to.map(|to| one_line(&to, PAIRING_TO_MOST)).filter(|to| pairing_to_ok(to));
        Ok(pairing)
    }

    /// Waits for the member to finish pairing. What the plugin found out
    /// is checked against its manifest, and only given back: the caller
    /// keeps it first (the hub, in its record), then teaches a member
    /// address it found with [`Host::set_member_address`].
    pub async fn pair_finish(&self, channel: &str) -> Result<Paired, RpcError> {
        let running = self.get(channel)?;
        let answer = running.process.call(method::PAIR_FINISH, json!({}), Duration::from_secs(300)).await?;
        paired_from(&running.manifest, answer)
    }

    /// Voids the pairing link given out, so it claims nothing, and wakes
    /// a `pair_finish` waiting on it (answered not paired). A plugin that
    /// does not know `pair_cancel` answers `-32601`, taken as done: its
    /// link runs out by itself, and a `pair_finish` already waiting on it
    /// stays parked until then. The hub gives a claim answered there to
    /// the channel's newer wait if one still waits, else drops it.
    pub async fn pair_cancel(&self, channel: &str) -> Result<(), RpcError> {
        let running = self.get(channel)?;
        match running.process.call(method::PAIR_CANCEL, json!({}), self.options.call_wait).await {
            Err(err) if err.code == crate::protocol::code::NOT_SUPPORTED => Ok(()),
            done => done.map(|_| ()),
        }
    }

    /// Spec 2: a message sent out given new words (and new buttons, or
    /// none), where the conversation has `edit`. Checked as a send is.
    pub async fn edit(&self, channel: &str, edit: Edit) -> Result<(), RpcError> {
        let running = self.get(channel)?;
        if running.version < 2 {
            return Err(RpcError::refused(format!("{} speaks protocol 1, which edits nothing", running.manifest.name)));
        }
        allowed_edit(&running.manifest, self.own_line(&running).as_ref(), &edit)?;
        let edit = Edit { buttons: trimmed(edit.buttons), ..edit };
        // Paced as a send is: providers count edits as sends.
        paced(&running).await?;
        let params = serde_json::to_value(&edit).map_err(|err| RpcError::new(-32603, err.to_string()))?;
        running.process.call(method::EDIT, params, self.options.call_wait).await.inspect_err(|_| ask_soon(&running))?;
        Ok(())
    }

    /// Spec 2: a message sent out taken back, where the conversation has
    /// `delete`. Checked as a send is.
    pub async fn delete(&self, channel: &str, delete: Delete) -> Result<(), RpcError> {
        let running = self.get(channel)?;
        if running.version < 2 {
            return Err(RpcError::refused(format!("{} speaks protocol 1, which deletes nothing", running.manifest.name)));
        }
        allowed_delete(&running.manifest, self.own_line(&running).as_ref(), &delete)?;
        paced(&running).await?;
        let params = serde_json::to_value(&delete).map_err(|err| RpcError::new(-32603, err.to_string()))?;
        running.process.call(method::DELETE, params, self.options.call_wait).await.inspect_err(|_| ask_soon(&running))?;
        Ok(())
    }

    /// Spec 2: the latest location a contact shares with the line, where
    /// 1:1 conversations have `location_read`. Never in a group. Read
    /// only: not paced as a send. What the plugin answers is checked: a
    /// fix that is no real place is no fix.
    pub async fn location(&self, channel: &str, query: LocationQuery) -> Result<LocationResult, RpcError> {
        let running = self.get(channel)?;
        if running.version < 2 {
            return Err(RpcError::refused(format!("{} speaks protocol 1, which reads no locations", running.manifest.name)));
        }
        allowed_location_read(&running.manifest, self.own_line(&running).as_ref(), &query)?;
        let params = serde_json::to_value(&query).map_err(|err| RpcError::new(-32603, err.to_string()))?;
        let answer = running.process.call(method::LOCATION, params, self.options.call_wait).await.inspect_err(|_| ask_soon(&running))?;
        let result: LocationResult = serde_json::from_value(answer).map_err(|err| RpcError::new(code::PROVIDER, format!("{} answered a location it could not read: {err}", running.manifest.name)))?;
        Ok(checked_location(result))
    }

    /// Spec 2: ask a contact to share their location with the line, where
    /// 1:1 conversations have `location_request`. Never in a group. Paced
    /// as a send is: the provider sends the contact a request.
    pub async fn request_location(&self, channel: &str, request: LocationRequest) -> Result<LocationRequested, RpcError> {
        let running = self.get(channel)?;
        if running.version < 2 {
            return Err(RpcError::refused(format!("{} speaks protocol 1, which requests no locations", running.manifest.name)));
        }
        allowed_location_request(&running.manifest, self.own_line(&running).as_ref(), &request)?;
        paced(&running).await?;
        let params = serde_json::to_value(&request).map_err(|err| RpcError::new(-32603, err.to_string()))?;
        let answer = running.process.call(method::REQUEST_LOCATION, params, self.options.call_wait).await.inspect_err(|_| ask_soon(&running))?;
        // No answer is a request taken; an answer it cannot read, or one
        // that says it was not taken, is no request.
        let mut requested: LocationRequested = if answer.is_null() {
            LocationRequested { requested: true, id: None }
        } else {
            serde_json::from_value(answer).map_err(|err| RpcError::new(code::PROVIDER, format!("{} answered a location request it could not read: {err}", running.manifest.name)))?
        };
        if !requested.requested {
            return Err(RpcError::new(code::PROVIDER, format!("{} did not request the location", running.manifest.name)));
        }
        requested.id = requested.id.map(|id| id.trim().to_owned()).filter(|id| !id.is_empty());
        Ok(requested)
    }

    /// Whether a running channel's plugin sets the line's or bot's
    /// picture: spec 2, and its manifest says `profile_photo`.
    pub fn sets_profile_photo(&self, channel: &str) -> bool {
        locked(&self.running).get(channel).is_some_and(|running| running.version >= 2 && running.manifest.capabilities.profile_photo)
    }

    /// Spec 2, where the manifest says `profile_photo`: the picture the
    /// line or bot shows its contacts set from the file the host staged
    /// (`photo.path`), or with none cleared. Never paced as a send, and
    /// never counted against the channel's health: a refusal or a skip
    /// (a shared line, a plan without it) leaves it as it was, so it does
    /// not ask the plugin how it is sooner. A plugin that does not know
    /// the method is answered as a skip.
    pub async fn set_profile_photo(&self, channel: &str, photo: SetProfilePhoto) -> Result<ProfilePhotoResult, RpcError> {
        let running = self.get(channel)?;
        if running.version < 2 || !running.manifest.capabilities.profile_photo {
            return Err(RpcError::refused(format!("{} sets no profile photo", running.manifest.name)));
        }
        let mut photo = photo;
        let _handed = match photo.path.as_mut().filter(|path| !path.trim().is_empty()) {
            Some(path) => Some(hand_out(&running, path).await?),
            None => None,
        };
        let params = serde_json::to_value(&photo).map_err(|err| RpcError::new(-32603, err.to_string()))?;
        let answer = match running.process.call(method::SET_PROFILE_PHOTO, params, PROFILE_PHOTO_WAIT).await {
            Err(err) if err.code == code::NOT_SUPPORTED => return Ok(ProfilePhotoResult::skipped(format!("{} does not set profile photos", running.manifest.name))),
            answer => answer?,
        };
        if answer.is_null() {
            return Ok(ProfilePhotoResult::applied());
        }
        let mut result: ProfilePhotoResult =
            serde_json::from_value(answer).map_err(|err| RpcError::new(code::PROVIDER, format!("{} answered a profile photo it could not read: {err}", running.manifest.name)))?;
        result.skipped_reason = result.skipped_reason.map(|why| one_line(&why, 300)).filter(|why| !why.trim().is_empty());
        if result.applied {
            result.skipped_reason = None;
        }
        Ok(result)
    }

    /// A webhook for a channel: verified with its secret, then passed on.
    /// With no secret set where it is optional (the plugin backfills), it
    /// proves nothing: its body is never read, it only says something
    /// came, and the channel is asked what it missed.
    pub async fn webhook(&self, channel: &str, headers: Vec<(String, String)>, body: &[u8]) -> Result<WebhookAnswer, HookRefused> {
        let Ok(running) = self.get(channel) else {
            // The address is served before the channels have started, and a
            // plugin takes webhooks only once `configured` has it running.
            return Err(if self.book.takes_webhooks(channel).await { HookRefused::NotRunning } else { HookRefused::NoChannel });
        };
        if running.manifest.capabilities.inbound != Some(Inbound::Webhook) {
            return Err(HookRefused::NoChannel);
        }
        let Some(field) = running.manifest.webhook_secret() else { return Err(HookRefused::Unverified) };
        let Some(secret) = running.webhook_secret.as_deref().filter(|secret| !secret.is_empty()) else {
            if !field.required && running.manifest.capabilities.backfill && running.version >= 2 {
                self.poke(channel);
                return Ok(WebhookAnswer::default());
            }
            return Err(HookRefused::Unverified);
        };
        let Some(verify) = &field.verify else { return Err(HookRefused::Unverified) };
        if !crate::hooks::verified(verify, secret, &headers, body) {
            return Err(HookRefused::Unverified);
        }
        // Verified here: the proof (for `equals`, the secret itself) is the
        // host's to check and never goes on to the plugin.
        let headers: Vec<(String, String)> = headers.into_iter().filter(|(name, _)| !name.eq_ignore_ascii_case(&verify.header)).collect();
        let hook = Webhook { headers, body: crate::base64_encode(body) };
        let params = serde_json::to_value(&hook).map_err(|err| HookRefused::Failed(err.to_string()))?;
        match running.process.call(method::WEBHOOK, params, self.options.call_wait).await {
            Ok(answer) => Ok(serde_json::from_value(answer).unwrap_or_default()),
            Err(err) => Err(HookRefused::Failed(err.message)),
        }
    }

    /// A channel's backfill, started beside the caller and coalesced: one
    /// at a time, one more owed, at most one each [`POKE_GAP`].
    fn poke(&self, channel: &str) {
        if !self.pokes.poke(channel) {
            return;
        }
        let Some(host) = self.me.upgrade() else { return };
        let channel = channel.to_owned();
        tokio::spawn(async move {
            host.pokes.drain(&channel, POKE_GAP, || host.backfill_poked(&channel)).await;
        });
    }

    /// From where the book says the periodic backfill asks; a channel
    /// nothing came in on yet, from a minute before now.
    async fn backfill_poked(&self, channel: &str) {
        let since = match self.book.backfill_since(channel).await {
            Some(since) => since,
            None => now_ms().saturating_sub(60_000),
        };
        if let Err(err) = self.backfill(channel, since).await {
            eprintln!("pill-hub: channel {channel} did not backfill when poked: {err}");
        }
    }

    /// Stops a channel's plugin; it is not started again. Whether it
    /// ended by itself when asked, if it was running.
    pub async fn stop(&self, channel: &str) -> Option<bool> {
        locked(&self.restarts).remove(channel);
        let stopped = self.halt(channel).await;
        // After it is gone, so nothing sets it again meanwhile.
        locked(&self.members).remove(channel);
        stopped
    }

    async fn halt(&self, channel: &str) -> Option<bool> {
        let running = locked(&self.running).remove(channel)?;
        running.stopping.store(true, Ordering::Relaxed);
        Some(running.process.stop(Duration::from_secs(5)).await)
    }

    pub async fn stop_all(&self) {
        let ids: Vec<String> = locked(&self.running).keys().cloned().collect();
        for id in ids {
            self.stop(&id).await;
        }
    }

    pub fn running(&self) -> Vec<String> {
        let mut ids: Vec<String> = locked(&self.running).keys().cloned().collect();
        ids.sort();
        ids
    }

    /// The hosts a channel's plugin tried and was refused, each once; one
    /// refused for its port alone with that (`api.example.com:22`).
    pub fn refused(&self, channel: &str) -> Vec<String> {
        locked(&self.running).get(channel).map(|running| said_once(&running.proxy.refused())).unwrap_or_default()
    }

    /// The last lines of a channel's plugin's log.
    pub fn log(&self, channel: &str) -> Vec<String> {
        locked(&self.running).get(channel).map(|running| running.process.log()).unwrap_or_default()
    }

    /// The process of a running channel, for tests that end it.
    pub fn process(&self, channel: &str) -> Option<Arc<Process>> {
        locked(&self.running).get(channel).map(|running| running.process.clone())
    }

    /// How many times in a row a channel has been started again.
    pub fn restarts(&self, channel: &str) -> u32 {
        locked(&self.restarts).get(channel).copied().unwrap_or(0)
    }
}

/// Why [`Host::probe`] could not say how a channel would be.
#[derive(Debug)]
pub enum ProbeError {
    /// The package is not one this host runs.
    Manifest(String),
    /// Its program could not be found or started, or no throwaway folder
    /// could be made.
    Spawn(String),
    /// It refused the settings and secrets at `configure`.
    Configure(RpcError),
    /// It did not answer `health`, or its answer is not one.
    Health(RpcError),
    /// It answered nothing within [`PROBE_WAIT`].
    TimedOut,
    /// It does not say it can be checked before it is saved
    /// (`capabilities.check_only`): it is never started for a check.
    NotCheckable,
}

/// How long [`Host::probe`] waits, all told, for `configure` and `health`.
pub const PROBE_WAIT: Duration = Duration::from_secs(15);

/// How long a probed plugin is given to stop before it is ended.
const PROBE_STOP: Duration = Duration::from_secs(2);

/// A throwaway folder of a probe's own, removed whatever way the probe
/// ends: answered, refused, timed out, or dropped half way.
struct Scratch(PathBuf);

impl Scratch {
    /// One in the host's own folder, the hub's alone from its first moment.
    fn new(base: &Path) -> Result<Scratch, String> {
        crate::confine::private_folder(base, "probe").map(Scratch).map_err(|err| format!("no throwaway folder for the check: {err}"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A probed plugin's process, stopped and ended however the probe ends.
struct Probed(Arc<Process>);

impl Drop for Probed {
    fn drop(&mut self) {
        self.0.kill();
    }
}

impl Host {
    /// How a channel would be with these settings and secrets, before any
    /// of it is kept (`channel.check`): its plugin started on its own, in a
    /// throwaway folder, behind a proxy that lets it reach only what its
    /// member approved and with no webhook address, configured with
    /// `check_only` (it starts no poller or stream and writes no state),
    /// asked how it is, then stopped and ended. Nothing of the running
    /// channels is touched, the secrets are passed in memory only and never
    /// written or logged, and the folder is gone when this returns.
    pub async fn probe(&self, spec: ChannelSpec, raw_secrets: serde_json::Map<String, Value>) -> Result<Health, ProbeError> {
        let package = Package::open(&spec.package).map_err(ProbeError::Manifest)?;
        let manifest = package.manifest.clone();
        let wrong = manifest.check(Some(&package.dir));
        if !wrong.is_empty() {
            return Err(ProbeError::Manifest(format!("{} is not a sound plugin: {}", manifest.id, wrong.join("; "))));
        }
        if manifest.built_in && spec.source != Source::BuiltIn {
            return Err(ProbeError::Manifest(format!("{} says it is built in, and it was not shipped with pill.dev", manifest.id)));
        }
        // One that does not say it honours `check_only` would start its
        // poller or stream inside the check, on the keys a live channel may
        // be using: never started.
        if !manifest.capabilities.check_only {
            return Err(ProbeError::NotCheckable);
        }
        let program = self.program(&manifest, &package.dir, &spec.source).map_err(ProbeError::Spawn)?;
        let scratch = Scratch::new(&self.host_folder(&spec)).map_err(ProbeError::Spawn)?;
        std::fs::create_dir_all(scratch.0.join("tmp")).map_err(|err| ProbeError::Spawn(format!("the check's folder: {err}")))?;
        let (process, _notes, proxy) = crate::confine::start(Run {
            channel: &spec.id,
            program: &program,
            args: &manifest.run.args,
            package: &package.dir,
            data: &scratch.0,
            exchange: None,
            approved: &spec.approved,
            built_in: spec.source == Source::BuiltIn,
            kept: &self.kept(),
        })
        .await
        .map_err(ProbeError::Spawn)?;
        let probed = Probed(process);
        let configure = Configure {
            channel: spec.id.clone(),
            settings: spec.settings.clone(),
            secrets: raw_secrets,
            own_address: spec.own_address.clone(),
            webhook_url: None,
            data_dir: scratch.0.to_string_lossy().into_owned(),
            protocol: manifest.protocol().ok(),
            check_only: true,
        };
        // One deadline for `configure` and `health` together; past it, the
        // process is ended at once, never asked to stop.
        let answer = tokio::time::timeout(PROBE_WAIT, async {
            let params = serde_json::to_value(&configure).map_err(|err| ProbeError::Configure(RpcError::new(-32603, err.to_string())))?;
            drop(configure);
            probed.0.call(method::CONFIGURE, params, PROBE_WAIT).await.map_err(|err| if err.code == -32001 { ProbeError::TimedOut } else { ProbeError::Configure(err) })?;
            let said = probed.0.call(method::HEALTH, json!({}), PROBE_WAIT).await.map_err(|err| if err.code == -32001 { ProbeError::TimedOut } else { ProbeError::Health(err) })?;
            serde_json::from_value::<Health>(said).map_err(|err| ProbeError::Health(RpcError::new(-32603, format!("its health is not one: {err}"))))
        })
        .await
        .unwrap_or(Err(ProbeError::TimedOut));
        let refused = proxy.refused();
        // Refused a host, what it made of the 403 (`configure` failing on
        // it, or keys it takes as refused) is not what went wrong. One that
        // never answered is still said as that.
        let answer = match answer {
            Err(ProbeError::Configure(err) | ProbeError::Health(err)) if !refused.is_empty() => Ok(Health::failing(err.message)),
            answer => answer,
        };
        if !matches!(answer, Err(ProbeError::TimedOut)) {
            probed.0.stop(PROBE_STOP).await;
        }
        drop(probed);
        drop(proxy);
        drop(scratch);
        // All it was refused, it was refused in this check.
        Ok(apply_proxy_refusals(&manifest, &spec, &refused, Lately::default(), answer?))
    }
}

/// How long a used claim is remembered: as long as a pairing holds.
pub const CLAIM_HOLDS: Duration = crate::pairing::PAIR_TTL;

impl Host {
    /// Remembers what a channel's claim was shown as (the phrase, the
    /// `/start <token>` command, the link), once it was used: a message
    /// saying it again (a claim read again after a restart, a phrase texted
    /// twice) is dropped by [`Host::claim_used`] for [`CLAIM_HOLDS`].
    pub fn remember_claim(&self, channel: &str, shown: &[String]) {
        let now = Instant::now();
        let mut claims = locked(&self.claims);
        let kept = claims.entry(channel.to_owned()).or_default();
        kept.retain(|(_, at)| now.saturating_duration_since(*at) <= CLAIM_HOLDS);
        for words in shown {
            for token in claim_tokens(words) {
                if !kept.iter().any(|(kept, _)| kept == &token) {
                    kept.push((token, now));
                }
            }
        }
    }

    /// Whether a 1:1 message's words are a claim this channel used lately.
    pub fn claim_used(&self, channel: &str, words: &str) -> bool {
        let now = Instant::now();
        let mut claims = locked(&self.claims);
        let Some(kept) = claims.get_mut(channel) else { return false };
        kept.retain(|(_, at)| now.saturating_duration_since(*at) <= CLAIM_HOLDS);
        if kept.is_empty() {
            claims.remove(channel);
            return false;
        }
        let said = crate::pairing::normalized(words);
        // A bot's `/start@name <token>`: its token, word for word. Any other
        // message is a claim only when it says nothing else.
        let start: Vec<String> = if words.trim_start().starts_with("/start") { words.split_whitespace().skip(1).map(crate::pairing::normalized).collect() } else { Vec::new() };
        kept.iter().any(|(token, _)| &said == token || start.iter().any(|part| part == token && token.len() >= 12))
    }
}

/// What a claim shown as `words` is known by: the whole, normalized, and
/// for a `/start <token>` or a link's `start=<token>`, the token alone.
fn claim_tokens(words: &str) -> Vec<String> {
    let mut tokens = vec![crate::pairing::normalized(words)];
    if let Some(rest) = words.trim().strip_prefix("/start") {
        tokens.push(crate::pairing::normalized(rest));
    }
    if let Some((_, query)) = words.split_once("start=") {
        tokens.push(crate::pairing::normalized(query.split('&').next().unwrap_or_default()));
    }
    tokens.retain(|token| !token.is_empty());
    tokens.dedup();
    tokens
}

/// One reply, as [`Host::reply_full`] sends it.
pub struct Reply<'a> {
    pub to: Target,
    pub conversation: Option<ConversationRef>,
    pub messages: &'a [String],
    /// Files, after the words: parts with a `path` (or `data`), a `mime`
    /// and a `name`.
    pub files: Vec<Part>,
    pub style: &'a crate::style::Style,
    pub voice: Option<String>,
    /// The provider's id of the message it answers.
    pub reply_to: Option<String>,
    /// The base of each message's idempotency key.
    pub key: Option<String>,
    /// How the conversation travels now, where it is known.
    pub transport: Option<Transport>,
    /// Inline choice buttons, on the last message it goes out as (the
    /// last of its words, else its last file), where the conversation has
    /// `buttons`.
    pub buttons: Vec<Button>,
    /// Words put in place of others in each message as it is handed to the
    /// plugin ([`at_the_wire`]), and nowhere else: what is told unsent, and
    /// why, says the words given. For what only its recipient may read.
    pub at_the_wire: Vec<(String, String)>,
}

/// `text` with each of `put`'s first words written as its second.
pub fn at_the_wire(text: &str, put: &[(String, String)]) -> String {
    put.iter().fold(text.to_owned(), |text, (said, goes)| text.replace(said, goes))
}

/// [`at_the_wire`] undone in what a plugin says of a send it refused.
fn off_the_wire(mut error: RpcError, put: &[(String, String)]) -> RpcError {
    if !put.is_empty() {
        error.message = put.iter().fold(error.message, |text, (said, goes)| text.replace(goes, said));
        // Anything beside its words may quote the send too.
        error.data = None;
    }
    error
}

impl<'a> Reply<'a> {
    pub fn new(to: Target, messages: &'a [String], style: &'a crate::style::Style) -> Reply<'a> {
        Reply { to, conversation: None, messages, files: Vec::new(), style, voice: None, reply_to: None, key: None, transport: None, buttons: Vec::new(), at_the_wire: Vec::new() }
    }
}

/// A file that did not go, as the sender is told it.
fn file_words(file: &Part) -> String {
    format!("(file) {}", file.name.clone().or_else(|| file.path.clone()).unwrap_or_else(|| file.kind.as_str().to_owned()))
}

/// How much longer a call that moves this many bytes may take: a second a
/// MiB, at most ten minutes.
fn bytes_wait(bytes: u64) -> Duration {
    Duration::from_secs((bytes >> 20).min(600))
}

fn media_wait(send: &Send) -> Duration {
    let bytes: u64 = send
        .parts
        .iter()
        .map(|part| part.size.or_else(|| part.path.as_ref().and_then(|path| std::fs::metadata(path).ok()).map(|meta| meta.len())).unwrap_or(0))
        .sum();
    bytes_wait(bytes)
}

/// Whether a file may go on a channel: a kind it sends, within its
/// `media_bytes`, a type its `media_mimes` names, and over a `basic`
/// transport (SMS) only pictures and video.
pub fn allowed_file(manifest: &Manifest, transport: Option<Transport>, file: &Part) -> Result<(), RpcError> {
    let caps = &manifest.capabilities;
    if !matches!(file.kind, PartKind::Image | PartKind::File | PartKind::VoiceNote) {
        return Err(RpcError::refused(format!("{} is not a file", file.kind.as_str())));
    }
    if !caps.send.contains(&file.kind) {
        return Err(RpcError::refused(format!("{} does not send {}", manifest.name, file.kind.as_str())));
    }
    if file.path.is_none() && file.data.is_none() && file.url.is_none() {
        return Err(RpcError::refused("a file with nothing to send: no path and no data"));
    }
    let size = match (&file.path, file.size) {
        (Some(path), _) => {
            let meta = std::fs::symlink_metadata(path).map_err(|err| RpcError::refused(format!("{path}: {err}")))?;
            if !meta.file_type().is_file() {
                return Err(RpcError::refused(format!("{path} is not a plain file")));
            }
            Some(meta.len())
        }
        (None, size) => size.or_else(|| file.data.as_ref().map(|data| (data.len() as u64) * 3 / 4)),
    };
    if let (Some(size), Some(most)) = (size, caps.limits.media_bytes) {
        if size > most {
            return Err(RpcError::refused(format!("{} is {size} bytes, over {}'s {most}", file.name.as_deref().unwrap_or("the file"), manifest.name)));
        }
    }
    let mime = file.mime.as_deref().unwrap_or("application/octet-stream");
    if !caps.limits.takes_mime(mime) {
        return Err(RpcError::refused(format!("{} does not carry {mime} files", manifest.name)));
    }
    if transport == Some(Transport::Basic) && !(mime.starts_with("image/") || mime.starts_with("video/")) {
        return Err(RpcError::refused(format!("this conversation is on SMS now, which carries pictures and video only, not {mime}")));
    }
    Ok(())
}

/// A send as the plugin gets it: checked as [`allowed_send`] checks it,
/// and shaped for the version it speaks. Spec 1 gets none of spec 2's
/// fields; spec 2 gets `reply_to` only where threading works in that
/// conversation, and a group only where it carries groups.
pub fn prepared(manifest: &Manifest, version: u32, own: Option<&Target>, mut send: Send) -> Result<Send, RpcError> {
    allowed_send(manifest, own, &send)?;
    // Sent as checked: ids and labels trimmed.
    send.buttons = trimmed(std::mem::take(&mut send.buttons));
    let caps = &manifest.capabilities;
    if version < 2 {
        send.conversation = None;
        send.reply_to = None;
        send.idempotency_key = None;
        send.buttons.clear();
        for part in &mut send.parts {
            part.path = None;
            part.media_ref = None;
        }
        return Ok(send);
    }
    let kind = conversation_kind(&send.to, send.conversation.as_ref())?;
    carried(manifest, kind)?;
    for part in &send.parts {
        let feature = match part.kind {
            PartKind::Typing => Some(Feature::Typing),
            PartKind::ReadReceipt => Some(Feature::ReadReceipt),
            PartKind::Reaction => Some(Feature::Reaction),
            _ => None,
        };
        if let Some(feature) = feature.filter(|feature| !caps.has(kind, *feature)) {
            return Err(RpcError::refused(format!("{} does not do {} in {} conversations", manifest.name, feature.as_str(), kind.as_str())));
        }
        if matches!(part.kind, PartKind::Image | PartKind::File | PartKind::VoiceNote) && (part.path.is_some() || part.data.is_some()) {
            allowed_file(manifest, None, part)?;
        }
    }
    if !caps.has(kind, Feature::ReplyTo) {
        send.reply_to = None;
    }
    Ok(send)
}

/// A `received` as the host passes it on, or none: from an address kind it
/// uses, with only the parts it declared it receives, in a conversation it
/// carries. A spec-2 plugin names files by `media_ref` only: an address
/// it gives is dropped, so nothing it names is ever fetched by the host.
/// Only a message needs parts; a reaction, an edit or an unsend passes on
/// without (none of them starts a turn).
pub fn admit(manifest: &Manifest, version: u32, mut received: Received) -> Option<Received> {
    let declared = &manifest.capabilities;
    let known = |target: &Target| declared.addresses.iter().any(|kind| kind.kind == target.kind);
    if !known(&received.from) {
        return None;
    }
    // What it did not declare it receives is not passed on.
    received.parts.retain(|part| declared.receive.contains(&part.kind));
    if version >= 2 {
        for part in &mut received.parts {
            part.url = None;
            part.path = None;
            part.data = None;
        }
        received.parts.retain(|part| matches!(part.kind, PartKind::Text | PartKind::Speech | PartKind::Location | PartKind::Reaction | PartKind::Call) || part.media_ref.is_some());
    } else {
        // Spec 1 knows no conversations, events or transports.
        received.conversation = None;
        received.event = InboundEvent::Message;
        received.reply_to = None;
        received.transport = None;
        received.from_name = None;
        received.from_handle = None;
        for part in &mut received.parts {
            part.media_ref = None;
            part.path = None;
        }
    }
    // A location is a real place, or it is not passed on: finite, in
    // range, never the `0,0` shown before a fix; its accuracy finite and
    // never negative, or none.
    received.parts.retain_mut(|part| {
        if part.kind != PartKind::Location {
            return true;
        }
        part.accuracy = part.accuracy.filter(|accuracy| accuracy.is_finite() && *accuracy >= 0.0);
        part.at = part.at.filter(|at| *at > 0);
        matches!((part.lat, part.lon), (Some(lat), Some(lon)) if LocationFix::is_real(lat, lon))
    });
    if let Some(conversation) = &mut received.conversation {
        if !declared.conversation_kinds().contains(&conversation.kind) {
            return None;
        }
        if conversation.kind == ConversationKind::Group && conversation.key.as_deref().is_none_or(|key| key.trim().is_empty()) {
            return None;
        }
        conversation.participants.retain(known);
    }
    if received.event == InboundEvent::Message && received.parts.is_empty() {
        return None;
    }
    // A name is a hint, shown as data: kept short and on one line.
    received.from_name = received.from_name.map(|name| name.chars().filter(|c| !c.is_control()).take(200).collect::<String>()).filter(|name| !name.trim().is_empty());
    // A handle is one short word, or nothing.
    received.from_handle = received.from_handle.map(|handle| handle.trim().to_owned()).filter(|handle| (1..=64).contains(&handle.chars().count()) && !handle.chars().any(|c| c.is_control() || c.is_whitespace()));
    Some(received)
}

/// Whether a send is one the plugin declared and the channel allows: each
/// part a kind it sends, the address one it uses and of its form, the
/// audience it reaches (`own`: where a `self_only` channel may write), a
/// voice only where it has voices, the text within its length, and
/// buttons only where the conversation has them, within their limits.
pub fn allowed_send(manifest: &Manifest, own: Option<&Target>, send: &Send) -> Result<(), RpcError> {
    let caps = &manifest.capabilities;
    if send.parts.is_empty() {
        return Err(RpcError::refused("a message with nothing in it"));
    }
    for part in &send.parts {
        if !caps.send.contains(&part.kind) {
            return Err(RpcError::refused(format!("{} does not send {}", manifest.name, part.kind.as_str())));
        }
    }
    // A card goes alone, whole: its page and a bubble with a caption.
    if send.parts.iter().any(|part| part.kind == PartKind::Card) {
        if send.parts.len() > 1 {
            return Err(RpcError::refused("a card goes in a send of its own"));
        }
        let card = send.parts[0].card.as_ref().ok_or_else(|| RpcError::refused("a card part with no card"))?;
        card.sound().map_err(RpcError::refused)?;
    }
    manifest.address_ok(send.to.kind, &send.to.address).map_err(RpcError::refused)?;
    let kind = conversation_kind(&send.to, send.conversation.as_ref())?;
    reaches(manifest, own, &send.to)?;
    if send.voice.is_some() && !caps.voices {
        return Err(RpcError::refused(format!("{} has no voices", manifest.name)));
    }
    if let Some(most) = caps.limits.text_length {
        for part in send.parts.iter().filter(|part| matches!(part.kind, PartKind::Text | PartKind::Speech)) {
            within(manifest, most, part.text.as_deref().unwrap_or_default())?;
        }
    }
    if !send.buttons.is_empty() {
        if send.parts.iter().all(|part| matches!(part.kind, PartKind::Typing | PartKind::ReadReceipt | PartKind::Reaction)) {
            return Err(RpcError::refused("buttons go on a message, not on typing, a read receipt or a reaction"));
        }
        allowed_buttons(manifest, kind, &send.buttons)?;
    }
    Ok(())
}

/// The most buttons one message carries.
pub const BUTTONS_MOST: usize = 16;
/// The longest a button's id is, in bytes (Telegram's `callback_data`).
pub const BUTTON_ID_MOST: usize = 64;
/// The longest a button's label is, in characters.
pub const BUTTON_LABEL_MOST: usize = 64;

/// Whether buttons may go on a message in a kind of conversation: where it
/// has `buttons`, at most [`BUTTONS_MOST`], each with an id and a label
/// within their lengths and on one line (both as sent: trimmed), no id
/// twice and no label twice, case aside. A tap comes back as its label, so
/// each label names one button.
pub fn allowed_buttons(manifest: &Manifest, kind: ConversationKind, buttons: &[Button]) -> Result<(), RpcError> {
    if buttons.is_empty() {
        return Ok(());
    }
    if !manifest.capabilities.has(kind, Feature::Buttons) {
        return Err(RpcError::refused(format!("{} does not do buttons in {} conversations", manifest.name, kind.as_str())));
    }
    if buttons.len() > BUTTONS_MOST {
        return Err(RpcError::refused(format!("{} buttons is over the {BUTTONS_MOST} a message carries", buttons.len())));
    }
    let mut ids = BTreeSet::new();
    let mut labels = BTreeSet::new();
    for button in buttons {
        let (id, label) = (button.id.trim(), button.label.trim());
        if id.is_empty() {
            return Err(RpcError::refused("a button with no id"));
        }
        if id.len() > BUTTON_ID_MOST {
            return Err(RpcError::refused(format!("a button's id is over {BUTTON_ID_MOST} bytes")));
        }
        if id.chars().any(char::is_control) {
            return Err(RpcError::refused("a button's id has a control character in it"));
        }
        if label.is_empty() {
            return Err(RpcError::refused(format!("the button {id} has no label")));
        }
        if label.chars().count() > BUTTON_LABEL_MOST {
            return Err(RpcError::refused(format!("the button {id}'s label is over {BUTTON_LABEL_MOST} characters")));
        }
        if label.chars().any(char::is_control) {
            return Err(RpcError::refused(format!("the button {id}'s label has a control character in it")));
        }
        if !ids.insert(id) {
            return Err(RpcError::refused(format!("two buttons are {id}")));
        }
        if !labels.insert(label.to_lowercase()) {
            return Err(RpcError::refused(format!("two buttons say {label}")));
        }
    }
    Ok(())
}

/// Buttons as they are sent: ids and labels trimmed.
fn trimmed(buttons: Vec<Button>) -> Vec<Button> {
    buttons.into_iter().map(|button| Button { id: button.id.trim().to_owned(), label: button.label.trim().to_owned() }).collect()
}

/// Whether an edit is one the plugin declared and the channel allows: the
/// conversation has `edit`, the address is one it uses and its audience
/// reaches, it names the message, and its words and buttons are as a send's
/// would have to be.
pub fn allowed_edit(manifest: &Manifest, own: Option<&Target>, edit: &Edit) -> Result<(), RpcError> {
    let kind = conversation_kind(&edit.to, edit.conversation.as_ref())?;
    carried(manifest, kind)?;
    if !manifest.capabilities.has(kind, Feature::Edit) {
        return Err(RpcError::refused(format!("{} does not edit messages in {} conversations", manifest.name, kind.as_str())));
    }
    manifest.address_ok(edit.to.kind, &edit.to.address).map_err(RpcError::refused)?;
    reaches(manifest, own, &edit.to)?;
    if edit.id.trim().is_empty() {
        return Err(RpcError::refused("an edit that names no message"));
    }
    if edit.text.trim().is_empty() {
        return Err(RpcError::refused("an edit with no words"));
    }
    if let Some(most) = manifest.capabilities.limits.text_length {
        within(manifest, most, &edit.text)?;
    }
    allowed_buttons(manifest, kind, &edit.buttons)
}

/// Whether a delete is one the plugin declared and the channel allows: the
/// conversation has `delete`, the address is one it uses and its audience
/// reaches, and it names the message.
pub fn allowed_delete(manifest: &Manifest, own: Option<&Target>, delete: &Delete) -> Result<(), RpcError> {
    let kind = conversation_kind(&delete.to, delete.conversation.as_ref())?;
    carried(manifest, kind)?;
    if !manifest.capabilities.has(kind, Feature::Delete) {
        return Err(RpcError::refused(format!("{} does not delete messages in {} conversations", manifest.name, kind.as_str())));
    }
    manifest.address_ok(delete.to.kind, &delete.to.address).map_err(RpcError::refused)?;
    reaches(manifest, own, &delete.to)?;
    if delete.id.trim().is_empty() {
        return Err(RpcError::refused("a delete that names no message"));
    }
    Ok(())
}

/// Whether a location read is one the plugin declared and the channel
/// allows: a 1:1 conversation (never a group) that has `location_read`,
/// an address it uses and its audience reaches.
pub fn allowed_location_read(manifest: &Manifest, own: Option<&Target>, query: &LocationQuery) -> Result<(), RpcError> {
    allowed_location(manifest, own, &query.to, query.conversation.as_ref(), Feature::LocationRead)
}

/// Whether a location request is one the plugin declared and the channel
/// allows: a 1:1 conversation (never a group) that has
/// `location_request`, an address it uses and its audience reaches.
pub fn allowed_location_request(manifest: &Manifest, own: Option<&Target>, request: &LocationRequest) -> Result<(), RpcError> {
    allowed_location(manifest, own, &request.to, request.conversation.as_ref(), Feature::LocationRequest)
}

fn allowed_location(manifest: &Manifest, own: Option<&Target>, to: &Target, conversation: Option<&ConversationRef>, feature: Feature) -> Result<(), RpcError> {
    if to.kind == Address::GroupId || conversation.is_some_and(|conversation| conversation.kind == ConversationKind::Group) {
        return Err(RpcError::refused("location is only supported in 1:1 direct chats"));
    }
    let kind = conversation_kind(to, conversation)?;
    carried(manifest, kind)?;
    if !manifest.capabilities.has(ConversationKind::Direct, feature) {
        return Err(RpcError::refused(format!("{} does not do {} in direct conversations", manifest.name, feature.as_str())));
    }
    if to.address.trim().is_empty() {
        return Err(RpcError::refused("a location call that names no one"));
    }
    manifest.address_ok(to.kind, &to.address).map_err(RpcError::refused)?;
    reaches(manifest, own, to)
}

/// A location answer as the host passes it on: a fix only with
/// `shared_with_fix`, and only a real place (else `shared_no_fix_yet`);
/// its accuracy finite and never negative.
pub fn checked_location(result: LocationResult) -> LocationResult {
    match (result.state, result.location) {
        (LocationState::SharedWithFix, Some(fix)) if LocationFix::is_real(fix.latitude, fix.longitude) => LocationResult {
            state: LocationState::SharedWithFix,
            location: Some(LocationFix { accuracy: fix.accuracy.filter(|accuracy| accuracy.is_finite() && *accuracy >= 0.0), at: fix.at.filter(|at| *at > 0), ..fix }),
        },
        (LocationState::NotShared, _) => LocationResult { state: LocationState::NotShared, location: None },
        _ => LocationResult { state: LocationState::SharedNoFixYet, location: None },
    }
}

/// What `pair_finish` answered, as the host takes it: anything but an
/// object is not paired; an object is a [`Paired`]. Not paired, it found
/// nothing. Paired, its member address is one of the plugin's kinds and
/// forms and never a group's (else the answer is refused); an own address
/// that is not one of its kinds and forms is dropped (the host never
/// writes to it); its label is short and on one line.
pub fn paired_from(manifest: &Manifest, answer: Value) -> Result<Paired, RpcError> {
    if !answer.is_object() {
        return Ok(Paired::default());
    }
    let mut paired: Paired = serde_json::from_value(answer).map_err(|err| RpcError::new(-32603, format!("its answer is not one: {err}")))?;
    let reason = paired.reason.take().map(|reason| one_line(&reason, PAIRED_LABEL_MOST)).filter(|reason| !reason.trim().is_empty());
    paired.chat_url = paired.chat_url.take().filter(|url| check_setup_url(url).is_ok());
    if !paired.paired {
        // Not paired: only whether the link or code was voided, and why.
        return Ok(Paired { voided: paired.voided, reason: reason.filter(|_| paired.voided), chat_url: paired.chat_url, ..Paired::default() });
    }
    paired.voided = false;
    if let Some(member) = &paired.member_address {
        member_ok(manifest, member).map_err(|err| RpcError::new(-32603, format!("the member's address it found is not one: {}", err.message)))?;
    }
    paired.own_address = paired.own_address.filter(|own| manifest.address_ok(own.kind, &own.address).is_ok());
    paired.label = paired.label.map(|label| one_line(&label, PAIRED_LABEL_MOST)).filter(|label| !label.trim().is_empty());
    Ok(paired)
}

/// The longest a pairing's code is, in characters.
pub const PAIRING_CODE_MOST: usize = 200;
/// The longest a pairing's `to` is, in characters.
pub const PAIRING_TO_MOST: usize = 120;

/// Whether a pairing's `to` is an address a member sends to: a phone
/// number (`+` and digits), an `@username` or an email address.
pub fn pairing_to_ok(to: &str) -> bool {
    let to = to.trim();
    let phone = to.strip_prefix('+').is_some_and(|digits| (7..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()));
    let handle = to.strip_prefix('@').is_some_and(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
    let email = to.split_once('@').is_some_and(|(user, domain)| !user.is_empty() && domain.contains('.') && !to.chars().any(char::is_whitespace));
    phone || handle || email
}

/// The longest a paired member's label is, in characters.
pub const PAIRED_LABEL_MOST: usize = 200;

/// Words shown as data: no control characters, at most `most` characters.
fn one_line(words: &str, most: usize) -> String {
    words.chars().filter(|c| !c.is_control()).take(most).collect()
}

/// Whether an address may be the member's: one of the plugin's kinds and
/// of its form, and a person's, never a group's.
fn member_ok(manifest: &Manifest, member: &Target) -> Result<(), RpcError> {
    if member.kind == Address::GroupId {
        return Err(RpcError::refused("a member's address is a person's, never a group's"));
    }
    manifest.address_ok(member.kind, &member.address).map_err(RpcError::refused)
}

/// The kind of conversation something goes to: the one it names, else a
/// group when it goes to a group's key. A group's key named as a 1:1 is
/// refused: a group never gets what only a 1:1 has.
fn conversation_kind(to: &Target, conversation: Option<&ConversationRef>) -> Result<ConversationKind, RpcError> {
    match (to.kind, conversation.map(|conversation| conversation.kind)) {
        (Address::GroupId, Some(ConversationKind::Direct)) => Err(RpcError::refused("a group's address goes to a group conversation, never a 1:1")),
        (_, Some(kind)) => Ok(kind),
        (Address::GroupId, None) => Ok(ConversationKind::Group),
        (_, None) => Ok(ConversationKind::Direct),
    }
}

fn carried(manifest: &Manifest, kind: ConversationKind) -> Result<(), RpcError> {
    if manifest.capabilities.conversation_kinds().contains(&kind) {
        Ok(())
    } else {
        Err(RpcError::refused(format!("{} carries no {} conversations", manifest.name, kind.as_str())))
    }
}

/// Whether the channel's audience reaches an address: on a `self_only`
/// channel, only `own` (the member's address, else the channel's line); on
/// a `contacts` one, no group.
fn reaches(manifest: &Manifest, own: Option<&Target>, to: &Target) -> Result<(), RpcError> {
    match manifest.capabilities.reaches() {
        Audience::SelfOnly => match own {
            Some(own) if own == to => Ok(()),
            Some(_) => Err(RpcError::refused(format!("{} reaches only the member's own line", manifest.name))),
            None => Err(RpcError::refused(format!("{} has no member address yet: pair it or set its line", manifest.name))),
        },
        Audience::Contacts if to.kind == Address::GroupId => Err(RpcError::refused(format!("{} does not reach groups", manifest.name))),
        _ => Ok(()),
    }
}

/// Whether words are within a channel's text length.
fn within(manifest: &Manifest, most: u32, text: &str) -> Result<(), RpcError> {
    let length = text.chars().count();
    if length > most as usize {
        return Err(RpcError::refused(format!("{length} characters is over {}'s {most}", manifest.name)));
    }
    Ok(())
}

/// Where a reply's time went, logged once it ends: typing shown between
/// messages (`typing_ms`, beside the pauses), the pauses with it
/// (`pace_ms`), the sends' calls to the plugin (`send_ms`), and within them
/// what the plugin said its own time went to (its `timing`, summed by
/// phase: `lock_wait_ms`, `reconcile_ms`, `upload_ms`, `http_ms`). No
/// address and no words: a channel, the reply's key (the hub's send id, so
/// overlapping replies are told apart), counts and times only.
struct ReplyTiming {
    began: Instant,
    /// The reply's idempotency key, when it is plain enough to log.
    key: Option<String>,
    messages: usize,
    /// Sends tried, the one that failed too.
    tried: usize,
    typing: Duration,
    pace: Duration,
    send: Duration,
    plugin: std::collections::BTreeMap<String, u64>,
}

/// The most phases of a plugin's `timing` kept for the log.
const TIMING_PHASES_MOST: usize = 12;

impl ReplyTiming {
    fn new(messages: usize, key: Option<&str>) -> ReplyTiming {
        // An id as the hub makes them: anything else is left out.
        let key = key.filter(|key| !key.is_empty() && key.len() <= 80 && key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))).map(str::to_owned);
        ReplyTiming { began: Instant::now(), key, messages, tried: 0, typing: Duration::ZERO, pace: Duration::ZERO, send: Duration::ZERO, plugin: Default::default() }
    }

    /// One message's send, timed, and the plugin's account of it kept.
    async fn send(&mut self, sending: impl std::future::Future<Output = Result<(Sent, Option<Value>), RpcError>>) -> Result<Sent, RpcError> {
        let began = Instant::now();
        let answer = sending.await;
        self.send += began.elapsed();
        self.tried += 1;
        let (sent, timing) = answer?;
        self.add_plugin(timing.as_ref());
        Ok(sent)
    }

    /// A plugin's own `timing`, summed by phase. The plugin names the
    /// phases, so only plain names (`[a-z0-9_]`, at most 32) are kept, at
    /// most [`TIMING_PHASES_MOST`] of them, and the sums never wrap.
    fn add_plugin(&mut self, timing: Option<&Value>) {
        let plain = |phase: &str| (1..=32).contains(&phase.len()) && phase.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        for (phase, ms) in timing.and_then(Value::as_object).into_iter().flatten() {
            if phase == "total_ms" || !plain(phase) {
                continue;
            }
            if !self.plugin.contains_key(phase) && self.plugin.len() >= TIMING_PHASES_MOST {
                continue;
            }
            let sum = self.plugin.entry(phase.clone()).or_default();
            *sum = sum.saturating_add(ms.as_u64().unwrap_or(0));
        }
    }

    fn line(&self, channel: &str, outcome: &str) -> String {
        let key = self.key.as_ref().map(|key| format!(" key={key}")).unwrap_or_default();
        let plugin: String = self.plugin.iter().map(|(phase, ms)| format!(" plugin_{phase}={ms}")).collect();
        format!(
            "pill-hub: channel {channel} reply latency:{key} outcome={outcome} messages={} tried={} typing_ms={} pace_ms={} send_ms={}{plugin} total_ms={}",
            self.messages,
            self.tried,
            self.typing.as_millis(),
            self.pace.as_millis(),
            self.send.as_millis(),
            self.began.elapsed().as_millis()
        )
    }

    fn log(&self, channel: &str, outcome: &str) {
        eprintln!("{}", self.line(channel, outcome));
    }
}

/// What a call on a channel whose plugin is not running is told: it passes,
/// so never [`code::REFUSED`], which is for good.
fn not_running(channel: &str) -> RpcError {
    RpcError::new(code::NOT_RUNNING, format!("channel {channel} is not running"))
}

/// Waits for a channel's limits to allow one more message, sent or edited
/// or deleted: over `per_minute`, refused as [`code::RATE_LIMITED`] with
/// when to try again; `burst_per_second` is waited out.
async fn paced(running: &Running) -> Result<(), RpcError> {
    if let Some(most) = running.manifest.capabilities.limits.per_minute {
        let mut sent = locked(&running.sent);
        let minute_ago = Instant::now() - Duration::from_secs(60);
        while sent.front().is_some_and(|at| *at < minute_ago) {
            sent.pop_front();
        }
        if sent.len() >= most as usize {
            // Room again once the oldest of them is a minute old.
            let wait = sent.front().map_or(Duration::ZERO, |oldest| oldest.saturating_duration_since(minute_ago));
            let retry_after_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX).max(1);
            return Err(RpcError {
                data: Some(json!({ "retry_after_ms": retry_after_ms })),
                ..RpcError::new(code::RATE_LIMITED, format!("{} takes at most {most} messages a minute", running.manifest.name))
            });
        }
        sent.push_back(Instant::now());
    }
    if let Some(most) = running.manifest.capabilities.limits.burst_per_second.filter(|most| *most > 0) {
        // A burst waits for its second rather than failing: replies of
        // several messages go in order.
        let mut burst = running.burst.lock().await;
        loop {
            let second_ago = Instant::now() - Duration::from_secs(1);
            while burst.front().is_some_and(|at| *at < second_ago) {
                burst.pop_front();
            }
            if burst.len() < most as usize {
                break;
            }
            let free_at = burst.front().copied().unwrap_or_else(Instant::now) + Duration::from_secs(1);
            tokio::time::sleep_until(free_at.into()).await;
        }
        burst.push_back(Instant::now());
    }
    Ok(())
}

/// `path`, a file of the hub's, made a copy `running` may read.
async fn hand_out(running: &Running, path: &mut String) -> Result<crate::confine::Passed, RpcError> {
    let (exchange, from) = (running.exchange.clone(), PathBuf::from(path.as_str()));
    let passed = tokio::task::spawn_blocking(move || exchange.hand_out(&from)).await.map_err(|err| RpcError::new(-32603, err.to_string()))?.map_err(RpcError::refused)?;
    *path = passed.path.to_string_lossy().into_owned();
    Ok(passed)
}

/// What a channel's start reads of the disk, before anything runs.
struct Prepared {
    package_dir: PathBuf,
    manifest: Manifest,
    program: PathBuf,
}

/// A channel's package opened and checked, its program found and its
/// folder made: the disk alone, run off the runtime's workers.
fn prepare(spec: &ChannelSpec, built_in_programs: &[PathBuf]) -> Result<Prepared, String> {
    let package = Package::open(&spec.package)?;
    let manifest = package.manifest.clone();
    let wrong = manifest.check(Some(&package.dir));
    if !wrong.is_empty() {
        return Err(format!("{} is not a sound plugin: {}", manifest.id, wrong.join("; ")));
    }
    if manifest.built_in && spec.source != Source::BuiltIn {
        return Err(format!("{} says it is built in, and it was not shipped with pill.dev", manifest.id));
    }
    let program = program_of(built_in_programs, &manifest, &package.dir, &spec.source)?;
    std::fs::create_dir_all(spec.data_dir.join("tmp")).map_err(|err| format!("{}: {err}", spec.data_dir.display()))?;
    Ok(Prepared { package_dir: package.dir, manifest, program })
}

/// Where a plugin's program is: in its package, else (built in) in one of
/// `built_in_programs`, else on the `PATH`.
fn program_of(built_in_programs: &[PathBuf], manifest: &Manifest, dir: &Path, source: &Source) -> Result<PathBuf, String> {
    program_in(built_in_programs, manifest, dir, source, &std::env::var_os("PATH").unwrap_or_default())
}

/// [`program_of`], with `path` for the `PATH`: its absolute folders alone, as
/// any other would be looked up from the folder this process runs in.
fn program_in(built_in_programs: &[PathBuf], manifest: &Manifest, dir: &Path, source: &Source, path: &std::ffi::OsStr) -> Result<PathBuf, String> {
    let command = manifest.run.command.trim();
    if command.contains('/') {
        let path = dir.join(command);
        let path = path.canonicalize().map_err(|err| format!("{}: {err}", path.display()))?;
        let root = dir.canonicalize().map_err(|err| err.to_string())?;
        if !path.starts_with(&root) {
            return Err(format!("{command} is outside the package"));
        }
        return Ok(path);
    }
    let mut places: Vec<PathBuf> = Vec::new();
    if *source == Source::BuiltIn {
        places.extend(built_in_programs.iter().cloned());
    }
    places.extend(std::env::split_paths(path).filter(|dir| dir.is_absolute()));
    places.into_iter().map(|place| place.join(command)).find(|path| path.is_file()).ok_or_else(|| format!("{command} is not on this machine"))
}

/// After a failed send, edit or delete: the plugin is asked how it is at
/// once, not at its next turn.
fn ask_soon(running: &Running) {
    let mut next = locked(&running.next_check);
    if next.is_some() {
        *next = Some(Instant::now());
    }
}

/// What a plugin says of itself unasked, with the plan it was last known
/// to be on kept when it says none or one not made out yet: a word it sent
/// before it was first asked (a stream that failed while it started) is
/// read after the answer that made the plan out, and is no news of the
/// plan. Signed out, it says what it says: the old plan may be another
/// account's.
fn keep_known_tier(kept: Option<&Health>, mut health: Health) -> Health {
    if health.state != HealthState::NeedsSetup && health.tier.as_ref().is_none_or(PluginTier::is_unknown) {
        if let Some(known) = kept.and_then(|kept| kept.tier.as_ref()).filter(|tier| !tier.is_unknown()) {
            health.tier = Some(known.clone());
        }
    }
    health
}

/// From which of the proxy's refusals on ([`Refusal::last`]) one counts as
/// lately: those numbered above. All of them, by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Lately {
    /// Since the last ask began.
    asked: u64,
    /// For keys said to be refused, which is what most plugins make of the
    /// proxy's 403, and may say again from memory: since the ask before that
    /// one ended, unless the plugin worked at the last or an ask has read
    /// them so already since it did ([`Running::keys_excused`]). Then what it
    /// says unasked after an ask that saw no refusal counts none (`u64::MAX`).
    keys: u64,
}

impl Lately {
    /// Where it counts from for a plugin that says `health`.
    fn from(self, health: &Health) -> u64 {
        if keys_refused(health) { self.keys } else { self.asked }
    }
}

/// What a plugin the proxy refused hosts says of itself, read with that. An
/// address the member set that it may not reach is the trouble, whatever the
/// plugin made of the 403 (most say the provider refused the keys, which it
/// never saw). Else a working plugin is degraded; one in trouble stays as it
/// said, unless a host was refused `lately`: then that is what failed, and
/// its own words go to `detail`. One that is `degraded` by a kind of its own
/// still works in part, and stays so: where a refused host may be behind that
/// kind (`unreachable`, `provider_error`) the host is named after its own
/// words, which may tell of an outage no refusal made; else (`rate_limited`)
/// it says more.
fn apply_proxy_refusals(manifest: &Manifest, spec: &ChannelSpec, refused: &[Refusal], lately: Lately, health: Health) -> Health {
    let from = lately.from(&health);
    let refused = standing(refused, from);
    if refused.is_empty() {
        return health;
    }
    let working = works(&health);
    if let Some(blocked) = blocked_setting(manifest, spec, &refused, working) {
        return blocked;
    }
    let tried = tried_to_reach(&refused);
    if health.state == HealthState::Ok {
        return Health { state: HealthState::Degraded, reason: Some(tried), ..health };
    }
    let in_part = health.state == HealthState::Degraded && !keys_refused(&health);
    let counts = if in_part { matches!(health.error_kind.as_deref(), Some("unreachable" | "provider_error")) } else { refused.iter().any(|one| one.last > from) };
    if !counts {
        return health;
    }
    if in_part {
        return Health { reason: Some(said_after(health.reason.as_deref(), &tried)), ..health };
    }
    let said: Vec<String> = [health.reason, health.detail].into_iter().flatten().filter(|said| !said.trim().is_empty()).collect();
    Health {
        state: HealthState::Failing,
        reason: Some(tried),
        detail: (!said.is_empty()).then(|| said.join(" ")),
        error_kind: Some("plugin_failed".into()),
        retry_after_ms: None,
        invalid: Vec::new(),
        ..health
    }
}

/// What the watch makes of the hosts refused, over the health kept: none
/// where that says more. A plugin in trouble says more than that it was
/// refused a host, and an ask has read the refusal with its answer.
fn watched_refusals(manifest: &Manifest, spec: &ChannelSpec, refused: &[Refusal], lately: Lately, kept: Option<&Health>) -> Option<Health> {
    let refused = standing(refused, lately.asked);
    if refused.is_empty() {
        return None;
    }
    let working = kept.is_none_or(works);
    if let Some(blocked) = blocked_setting(manifest, spec, &refused, working) {
        return Some(blocked);
    }
    let said = tried_to_reach(&refused);
    let news = working && kept.and_then(|kept| kept.reason.as_ref()) != Some(&said);
    news.then(|| keep_known_tier(kept, Health::of(HealthState::Degraded, Some(said))))
}

/// The refusals that still say something of the plugin. What its permissions
/// refuse, they refuse as long as it runs; one that may pass (an approved
/// name leads elsewhere once the network is itself again, and the next tunnel
/// may name its own host) counts only while it is numbered above `from`.
fn standing(refused: &[Refusal], from: u64) -> Vec<Refusal> {
    refused.iter().filter(|one| !one.why.may_pass() || one.last > from).cloned().collect()
}

/// Whether a plugin works by its health, if with something to say of it
/// (two lines: pick one).
fn works(health: &Health) -> bool {
    health.state == HealthState::Ok || (health.state == HealthState::Degraded && health.error_kind.is_none())
}

fn keys_refused(health: &Health) -> bool {
    health.error_kind.as_deref() == Some("auth_failed")
}

/// The refusals as they are said, each once.
fn said_once<'a>(refused: impl IntoIterator<Item = &'a Refusal>) -> Vec<String> {
    let mut said: Vec<String> = Vec::new();
    for one in refused.into_iter().map(Refusal::to_string) {
        if !said.contains(&one) {
            said.push(one);
        }
    }
    said
}

/// What is said of the refusals, by what refused them: hosts (or ports) its
/// permissions do not name, approved hosts found at a private address, and
/// hosts named by the TLS of another's tunnel. Each has its own words for the
/// hosts it is given, and whether they are many; none, none.
fn said_by_cause(refused: &[Refusal], between: &str, [permissions, private, tls]: [fn(&str, bool) -> String; 3]) -> String {
    let said = |why: fn(Why) -> bool, words: fn(&str, bool) -> String| {
        let hosts = said_once(refused.iter().filter(|one| why(one.why)));
        (!hosts.is_empty()).then(|| words(&hosts.join(", "), hosts.len() > 1))
    };
    let causes = [said(|why| matches!(why, Why::Host | Why::Port(_)), permissions), said(|why| why == Why::Address, private), said(|why| why == Why::TlsName, tls)];
    causes.into_iter().flatten().collect::<Vec<_>>().join(between)
}

fn tried_to_reach(refused: &[Refusal]) -> String {
    said_by_cause(
        refused,
        "; ",
        [
            |hosts, _| format!("it tried to reach {hosts}, which it may not"),
            |hosts, many| format!("{hosts} resolved to {}, which Pill blocks for this plugin", if many { "private addresses" } else { "a private address" }),
            |hosts, _| format!("{hosts} went over a connection to another host, which Pill blocks for this plugin"),
        ],
    )
}

/// What a plugin says is wrong (`own`), then what it `tried`
/// ([`tried_to_reach`]) as a sentence that names it: after "Telegram did not
/// answer", "it" would be Telegram.
fn said_after(own: Option<&str>, tried: &str) -> String {
    let tried = tried.strip_prefix("it ").map_or_else(|| tried.to_owned(), |rest| format!("The plugin {rest}"));
    match own.map(str::trim).filter(|own| !own.is_empty()) {
        Some(own) if own.ends_with(['.', '!', '?', '…', '。', '！', '？']) => format!("{own} {tried}"),
        Some(own) => format!("{own}. {tried}"),
        None => tried,
    }
}

/// The health of a channel refused hosts, when an address among its settings
/// is one it may not reach, for its host or its port: `invalid_settings`,
/// naming those settings. While the plugin is `working`, only an address
/// that was itself refused: another it may not reach, it may never have
/// tried. One named in another host's tunnel ([`Why::TlsName`]) is approved,
/// and was not itself refused. Each sentence of its `reason` starts "Pill
/// blocks … for this plugin": by that the setup wizard knows the provider was
/// never asked (`HOST_NOT_ALLOWED` in the app's `setupWords.ts`).
fn blocked_setting(manifest: &Manifest, spec: &ChannelSpec, refused: &[Refusal], working: bool) -> Option<Health> {
    let tried: Vec<(String, Why)> = refused.iter().map(|one| (plain_host(&one.host), one.why)).collect();
    let set = |name: &str| spec.settings.get(name).filter(|value| value.as_str().is_some_and(|text| !text.trim().is_empty()));
    let invalid: Vec<String> = manifest
        .settings
        .iter()
        .filter(|setting| setting.kind == "url")
        .filter(|setting| {
            let address = set(&setting.name).or(setting.default.as_ref()).and_then(Value::as_str).and_then(address_of);
            address.is_some_and(|(host, port)| {
                let approved = spec.approved.allows_port(&host, port);
                let refused = tried.iter().any(|(tried, why)| {
                    *tried == host
                        && match why {
                            Why::Host | Why::Address => true,
                            Why::Port(other) => *other == port,
                            Why::TlsName => false,
                        }
                });
                refused || (!working && !approved)
            })
        })
        .map(|setting| setting.name.clone())
        .collect();
    (!invalid.is_empty()).then(|| Health {
        state: HealthState::NeedsSetup,
        error_kind: Some("invalid_settings".into()),
        reason: Some(said_by_cause(
            refused,
            " ",
            [
                |hosts, _| format!("Pill blocks {hosts} for this plugin."),
                |hosts, many| format!("Pill blocks {hosts} for this plugin while {}.", if many { "they resolve to private addresses" } else { "it resolves to a private address" }),
                |hosts, _| format!("Pill blocks {hosts} for this plugin over a connection to another host."),
            ],
        )),
        detail: Some(said_by_cause(
            refused,
            "; ",
            [
                |hosts, _| format!("Blocked by plugin permissions.network: {hosts}"),
                |hosts, _| format!("Private network address blocked: {hosts}"),
                |hosts, _| format!("TLS name of another host blocked: {hosts}"),
            ],
        )),
        invalid,
        ..Health::default()
    })
}

/// The host an address names, as [`plain_host`] gives it, and the port it is
/// reached at (its scheme's own when it names none): of
/// `https://someone@API.example.com:8443/v1`, `api.example.com` and 8443.
fn address_of(url: &str) -> Option<(String, u16)> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let authority = authority.rsplit_once('@').map_or(authority, |(_, after)| after);
    let (host, after) = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']')?,
        None => authority.split_at(authority.find(':').unwrap_or(authority.len())),
    };
    let own = if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("ws") { 80 } else { 443 };
    let port = after.strip_prefix(':').and_then(|port| port.parse().ok()).unwrap_or(own);
    Some((plain_host(host), port)).filter(|(host, _)| !host.is_empty())
}

/// A host as it is compared, however it is spelt: as a client's own URL
/// reading (WHATWG) sends it to the proxy. Lowercase, no trailing dot, a name
/// in ASCII (`xn--`), an address in its short form (`127.1` is `127.0.0.1`).
fn plain_host(host: &str) -> String {
    let host = host.trim_end_matches('.');
    if let Ok(v6) = host.parse::<std::net::Ipv6Addr>() {
        return v6.to_string();
    }
    url::Host::parse(host).map_or_else(|_| host.to_ascii_lowercase(), |host| host.to_string())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

fn last_line(log: &[String]) -> String {
    log.iter().rev().find(|line| !line.trim().is_empty()).map(|line| format!(": {}", line.chars().take(300).collect::<String>())).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugins_program_is_never_taken_from_a_relative_path_entry() {
        let package = Package::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/webhook-channel")).unwrap();
        let mut manifest = package.manifest;
        let name = format!("pill-planted-program-{}", std::process::id());
        manifest.run.command = name.clone();
        let folder = PathBuf::from(format!("{name}-bin"));
        let good = std::env::temp_dir().join(&folder);
        for dir in [&folder, &good] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(&name), "x").unwrap();
        }
        std::fs::write(&name, "x").unwrap();
        let relative = [PathBuf::new(), PathBuf::from("."), folder.clone(), Path::new(".").join(&folder)];
        let reached = relative.iter().all(|dir| dir.join(&name).is_file());
        let find = |path: std::ffi::OsString| program_in(&[], &manifest, &package.dir, &Source::File, &path);
        let alone = find(std::env::join_paths(&relative).unwrap());
        let then_good = find(std::env::join_paths(relative.iter().chain([&good])).unwrap());
        let _ = std::fs::remove_file(&name);
        let _ = std::fs::remove_dir_all(&folder);
        let _ = std::fs::remove_dir_all(&good);
        assert!(reached, "the premise: each entry leads to one");
        assert_eq!(alone, Err(format!("{name} is not on this machine")));
        assert_eq!(then_good, Ok(good.join(&name)));
    }

    #[test]
    fn a_master_key_kept_elsewhere_is_kept_from_plugins_too() {
        let (data, key) = (std::env::temp_dir().join("hub"), std::env::temp_dir().join("keys/master.key"));
        assert_eq!(kept(Some(&data), Some(&key)), [data.clone(), key.clone()]);
        assert_eq!(kept(None, Some(&key)), [key]);
        assert_eq!(kept(Some(&data), Some(Path::new(""))), [data]);
        // One named from the hub's own folder is held where it is.
        assert_eq!(kept(None, Some(Path::new("master.key"))), [std::env::current_dir().unwrap().join("master.key")]);
    }

    #[test]
    fn the_host_and_port_of_an_address_are_read_whatever_its_form() {
        for (url, host, port) in [
            ("https://api.example.com", "api.example.com", 443),
            (" https://API.Example.com./v1 ", "api.example.com", 443),
            ("http://127.0.0.1:9999/api", "127.0.0.1", 9999),
            ("http://[::1]:8080/x", "::1", 8080),
            ("HTTP://[0:0:0:0:0:0:0:1]", "::1", 80),
            ("https://someone:p%40ss@api.example.com:8443?q=a@b", "api.example.com", 8443),
            ("api.example.com:8443/v1", "api.example.com", 8443),
            ("https://api.example.com:#top", "api.example.com", 443),
            // Other spellings of one address, as a client sends them on.
            ("http://127.1:9", "127.0.0.1", 9),
            ("http://2130706433", "127.0.0.1", 80),
            ("http://0x7f.0.0.1", "127.0.0.1", 80),
            ("https://B\u{fc}cher.example/v1", "xn--bcher-kva.example", 443),
            ("https://xn--bcher-kva.example", "xn--bcher-kva.example", 443),
            ("https://my_host.example", "my_host.example", 443),
        ] {
            assert_eq!(address_of(url), Some((host.to_owned(), port)), "{url}");
        }
        for nothing in ["", "https://", "http://[::1", "https:///path"] {
            assert_eq!(address_of(nothing), None, "{nothing}");
        }
    }

    /// The webhook fixture's manifest (its `base_url` is by default
    /// `https://api.example.com`, the one host approved), and a channel of it
    /// with these settings.
    fn webhook_channel(settings: Value) -> (Manifest, ChannelSpec) {
        let package = Package::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/webhook-channel")).unwrap();
        let spec = ChannelSpec {
            id: "check".into(),
            package: package.dir.clone(),
            source: Source::File,
            approved: package.manifest.permissions.clone(),
            settings,
            secrets: Vec::new(),
            own_address: None,
            data_dir: PathBuf::new(),
        };
        (package.manifest, spec)
    }

    fn refusal(host: &str, why: Why, last: u64) -> Refusal {
        Refusal { host: host.into(), why, last }
    }

    /// The first refusal came as it was asked, or before.
    const DURING: Lately = Lately { asked: 0, keys: 0 };
    const BEFORE: Lately = Lately { asked: 1, keys: 1 };

    /// What a plugin makes of a 403.
    fn refused_keys() -> Health {
        Health { error_kind: Some("auth_failed".into()), detail: Some("HTTP 403".into()), invalid: vec!["token".into()], retry_after_ms: Some(5), ..Health::of(HealthState::NeedsSetup, Some("keys refused".into())) }
    }

    fn blames_base_url(health: &Health) -> bool {
        (health.state, health.error_kind.as_deref(), &health.invalid[..]) == (HealthState::NeedsSetup, Some("invalid_settings"), &["base_url".to_owned()][..])
    }

    /// A name approved that once led to a private address (a sign-in page, a
    /// DNS filter, a VPN) is over once it leads elsewhere: said while it is
    /// lately, and never again for as long as the plugin runs.
    #[test]
    fn an_approved_host_at_a_private_address_is_blamed_only_while_that_is_lately() {
        let (manifest, spec) = webhook_channel(json!({}));
        let private = [refusal("api.example.com", Why::Address, 1)];
        let limited = Health { error_kind: Some("rate_limited".into()), ..Health::failing("slow down") };
        for said in [Health::default(), refused_keys(), limited] {
            let during = apply_proxy_refusals(&manifest, &spec, &private, DURING, said.clone());
            assert!(blames_base_url(&during), "{during:?}");
            // Its permissions name it: they are not what is said to block it.
            assert_eq!(during.reason.as_deref(), Some("Pill blocks api.example.com for this plugin while it resolves to a private address."));
            assert_eq!(during.detail.as_deref(), Some("Private network address blocked: api.example.com"));
            assert_eq!(apply_proxy_refusals(&manifest, &spec, &private, BEFORE, said.clone()), said, "neither the setting nor the plugin");
        }
        for kept in [None, Some(&Health::default())] {
            assert!(watched_refusals(&manifest, &spec, &private, DURING, kept).is_some_and(|health| blames_base_url(&health)));
            assert_eq!(watched_refusals(&manifest, &spec, &private, BEFORE, kept), None);
        }
        // Over, and another host refused since: that one alone is told.
        let both = [private[0].clone(), refusal("cdn.example.net", Why::Host, 2)];
        let told = apply_proxy_refusals(&manifest, &spec, &both, BEFORE, Health::default());
        assert_eq!((told.state, told.reason.as_deref()), (HealthState::Degraded, Some("it tried to reach cdn.example.net, which it may not")));
        // Both lately: each said as what it is.
        let told = apply_proxy_refusals(&manifest, &spec, &both, DURING, Health::default());
        assert_eq!(told.reason.as_deref(), Some("Pill blocks cdn.example.net for this plugin. Pill blocks api.example.com for this plugin while it resolves to a private address."));
        assert_eq!(told.detail.as_deref(), Some("Blocked by plugin permissions.network: cdn.example.net; Private network address blocked: api.example.com"));
        // One no setting names: laid to the plugin, in the same words.
        let own = apply_proxy_refusals(&manifest, &spec, &[refusal("files.example.com", Why::Address, 1)], DURING, Health::default());
        assert_eq!((own.state, own.reason.as_deref()), (HealthState::Degraded, Some("files.example.com resolved to a private address, which Pill blocks for this plugin")));
        // Several: said as several, the start the setup wizard reads kept.
        let many = [private[0].clone(), refusal("files.example.com", Why::Address, 2)];
        let told = apply_proxy_refusals(&manifest, &spec, &many, DURING, refused_keys());
        assert!(blames_base_url(&told), "{told:?}");
        assert_eq!(told.reason.as_deref(), Some("Pill blocks api.example.com, files.example.com for this plugin while they resolve to private addresses."));
        let many = [refusal("cdn.example.com", Why::Address, 1), many[1].clone()];
        let own = apply_proxy_refusals(&manifest, &spec, &many, DURING, Health::default());
        assert_eq!(own.reason.as_deref(), Some("cdn.example.com, files.example.com resolved to private addresses, which Pill blocks for this plugin"));
        // What the permissions refuse, they still do.
        let (_, set) = webhook_channel(json!({ "base_url": "https://other.example.net" }));
        assert!(blames_base_url(&apply_proxy_refusals(&manifest, &set, &[refusal("other.example.net", Why::Host, 1)], BEFORE, Health::default())));
    }

    /// An approved host named in the TLS of another's tunnel: told while it is
    /// lately, as what it is, and never laid to the setting that names it.
    #[test]
    fn an_approved_host_named_in_anothers_tunnel_never_blames_its_setting() {
        let (manifest, spec) = webhook_channel(json!({}));
        let named = [refusal("api.example.com", Why::TlsName, 1)];
        let said = "api.example.com went over a connection to another host, which Pill blocks for this plugin";
        let working = apply_proxy_refusals(&manifest, &spec, &named, DURING, Health::default());
        assert_eq!((working.state, working.error_kind.as_deref(), working.reason.as_deref(), working.invalid.len()), (HealthState::Degraded, None, Some(said), 0));
        assert_eq!(watched_refusals(&manifest, &spec, &named, DURING, None).and_then(|health| health.reason).as_deref(), Some(said));
        let trouble = apply_proxy_refusals(&manifest, &spec, &named, DURING, refused_keys());
        assert_eq!((trouble.state, trouble.error_kind.as_deref(), trouble.reason.as_deref(), trouble.invalid.len()), (HealthState::Failing, Some("plugin_failed"), Some(said), 0));
        // Over at the next ask that sees none.
        for health in [Health::default(), refused_keys()] {
            assert_eq!(apply_proxy_refusals(&manifest, &spec, &named, BEFORE, health.clone()), health);
        }
        assert_eq!(watched_refusals(&manifest, &spec, &named, BEFORE, None), None);
    }

    /// The setup wizard reads by how `reason` starts that Pill blocked an
    /// address and the provider was never asked (`HOST_NOT_ALLOWED`,
    /// `/^Pill blocks .+ for this plugin/i`, in `setupWords.ts`; its test,
    /// `channel-setup.test.mjs`, reads these very sentences).
    #[test]
    fn a_blocked_settings_reason_starts_as_the_setup_wizard_reads_it() {
        let (manifest, spec) = webhook_channel(json!({ "base_url": "https://other.example.net" }));
        for (why, said) in [
            (Why::Host, "Pill blocks api.example.com for this plugin."),
            (Why::Port(22), "Pill blocks api.example.com:22 for this plugin."),
            (Why::Address, "Pill blocks api.example.com for this plugin while it resolves to a private address."),
            (Why::TlsName, "Pill blocks api.example.com for this plugin over a connection to another host."),
        ] {
            // In trouble, with an address set that it may not reach: that is
            // blamed, whatever was refused.
            let blocked = apply_proxy_refusals(&manifest, &spec, &[refusal("api.example.com", why, 1)], DURING, refused_keys());
            assert!(blames_base_url(&blocked), "{blocked:?}");
            assert_eq!(blocked.reason.as_deref(), Some(said));
            let hosts = said.strip_prefix("Pill blocks ").and_then(|rest| rest.split_once(" for this plugin"));
            assert!(hosts.is_some_and(|(hosts, _)| !hosts.is_empty()), "{said}");
        }
    }

    #[test]
    fn a_setting_is_blamed_for_the_port_it_names_and_however_its_host_is_spelt() {
        let blamed = |base_url: &str, refused: Refusal, said: Health| {
            let (manifest, spec) = webhook_channel(json!({ "base_url": base_url }));
            blames_base_url(&apply_proxy_refusals(&manifest, &spec, &[refused], BEFORE, said))
        };
        // An approved host on a port that is not: told while it works too.
        let port = |port: u16| refusal("api.example.com", Why::Port(port), 1);
        for said in [Health::default(), refused_keys()] {
            assert!(blamed("https://api.example.com:8443/v1", port(8443), said.clone()));
            assert!(blamed("http://api.example.com", port(80), said.clone()), "plain http sent by CONNECT");
            assert!(!blamed("https://api.example.com", port(8443), said.clone()), "another port, of the plugin's own");
        }
        let (manifest, spec) = webhook_channel(json!({ "base_url": "https://api.example.com:8443" }));
        let told = apply_proxy_refusals(&manifest, &spec, &[port(8443)], BEFORE, Health::default());
        assert_eq!(told.reason.as_deref(), Some("Pill blocks api.example.com:8443 for this plugin."));
        // In trouble as another host is refused, a port not approved is
        // still an address it may not reach.
        assert!(blamed("https://api.example.com:8443", refusal("cdn.example.net", Why::Host, 1), refused_keys()));
        assert!(!blamed("https://api.example.com:8443", refusal("cdn.example.net", Why::Host, 1), Health::default()));

        // One host, spelt otherwise by the member than by the client.
        for (base_url, sent) in [("http://127.1:9", "127.0.0.1"), ("http://127.0.0.1:9", "127.1"), ("https://b\u{fc}cher.example", "xn--bcher-kva.example"), ("https://other.example.net", "OTHER.example.net.")] {
            assert!(blamed(base_url, refusal(sent, Why::Host, 1), Health::default()), "{base_url}");
        }
        assert!(!blamed("http://127.2:9", refusal("127.0.0.1", Why::Host, 1), Health::default()));
    }

    #[test]
    fn a_refused_host_is_laid_to_the_setting_that_named_it_or_to_the_plugin() {
        let (manifest, _) = webhook_channel(json!({}));
        let spec = |settings: Value| webhook_channel(settings).1;
        let refused = |host: &str| vec![refusal(host, Why::Host, 1)];
        let keys = refused_keys();

        // Nothing refused: as it said.
        assert_eq!(apply_proxy_refusals(&manifest, &spec(json!({ "base_url": "http://127.0.0.1:9" })), &[], DURING, keys.clone()), keys);

        // The address the member set, whatever the plugin said and whenever.
        for (state, lately) in [(HealthState::Ok, DURING), (HealthState::Ok, BEFORE), (HealthState::NeedsSetup, DURING), (HealthState::NeedsSetup, BEFORE)] {
            let blocked = apply_proxy_refusals(&manifest, &spec(json!({ "base_url": "http://[0:0::1]:9/x" })), &refused("::1"), lately, Health { state, ..keys.clone() });
            assert_eq!((blocked.state, blocked.error_kind.as_deref(), blocked.invalid.clone()), (HealthState::NeedsSetup, Some("invalid_settings"), vec!["base_url".to_owned()]));
            assert_eq!(blocked.reason.as_deref(), Some("Pill blocks ::1 for this plugin."));
            assert_eq!(blocked.detail.as_deref(), Some("Blocked by plugin permissions.network: ::1"));
        }

        // A host of the plugin's own, the address left at its default (or
        // blank): never the setting's, and never the keys'.
        for settings in [json!({}), json!({ "base_url": " " }), json!({ "base_url": "https://API.example.com./v2" })] {
            let theirs = apply_proxy_refusals(&manifest, &spec(settings.clone()), &refused("cdn.example.net"), DURING, keys.clone());
            assert_eq!((theirs.state, theirs.error_kind.as_deref(), theirs.invalid.len(), theirs.retry_after_ms), (HealthState::Failing, Some("plugin_failed"), 0, None), "{settings}");
            assert_eq!((theirs.reason.as_deref(), theirs.detail.as_deref()), (Some("it tried to reach cdn.example.net, which it may not"), Some("keys refused HTTP 403")));
            let working = apply_proxy_refusals(&manifest, &spec(settings), &refused("cdn.example.net"), DURING, Health::default());
            assert_eq!((working.state, working.error_kind, working.reason.as_deref()), (HealthState::Degraded, None, Some("it tried to reach cdn.example.net, which it may not")));
        }

        // Refused a host of its own, with an address set that it may not
        // reach either: laid to that address when in trouble (it may lead
        // to the host refused), never while it works.
        let unused = spec(json!({ "base_url": "http://127.0.0.1:9" }));
        let trouble = apply_proxy_refusals(&manifest, &unused, &refused("cdn.example.net"), DURING, keys.clone());
        assert_eq!((trouble.error_kind.as_deref(), trouble.invalid), (Some("invalid_settings"), vec!["base_url".to_owned()]));
        let working = apply_proxy_refusals(&manifest, &unused, &refused("cdn.example.net"), DURING, Health::default());
        assert_eq!((working.state, working.error_kind, working.invalid.len()), (HealthState::Degraded, None, 0));

        // Working, with a word of its own: still working.
        let two = Health::of(HealthState::Degraded, Some("two lines: pick one".into()));
        assert_eq!(apply_proxy_refusals(&manifest, &spec(json!({})), &refused("cdn.example.net"), DURING, two.clone()), two);
        assert_eq!(apply_proxy_refusals(&manifest, &unused, &refused("cdn.example.net"), DURING, two.clone()), two);

        // Degraded by a kind of its own: it still works in part. One a
        // refused host may be behind names it after its own words, all else
        // as it said; another is no 403. Keys refused are, whatever its state.
        let partly = |kind: &str| Health { error_kind: Some(kind.into()), detail: Some("code 7".into()), retry_after_ms: Some(5), ..Health::of(HealthState::Degraded, Some("half of it is down".into())) };
        for lately in [DURING, BEFORE] {
            let read = |said: &Health| apply_proxy_refusals(&manifest, &spec(json!({})), &refused("cdn.example.net"), lately, said.clone());
            for kind in ["unreachable", "provider_error"] {
                let said = partly(kind);
                let named = |reason: &str| Health { reason: Some(reason.into()), ..said.clone() };
                assert_eq!(read(&said), named("half of it is down. The plugin tried to reach cdn.example.net, which it may not"), "{kind}");
                // A whole sentence keeps its own end; none leaves the host alone.
                assert_eq!(read(&named("Telegram did not answer.")), named("Telegram did not answer. The plugin tried to reach cdn.example.net, which it may not"), "{kind}");
                for none in [Some(" ".to_owned()), None] {
                    assert_eq!(read(&Health { reason: none, ..said.clone() }), named("The plugin tried to reach cdn.example.net, which it may not"), "{kind}");
                }
            }
            for kind in ["rate_limited", "conflict_in_use"] {
                assert_eq!(read(&partly(kind)), partly(kind), "{kind}");
            }
        }
        // One that may pass is named only while it is lately.
        let private = [refusal("files.example.com", Why::Address, 1)];
        let read = |lately: Lately| apply_proxy_refusals(&manifest, &spec(json!({})), &private, lately, partly("unreachable"));
        assert_eq!(read(DURING).reason.as_deref(), Some("half of it is down. files.example.com resolved to a private address, which Pill blocks for this plugin"));
        assert_eq!(read(BEFORE), partly("unreachable"));
        let partly = apply_proxy_refusals(&manifest, &spec(json!({})), &refused("cdn.example.net"), DURING, Health { state: HealthState::Degraded, ..keys.clone() });
        assert_eq!((partly.state, partly.error_kind.as_deref()), (HealthState::Failing, Some("plugin_failed")));

        // Refused before this ask, not during it: keys refused now are said.
        assert_eq!(apply_proxy_refusals(&manifest, &spec(json!({})), &refused("cdn.example.net"), BEFORE, keys.clone()), keys);

        // The watch: news over a plugin that works, once; nothing over one
        // in trouble, whatever was refused since; and the address it works
        // without is not blamed.
        let hosts = [refusal("cdn.example.net", Why::Host, 1), refusal("new.example.net", Why::Host, 2)];
        let watched = |hosts: &[Refusal], kept: Option<&Health>| watched_refusals(&manifest, &unused, hosts, DURING, kept);
        for kept in [None, Some(&Health::default())] {
            let said = watched(&hosts[..1], kept).expect("news");
            assert_eq!((said.state, said.error_kind.as_deref(), said.invalid.len()), (HealthState::Degraded, None, 0));
            assert_eq!(watched(&hosts[..1], Some(&said)), None, "said already");
            assert!(watched(&hosts, Some(&said)).is_some_and(|more| more.reason != said.reason), "another host is news");
        }
        let default = spec(json!({}));
        let failed = apply_proxy_refusals(&manifest, &default, &hosts[..1], DURING, keys.clone());
        for kept in [&failed, &keys] {
            assert_eq!(watched_refusals(&manifest, &default, &hosts, DURING, Some(kept)), None);
        }
        // The address itself refused: said over anything.
        assert_eq!(watched(&refused("127.0.0.1"), Some(&Health::default())).map(|health| health.invalid), Some(vec!["base_url".to_owned()]));
    }

    /// A plugin's timing is summed by plain phase names only, at most a
    /// dozen, never wrapping; the reply's key is logged when it is an id.
    #[test]
    fn a_replys_timing_line_keeps_plain_phases_and_its_key() {
        let mut timing = ReplyTiming::new(2, Some("cmd_01ABC:0"));
        timing.add_plugin(Some(&serde_json::json!({ "http_ms": 120, "lock_wait_ms": 3, "total_ms": 130, "Bad Phase": 5, "x\nforged=1": 9, "": 1 })));
        timing.add_plugin(Some(&serde_json::json!({ "http_ms": u64::MAX })));
        for n in 0..20 {
            let mut one = serde_json::Map::new();
            one.insert(format!("p{n:02}_ms"), Value::from(1));
            timing.add_plugin(Some(&Value::Object(one)));
        }
        assert_eq!(timing.plugin.get("http_ms"), Some(&u64::MAX), "saturates, never wraps");
        assert_eq!(timing.plugin.len(), TIMING_PHASES_MOST);
        assert!(!timing.plugin.keys().any(|phase| phase == "total_ms" || phase.contains(' ') || phase.contains('\n')));
        let line = timing.line("sendblue", "uncertain");
        assert!(line.starts_with("pill-hub: channel sendblue reply latency: key=cmd_01ABC:0 outcome=uncertain messages=2 "), "{line}");
        assert!(line.contains(" plugin_lock_wait_ms=3") && !line.contains("forged"), "{line}");
        // A key that is not a plain id is left out.
        assert!(!ReplyTiming::new(1, Some("hello there\nkey=x")).line("sendblue", "accepted").contains("key="));
        assert!(!ReplyTiming::new(1, None).line("sendblue", "accepted").contains("key="));
    }

    /// Pokes the channel; when it is this poke's to start, the backfills
    /// run beside, each noting when it began and taking a second.
    fn poke(pokes: &Arc<Pokes>, runs: &Arc<Mutex<Vec<Duration>>>, start: tokio::time::Instant) -> bool {
        if !pokes.poke("line") {
            return false;
        }
        let (pokes, runs) = (pokes.clone(), runs.clone());
        tokio::spawn(async move {
            pokes
                .drain("line", POKE_GAP, || {
                    let runs = runs.clone();
                    async move {
                        locked(&runs).push(start.elapsed());
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                })
                .await;
        });
        true
    }

    /// Every health the record was told, in order.
    #[derive(Default)]
    struct Heard(Mutex<Vec<Health>>);

    impl Book for Heard {
        fn channels(&self) -> crate::book::Fut<'_, Result<Vec<ChannelSpec>, String>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn secret(&self, _name: &str) -> Option<String> {
            None
        }
        fn received(&self, _channel: &str, _received: Received) -> crate::book::Fut<'_, Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
        fn health(&self, _channel: &str, health: Health, _next: Option<Duration>) -> crate::book::Fut<'_, ()> {
            locked(&self.0).push(health);
            Box::pin(async {})
        }
    }

    /// A stand-in plugin whose stream says, before it is first asked, that
    /// its plan is pending (as Photon's does when its socket is refused
    /// while it starts), and which then answers each ask on the Free plan.
    const PENDING_THEN_FREE: &str = r#"
printf '%s\n' '{"jsonrpc":"2.0","method":"health_changed","params":{"state":"degraded","reason":"the stream is retrying","tier":{"id":"unknown","label":"Plan pending detection","source":"unknown"}}}'
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  printf '{"jsonrpc":"2.0","id":%s,"result":{"state":"ok","tier":{"id":"free","label":"Free — up to 25 shared assignments","source":"api"}}}\n' "$id"
done
"#;

    fn tier_of(running: &Running) -> Option<String> {
        locked(&running.health).as_ref().and_then(|health| health.tier.as_ref()).map(|tier| tier.id.clone())
    }

    fn told(params: Value) -> Note {
        Note { method: method::HEALTH_CHANGED.into(), params }
    }

    /// The chat fixture's channel, running `script` under `sh` for its
    /// plugin; its notes; and its folder.
    async fn running_as(name: &str, script: &str) -> (Arc<Running>, tokio::sync::mpsc::UnboundedReceiver<Note>, PathBuf) {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/chat");
        let manifest = Package::open(&fixture).unwrap().manifest;
        let data = std::env::temp_dir().join(format!("pill-plugin-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let args = vec!["-c".to_owned(), script.to_owned()];
        let env = vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned()), ("LANG".to_owned(), "C.UTF-8".to_owned())];
        let (process, notes) = Process::start(crate::rpc::Spawn { program: Path::new("/bin/sh"), args: &args, cwd: &data, env }).unwrap();
        let running = Arc::new(Running {
            spec: ChannelSpec {
                id: "imessage".into(),
                package: fixture.clone(),
                source: Source::File,
                approved: manifest.permissions.clone(),
                settings: json!({}),
                secrets: Vec::new(),
                own_address: None,
                data_dir: data.clone(),
            },
            manifest,
            process,
            proxy: Proxy::start(Default::default()).await.unwrap(),
            webhook_secret: None,
            health: Mutex::new(None),
            telling: tokio::sync::Mutex::default(),
            lately: Mutex::default(),
            refused_by_ask: AtomicU64::new(0),
            keys_excused: AtomicBool::new(false),
            next_check: Mutex::new(None),
            asking: AtomicBool::new(false),
            sent: Mutex::default(),
            burst: tokio::sync::Mutex::default(),
            version: 2,
            seen: Mutex::default(),
            stopping: AtomicBool::new(false),
            exchange: Arc::new(Exchange::new(&data.join(HOST_FOLDER)).unwrap()),
        });
        (running, notes, data)
    }

    /// The word a plugin's stream sent before the host first asked it is
    /// read after the answer that made its plan out: the plan stays. A new
    /// known plan replaces it, a word with none keeps it, and signed out
    /// drops it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pending_plan_sent_before_the_first_ask_never_replaces_the_one_made_out() {
        let (running, mut notes, data) = running_as("tier-race", PENDING_THEN_FREE).await;
        let heard = Arc::new(Heard::default());
        let host = Host::new(heard.clone(), Options { check_every: None, restart: false, ..Options::default() });

        // As `start` does: asked first, its notes read after.
        let asked = host.ask_health(&running).await;
        assert_eq!((asked.state, asked.tier.as_ref().map(|tier| tier.id.as_str())), (HealthState::Ok, Some("free")));
        let early = notes.try_recv().expect("the stream's word came before the answer, and waits its turn");
        assert_eq!(early.method, method::HEALTH_CHANGED);
        host.note(&running, early).await;
        let kept = locked(&running.health).clone().unwrap();
        assert_eq!(kept.state, HealthState::Degraded, "the state it said is passed on");
        assert_eq!(tier_of(&running).as_deref(), Some("free"), "the plan made out stays");
        assert_eq!(locked(&heard.0).last().and_then(|health| health.tier.as_ref()).map(|tier| tier.id.as_str()), Some("free"), "and the record is told it");

        // A word with no plan keeps it too.
        host.note(&running, told(json!({ "state": "ok" }))).await;
        assert_eq!(tier_of(&running).as_deref(), Some("free"));
        // A new known plan replaces it.
        host.note(&running, told(json!({ "state": "ok", "tier": { "id": "ai_agent", "label": "AI Agent (dedicated)", "source": "api" } }))).await;
        assert_eq!(tier_of(&running).as_deref(), Some("ai_agent"));
        // Signed out: the old account's plan goes, pending or none.
        host.note(&running, told(json!({ "state": "needs_setup", "tier": { "id": "unknown", "label": "Plan pending detection", "source": "unknown" } }))).await;
        assert_eq!(tier_of(&running).as_deref(), Some("unknown"));
        host.note(&running, told(json!({ "state": "needs_setup" }))).await;
        assert_eq!(tier_of(&running), None);
        // With nothing known, a pending plan is shown as it is.
        host.note(&running, told(json!({ "state": "ok", "tier": { "id": "unknown", "label": "Plan pending detection", "source": "unknown" } }))).await;
        assert_eq!(tier_of(&running).as_deref(), Some("unknown"));

        // Being stopped, what it says unasked is not passed on.
        running.stopping.store(true, Ordering::Relaxed);
        let told_before = locked(&heard.0).len();
        host.note(&running, told(json!({ "state": "degraded", "tier": { "id": "free", "label": "Free", "source": "api" } }))).await;
        assert_eq!(locked(&heard.0).len(), told_before, "the record is told nothing");
        assert_eq!(tier_of(&running).as_deref(), Some("unknown"), "nor is it kept");

        running.process.kill();
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A plugin that answers `health` from memory: whatever `answer` in its
    /// folder holds, reaching for no one. While `hold` is there it makes
    /// `asked` and waits.
    const FROM_MEMORY: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  while [ -e hold ]; do : > asked; sleep 0.05; done
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$(cat answer)"
done
"#;

    /// Keys said to be refused by a plugin that answers from memory are laid
    /// to a host refused since it was last asked, by the next ask as by its
    /// own word before it. Once an ask has counted that refusal it is spent:
    /// keys still refused at the one after are said as they are. So are those
    /// refused after another such refusal, asked or unasked, until the plugin
    /// works again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_from_memory_is_read_with_what_was_refused_since_the_last_ask() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (running, _notes, data) = running_as("from-memory", FROM_MEMORY).await;
        let host = Host::new(Arc::new(Heard::default()), Options { check_every: None, restart: false, ..Options::default() });
        let kind = |health: Option<Health>| health.and_then(|health| health.error_kind);
        let ask = |answer: Value| {
            std::fs::write(data.join("answer"), answer.to_string()).unwrap();
            async { kind(Some(host.ask_health(&running).await)) }
        };
        let push = |health: Value| async {
            host.note(&running, told(health)).await;
            kind(locked(&running.health).clone())
        };
        let reach = || async {
            let mut plugin = tokio::net::TcpStream::connect(running.proxy.addr).await.unwrap();
            plugin.write_all(b"CONNECT cdn.example.net:443 HTTP/1.1\r\n\r\n").await.unwrap();
            let mut said = String::new();
            plugin.read_to_string(&mut said).await.unwrap();
            assert!(said.starts_with("HTTP/1.1 403"), "{said}");
        };
        let keys = json!({ "state": "needs_setup", "error_kind": "auth_failed", "reason": "keys refused" });
        let ok = json!({ "state": "ok" });
        let (auth, plugin) = (Some("auth_failed".to_owned()), Some("plugin_failed".to_owned()));

        assert_eq!(ask(ok.clone()).await, None);
        reach().await;
        assert_eq!(push(keys.clone()).await, plugin, "its own word");
        assert_eq!(ask(keys.clone()).await, plugin, "the ask after does not undo it");
        assert_eq!(push(keys.clone()).await, plugin, "nor its word after that");
        assert_eq!(ask(keys.clone()).await, auth, "counted once: not for good");
        assert_eq!(push(keys.clone()).await, auth);
        // Refused again between each two asks: laid to that once since it
        // last worked, then the keys are said, and stay said.
        assert_eq!(ask(ok.clone()).await, None);
        for said in [&plugin, &auth, &auth, &auth] {
            reach().await;
            assert_eq!(ask(keys.clone()).await, *said);
            // Its own word reads as that ask did, refused again since or not.
            assert_eq!(push(keys.clone()).await, *said);
            reach().await;
            assert_eq!(push(keys.clone()).await, *said);
        }
        // One refused during the ask itself still counts.
        std::fs::write(data.join("hold"), "").unwrap();
        let while_asked = async {
            while !data.join("asked").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            reach().await;
            std::fs::remove_file(data.join("hold")).unwrap();
        };
        assert_eq!(tokio::join!(ask(keys.clone()), while_asked).0, plugin);
        assert_eq!(push(keys.clone()).await, plugin, "and for its word after");
        reach().await;
        assert_eq!(ask(keys.clone()).await, auth, "nor does that open it again");
        reach().await;
        assert_eq!(push(keys.clone()).await, auth, "nor for its word");
        // Only keys: another trouble it says is still laid to one refused
        // since.
        let away = json!({ "state": "failing", "error_kind": "unreachable", "reason": "the provider is down" });
        assert_eq!(push(away.clone()).await, plugin);

        // It worked after the refusal: keys refused since are said.
        reach().await;
        assert_eq!(ask(ok).await, None);
        assert_eq!(push(keys.clone()).await, auth);
        assert_eq!(ask(keys.clone()).await, auth);
        // And its word may be laid to one refused since, as at first.
        reach().await;
        assert_eq!(push(keys).await, plugin);

        // Only keys refused are read so: another trouble, at an ask that saw
        // no refusal, is its own.
        reach().await;
        assert_eq!(ask(away).await.as_deref(), Some("unreachable"));
        reach().await;
        assert_eq!(push(json!({ "state": "degraded", "error_kind": "rate_limited", "reason": "slow down" })).await.as_deref(), Some("rate_limited"));
        assert_eq!(locked(&running.health).as_ref().map(|health| health.state), Some(HealthState::Degraded), "not down");

        running.process.kill();
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A record slow to keep the first health it is told.
    #[derive(Default)]
    struct SlowFirst {
        heard: Mutex<Vec<Health>>,
        calls: AtomicU64,
        told: tokio::sync::Notify,
        go: tokio::sync::Notify,
    }

    impl Book for SlowFirst {
        fn channels(&self) -> crate::book::Fut<'_, Result<Vec<ChannelSpec>, String>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn secret(&self, _name: &str) -> Option<String> {
            None
        }
        fn received(&self, _channel: &str, _received: Received) -> crate::book::Fut<'_, Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
        fn health(&self, _channel: &str, health: Health, _next: Option<Duration>) -> crate::book::Fut<'_, ()> {
            Box::pin(async move {
                if self.calls.fetch_add(1, Ordering::Relaxed) == 0 {
                    self.told.notify_one();
                    self.go.notified().await;
                }
                locked(&self.heard).push(health);
            })
        }
    }

    /// An ask that ends as the watch says a refusal: its `plugin_failed` is
    /// what is kept, and what the record hears last, whichever is first.
    #[tokio::test]
    async fn an_ask_ending_beside_the_watch_is_never_written_over() {
        let (running, _notes, data) = running_as("watch-race", "cat >/dev/null").await;
        let hosts = [refusal("cdn.example.net", Why::Host, 1)];
        let failed = Health { error_kind: Some("plugin_failed".into()), ..Health::of(HealthState::Failing, Some("it could not send".into())) };
        let book = Arc::new(SlowFirst::default());
        let host = Host::new(book.clone(), Options { check_every: None, restart: false, ..Options::default() });
        let watch = || host.set_health(&running, false, |kept| watched_refusals(&running.manifest, &running.spec, &hosts, DURING, kept));
        let ask = || host.set_health(&running, true, |_| Some(failed.clone()));
        let heard = || std::mem::take(&mut *locked(&book.heard)).iter().map(|health| health.state).collect::<Vec<_>>();

        // The watch first, its word still on its way to the record as the
        // ask ends: heard in the order they were kept.
        *locked(&running.health) = Some(Health::default());
        let ask_after = async {
            book.told.notified().await;
            ask().await;
        };
        let let_go = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            book.go.notify_one();
        };
        tokio::join!(watch(), ask_after, let_go);
        assert_eq!(locked(&running.health).as_ref(), Some(&failed));
        assert_eq!(heard(), [HealthState::Degraded, HealthState::Failing]);

        // The ask first, the watch waiting behind it since before its answer
        // was kept: the watch reads that answer, and says nothing.
        *locked(&running.health) = Some(Health::default());
        let turn = running.telling.lock().await;
        let let_go = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(turn);
        };
        tokio::join!(ask(), watch(), let_go);
        assert_eq!(locked(&running.health).as_ref(), Some(&failed));
        assert_eq!(heard(), [HealthState::Failing]);

        running.process.kill();
        let _ = std::fs::remove_dir_all(&data);
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_of_pokes_is_one_backfill_going_and_one_more_owed_five_seconds_apart() {
        let (pokes, runs) = (Arc::new(Pokes::default()), Arc::new(Mutex::new(Vec::new())));
        let start = tokio::time::Instant::now();
        let secs = |runs: &Arc<Mutex<Vec<Duration>>>| locked(runs).iter().map(Duration::as_secs).collect::<Vec<_>>();
        assert!(poke(&pokes, &runs, start), "an idle channel's poke starts one");
        tokio::time::sleep(Duration::from_millis(100)).await;
        // Ten more while it runs: none starts another, one more is owed.
        for _ in 0..10 {
            assert!(!poke(&pokes, &runs, start));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_secs(20)).await;
        assert_eq!(secs(&runs), vec![0, 5], "the owed one waits out the gap");
        // Quiet for long: the next poke runs at once.
        assert!(poke(&pokes, &runs, start));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        // Poked after it ended, within the gap: it waits the gap out.
        assert!(poke(&pokes, &runs, start), "nothing is going, so this poke starts it");
        assert!(!poke(&pokes, &runs, start), "one waiting its turn counts as going");
        tokio::time::sleep(Duration::from_secs(20)).await;
        let at = secs(&runs);
        assert_eq!(at.len(), 4, "{at:?}");
        assert_eq!(at[3] - at[2], 5, "{at:?}");
    }
}
