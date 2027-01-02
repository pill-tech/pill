//! This machine's live telemetry (`node.telemetry`): CPU, memory, GPU, the
//! startup disk, network and battery, and the apps holding its memory and
//! spending its power, read from the OS on this machine alone and said to
//! the hub only when it asks ([`HubFrame::ReadMachineTelemetry`]).
//!
//! - **Nothing leaves but what is asked.** No analytics, no outbound call:
//!   the answer goes over the node's own line to its hub, under the read's
//!   id ([`NodeFrame::MachineTelemetry`]).
//! - **Names only.** A process is said by its app's display name
//!   ([`app_name`]): its helpers folded into the app they serve. Its
//!   command line and its environment are never parsed, kept, or sent:
//!   `sysinfo` is asked for each process's name, executable path, memory
//!   and CPU alone, never to refresh its arguments or variables.
//! - **Lazy.** A read starts a sampler ([`Sampler`]) that takes a sample
//!   every [`TELEMETRY_INTERVAL_MS`] into a minute's ring of history
//!   ([`Ring`]); [`TELEMETRY_IDLE_MS`] after the last read it stops, so a
//!   node nobody looks at spends nothing on telemetry.
//! - **Never a cloud sandbox's.** One says no `machine_telemetry` in its
//!   hello, and refuses a read that comes anyway ([`take`]) before anything
//!   is sampled.
//! - **What the OS cannot say is left out**: no battery on a desktop, no
//!   GPU where none is reported; a screen omits that card.
//!
//! macOS is read with `sysctl`, `vm_stat`, `iostat`, `ioreg`, `pmset` and
//! `netstat` beside `sysinfo`; Linux from `/proc` and `/sys`; Windows takes
//! what `sysinfo` says (CPU, memory and apps). Every OS text is read by a
//! pure parser here, each held by a test.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pill_proto::telemetry::{
    AppPowerRow, AppUsageRow, BatteryTelemetry, CpuTelemetry, DiskTelemetry, GpuTelemetry, MachineTelemetry, MemorySegment, MemoryTelemetry, NetworkTelemetry, APP_NAME_CHARS_MOST, TELEMETRY_APPS,
    TELEMETRY_HISTORY, TELEMETRY_IDLE_MS, TELEMETRY_INTERVAL_MS,
};
use pill_proto::wire::{MachineTelemetryFrame, NodeFrame, ReadMachineTelemetry};

use crate::node::Node;

/// How long a read waits for the first sample of a sampler just started.
const FIRST_WAIT: Duration = Duration::from_secs(4);

/// The gap a first sample measures CPU and network over, when there is no
/// sample before it.
const PRIME: Duration = Duration::from_millis(300);

/// What a cloud sandbox answers a read with.
const NOT_IN_A_SANDBOX: &str = "a cloud sandbox says no telemetry";

/// Answers a read of this machine's telemetry, off the line: the sampler is
/// kept going, and the newest sample said under the read's id. In a cloud
/// sandbox (`in_sandbox`: its link says so, or the node itself is one) the
/// read is refused, and no sampler is ever started.
pub fn take(node: &Arc<Node>, order: ReadMachineTelemetry, in_sandbox: bool) {
    if in_sandbox {
        tracing::debug!(read = %order.id, "hub: a cloud sandbox says no telemetry; the read is refused");
        node.link.send(NodeFrame::MachineTelemetry(MachineTelemetryFrame { id: order.id, telemetry: None, error: Some(NOT_IN_A_SANDBOX.into()) }));
        return;
    }
    let node = node.clone();
    tokio::spawn(async move {
        let id = order.id;
        let read = tokio::task::spawn_blocking(|| sampler().read(FIRST_WAIT)).await;
        let frame = match read {
            Ok(Some(telemetry)) => MachineTelemetryFrame { id, telemetry: Some(telemetry), error: None },
            Ok(None) => MachineTelemetryFrame { id, telemetry: None, error: Some("the machine could not be sampled yet: retry in a moment".into()) },
            Err(err) => MachineTelemetryFrame { id, telemetry: None, error: Some(format!("the machine could not be sampled: {err}")) },
        };
        node.link.send(NodeFrame::MachineTelemetry(frame));
    });
}

/// The node's one sampler, made at its first read.
fn sampler() -> &'static Sampler {
    static SAMPLER: OnceLock<Sampler> = OnceLock::new();
    SAMPLER.get_or_init(|| Sampler::new(Duration::from_millis(u64::from(TELEMETRY_INTERVAL_MS)), Duration::from_millis(TELEMETRY_IDLE_MS), || Box::new(SystemCollector::new())))
}

// --------------------------------------------------------------------------
// The ring and the sampler
// --------------------------------------------------------------------------

/// The newest `cap` points, oldest first: a push past `cap` lets the oldest go.
#[derive(Clone, Debug)]
pub struct Ring<T> {
    cap: usize,
    items: VecDeque<T>,
}

impl<T: Clone> Ring<T> {
    pub fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), items: VecDeque::with_capacity(cap.max(1)) }
    }

    pub fn push(&mut self, item: T) {
        while self.items.len() >= self.cap {
            self.items.pop_front();
        }
        self.items.push_back(item);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn to_vec(&self) -> Vec<T> {
        self.items.iter().cloned().collect()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

impl Ring<f32> {
    fn sum(&self) -> f32 {
        self.items.iter().sum()
    }

    fn mean(&self) -> f32 {
        if self.items.is_empty() { 0.0 } else { self.sum() / self.items.len() as f32 }
    }
}

/// One app's CPU in a sample: every process of it together.
#[derive(Clone, Debug, PartialEq)]
pub struct AppCpu {
    pub app_name: String,
    pub cpu_pct: f32,
    pub process_count: u32,
}

/// What one look at the OS says: the telemetry with no history yet, and
/// every app's CPU (the sampler keeps a minute of each, for its energy).
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub telemetry: MachineTelemetry,
    pub apps_cpu: Vec<AppCpu>,
}

/// Takes one sample from the OS. Kept between samples (CPU and network are
/// measured as the change since the one before).
pub trait Collect: Send {
    fn sample(&mut self) -> Sample;
}

/// A minute of each history, and of each app's CPU.
struct Histories {
    cpu: Ring<u8>,
    memory: Ring<u8>,
    gpu: Ring<u8>,
    rx: Ring<u64>,
    tx: Ring<u64>,
    apps: HashMap<String, Ring<f32>>,
    /// Samples taken this run, at most a minute's: each app's energy is
    /// its CPU summed over them, so an app first seen (or seen again after
    /// its idle minute let it go) is never scored on its one burst alone.
    samples: usize,
}

impl Histories {
    fn new() -> Self {
        Self { cpu: Ring::new(TELEMETRY_HISTORY), memory: Ring::new(TELEMETRY_HISTORY), gpu: Ring::new(TELEMETRY_HISTORY), rx: Ring::new(TELEMETRY_HISTORY), tx: Ring::new(TELEMETRY_HISTORY), apps: HashMap::new(), samples: 0 }
    }

    /// The sample with its minute of history, and its apps ranked by power.
    fn take(&mut self, sample: Sample) -> MachineTelemetry {
        let pct = |value: f32| value.clamp(0.0, 100.0).round() as u8;
        let mut telemetry = sample.telemetry;
        self.samples = (self.samples + 1).min(TELEMETRY_HISTORY);
        if let Some(cpu) = telemetry.cpu.as_mut() {
            self.cpu.push(pct(cpu.usage_pct));
            cpu.history_pct = self.cpu.to_vec();
        }
        if let Some(memory) = telemetry.memory.as_mut() {
            self.memory.push(pct(memory.used_pct));
            memory.history_pct = self.memory.to_vec();
        }
        if let Some(gpu) = telemetry.gpu.as_mut() {
            self.gpu.push(pct(gpu.usage_pct));
            gpu.history_pct = self.gpu.to_vec();
        }
        if let Some(network) = telemetry.network.as_mut() {
            self.rx.push(network.rx_bytes_per_sec);
            self.tx.push(network.tx_bytes_per_sec);
            network.history_rx = self.rx.to_vec();
            network.history_tx = self.tx.to_vec();
        }
        // Each app's minute of CPU: one that ran this sample gets its point;
        // one that did not gets a zero, and goes once its minute is all
        // zeros (so the map holds only what ran within the minute).
        let seen: HashMap<&str, &AppCpu> = sample.apps_cpu.iter().map(|app| (app.app_name.as_str(), app)).collect();
        for (name, ring) in self.apps.iter_mut() {
            if !seen.contains_key(name.as_str()) {
                ring.push(0.0);
            }
        }
        for app in &sample.apps_cpu {
            self.apps.entry(app.app_name.clone()).or_insert_with(|| Ring::new(TELEMETRY_HISTORY)).push(app.cpu_pct.max(0.0));
        }
        self.apps.retain(|_, ring| ring.mean() > 0.0 || ring.len() < TELEMETRY_HISTORY);
        let mut power: Vec<AppPowerRow> = sample
            .apps_cpu
            .iter()
            .map(|app| AppPowerRow { app_name: app.app_name.clone(), cpu_pct: round1(app.cpu_pct), energy_score: round1(self.apps.get(&app.app_name).map_or(0.0, Ring::sum) / self.samples.max(1) as f32), process_count: app.process_count })
            .filter(|row| row.cpu_pct > 0.0 || row.energy_score > 0.0)
            .collect();
        power.sort_by(|a, b| b.energy_score.total_cmp(&a.energy_score).then(b.cpu_pct.total_cmp(&a.cpu_pct)).then(a.app_name.cmp(&b.app_name)));
        power.truncate(TELEMETRY_APPS);
        telemetry.power_by_app = power;
        telemetry
    }
}

struct State {
    running: bool,
    last_read: Instant,
    latest: Option<MachineTelemetry>,
    histories: Histories,
    collector: Option<Box<dyn Collect>>,
    /// Counts the sampler's runs, so a run left behind by a pause stops.
    run: u64,
}

struct Shared {
    state: Mutex<State>,
    sampled: Condvar,
}

/// Samples while someone reads, and only then: started by a read, stopped
/// [`Sampler::idle`] after the last one.
pub struct Sampler {
    shared: Arc<Shared>,
    interval: Duration,
    idle: Duration,
    make: Box<dyn Fn() -> Box<dyn Collect> + Send + Sync>,
}

impl Sampler {
    pub fn new(interval: Duration, idle: Duration, make: impl Fn() -> Box<dyn Collect> + Send + Sync + 'static) -> Self {
        let state = State { running: false, last_read: Instant::now(), latest: None, histories: Histories::new(), collector: None, run: 0 };
        Self { shared: Arc::new(Shared { state: Mutex::new(state), sampled: Condvar::new() }), interval, idle, make: Box::new(make) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether it samples now.
    pub fn is_running(&self) -> bool {
        self.lock().running
    }

    /// The newest sample, the sampler kept going (or started again, its
    /// history begun anew): waits at most `wait` for a first sample. Blocking.
    pub fn read(&self, wait: Duration) -> Option<MachineTelemetry> {
        let mut state = self.lock();
        state.last_read = Instant::now();
        if !state.running {
            // A minute with a gap in it is no minute: begin again.
            state.histories = Histories::new();
            state.latest = None;
            if state.collector.is_none() {
                state.collector = Some((self.make)());
            }
            state.run += 1;
            state.running = true;
            let (shared, interval, idle, run) = (self.shared.clone(), self.interval, self.idle, state.run);
            let started = std::thread::Builder::new().name("pill-telemetry".into()).spawn(move || sample_while_read(&shared, interval, idle, run));
            if let Err(err) = started {
                tracing::warn!(error = %err, "the telemetry sampler could not start");
                state.running = false;
                return None;
            }
        }
        let until = Instant::now() + wait;
        while state.latest.is_none() && state.running {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.shared.sampled.wait_timeout(state, left).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
        state.latest.clone()
    }
}

/// Says a run of the sampler is over however it ends, a collector's panic
/// included: a read after it starts a new run instead of waiting on one
/// that is gone.
struct RunEnds<'a> {
    shared: &'a Shared,
    run: u64,
}

impl Drop for RunEnds<'_> {
    fn drop(&mut self) {
        let mut state = self.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.run == self.run {
            state.running = false;
        }
        drop(state);
        self.shared.sampled.notify_all();
    }
}

/// The sampler's run: a sample, then a wait, until nobody has read for `idle`.
fn sample_while_read(shared: &Shared, interval: Duration, idle: Duration, run: u64) {
    let _ends = RunEnds { shared, run };
    let lock = || shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    loop {
        let collector = {
            let mut state = lock();
            if state.run != run {
                return;
            }
            if state.last_read.elapsed() >= idle {
                state.running = false;
                // A collector kept across the pause would measure CPU and
                // network over the whole gap, and hold every process's
                // table while nobody looks: the next run makes a new one.
                state.collector = None;
                shared.sampled.notify_all();
                return;
            }
            state.collector.take()
        };
        let Some(mut collector) = collector else {
            let mut state = lock();
            state.running = false;
            shared.sampled.notify_all();
            return;
        };
        let began = Instant::now();
        let sample = collector.sample();
        {
            let mut state = lock();
            state.collector = Some(collector);
            if state.run != run {
                return;
            }
            let telemetry = state.histories.take(sample);
            state.latest = Some(telemetry);
            shared.sampled.notify_all();
        }
        std::thread::sleep(interval.saturating_sub(began.elapsed()).max(Duration::from_millis(5)));
    }
}

// --------------------------------------------------------------------------
// App names: helpers folded into their app, never a command line
// --------------------------------------------------------------------------

/// Names a process goes by that are another app's helpers.
const ALIASES: &[(&str, &str)] = &[
    ("Code", "Visual Studio Code"),
    ("code", "Visual Studio Code"),
    ("Code - Insiders", "Visual Studio Code - Insiders"),
    ("code-insiders", "Visual Studio Code - Insiders"),
    ("chrome", "Google Chrome"),
    ("chrome_crashpad_handler", "Google Chrome"),
    ("Google Chrome Framework", "Google Chrome"),
    ("chromium", "Chromium"),
    ("chromium-browser", "Chromium"),
    ("msedge", "Microsoft Edge"),
    ("firefox", "Firefox"),
    ("firefox-bin", "Firefox"),
    ("Isolated Web Co", "Firefox"),
    ("Isolated Web Content", "Firefox"),
    ("Web Content", "Firefox"),
    ("WebExtensions", "Firefox"),
    ("Privileged Cont", "Firefox"),
    ("RDD Process", "Firefox"),
    ("Socket Process", "Firefox"),
    ("plugin-container", "Firefox"),
    ("com.apple.WebKit.WebContent", "WebKit"),
    ("com.apple.WebKit.Networking", "WebKit"),
    ("com.apple.WebKit.GPU", "WebKit"),
    ("slack", "Slack"),
    ("discord", "Discord"),
    ("Discord", "Discord"),
    ("spotify", "Spotify"),
];

/// A process's name made safe to say: one line, no path, nothing after a
/// title a process set for itself (`postgres: checkpointer`), nor after a
/// flag (`name --token=…`), at most [`APP_NAME_CHARS_MOST`] characters.
pub fn sanitize_name(raw: &str) -> String {
    // One line: nothing after a control character.
    let mut name = raw.split(char::is_control).next().unwrap_or("").trim();
    // A title a process set for itself, and anything after a flag, an `=`
    // or an argument that is a path.
    for cut in [": ", "=", " /", " ~", " ./", " \\"] {
        if let Some(at) = name.find(cut) {
            name = name[..at].trim_end();
        }
    }
    // A flag (` -x`, ` --x`), never a dash between words (`Code - Insiders`).
    if let Some((at, _)) = name.match_indices(" -").find(|(at, _)| name[at + 2..].chars().next().is_some_and(|next| !next.is_whitespace())) {
        name = name[..at].trim_end();
    }
    // A path: its last part.
    if let Some(last) = name.rsplit(['/', '\\']).find(|part| !part.trim().is_empty()) {
        name = last.trim();
    }
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    let name = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name);
    let words: Vec<&str> = name.split_whitespace().collect();
    let name = words.join(" ");
    name.chars().take(APP_NAME_CHARS_MOST).collect::<String>().trim_end().to_owned()
}

/// The app a process belongs to, by its name and executable's path alone:
/// the outermost `.app` bundle on macOS (a helper's own bundle sits inside
/// its app's), else the name with a helper's suffix taken off
/// (`Google Chrome Helper (Renderer)` → `Google Chrome`) and a known
/// helper's name said as its app (`Code` → `Visual Studio Code`).
pub fn app_name(name: &str, exe: Option<&Path>) -> String {
    if let Some(bundle) = exe.and_then(outermost_bundle) {
        return alias(&sanitize_name(&bundle));
    }
    // An executable's own name is never cut short, as a process's may be
    // (Linux keeps 15 characters).
    let raw = match exe.and_then(|path| path.file_name()).map(|file| file.to_string_lossy().into_owned()) {
        Some(file) if !file.is_empty() && (name.is_empty() || file.starts_with(name.trim()) || name.trim().len() >= 15) => file,
        _ => name.to_owned(),
    };
    let clean = sanitize_name(&raw);
    let folded = strip_helper(&clean);
    let named = alias(folded);
    if named.is_empty() { "Other".into() } else { named }
}

/// The outermost `X.app` a path is inside, as `X`.
fn outermost_bundle(path: &Path) -> Option<String> {
    path.components().find_map(|part| {
        let part = part.as_os_str().to_string_lossy();
        let stem = part.strip_suffix(".app")?;
        (!stem.trim().is_empty()).then(|| stem.to_owned())
    })
}

/// A helper's suffix taken off: ` Helper`, ` Helper (Renderer)`,
/// ` Helper (GPU)`, ` Helper (Plugin)` and their kind.
fn strip_helper(name: &str) -> &str {
    let base = match name.rfind(" Helper") {
        Some(at) => {
            let rest = &name[at + " Helper".len()..];
            if rest.is_empty() || (rest.starts_with(" (") && rest.ends_with(')')) { &name[..at] } else { name }
        }
        None => name,
    };
    let base = base.strip_suffix(" (Renderer)").or_else(|| base.strip_suffix(" (GPU)")).or_else(|| base.strip_suffix(" (Plugin)")).unwrap_or(base);
    base.trim_end()
}

fn alias(name: &str) -> String {
    ALIASES.iter().find(|(from, _)| *from == name).map_or_else(|| name.to_owned(), |(_, to)| (*to).to_owned())
}

/// One process as the folding reads it: nothing but its name, its
/// executable's path, its memory and its CPU.
#[derive(Clone, Debug, Default)]
pub struct ProcInfo {
    pub name: String,
    pub exe: Option<std::path::PathBuf>,
    pub bytes: u64,
    pub cpu_pct: f32,
}

/// Every process folded into its app: the apps holding the most memory
/// (most first, at most [`TELEMETRY_APPS`]) and every app's CPU.
pub fn fold_apps(processes: impl IntoIterator<Item = ProcInfo>, total_memory: u64) -> (Vec<AppUsageRow>, Vec<AppCpu>) {
    #[derive(Default)]
    struct App {
        bytes: u64,
        cpu: f32,
        count: u32,
    }
    let mut apps: HashMap<String, App> = HashMap::new();
    for process in processes {
        let app = apps.entry(app_name(&process.name, process.exe.as_deref())).or_default();
        app.bytes = app.bytes.saturating_add(process.bytes);
        app.cpu += process.cpu_pct.max(0.0);
        app.count += 1;
    }
    let mut memory: Vec<AppUsageRow> = apps
        .iter()
        .filter(|(_, app)| app.bytes > 0)
        .map(|(name, app)| AppUsageRow { app_name: name.clone(), bytes: app.bytes, pct: if total_memory == 0 { 0.0 } else { round1(app.bytes as f32 / total_memory as f32 * 100.0) }, process_count: app.count })
        .collect();
    memory.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.app_name.cmp(&b.app_name)));
    memory.truncate(TELEMETRY_APPS);
    let mut cpu: Vec<AppCpu> = apps.into_iter().map(|(app_name, app)| AppCpu { app_name, cpu_pct: app.cpu, process_count: app.count }).collect();
    cpu.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct).then(a.app_name.cmp(&b.app_name)));
    (memory, cpu)
}

fn round1(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
}

fn pct_of(part: u64, whole: u64) -> f32 {
    if whole == 0 { 0.0 } else { round1(part as f32 / whole as f32 * 100.0) }
}

// --------------------------------------------------------------------------
// What the OS says, read by pure parsers
// --------------------------------------------------------------------------

/// The first line of `/proc/stat`: the time every core spent, in ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub user: u64,
    pub system: u64,
    pub idle: u64,
    pub total: u64,
}

pub fn parse_proc_stat(text: &str) -> Option<CpuTimes> {
    let line = text.lines().find(|line| line.starts_with("cpu "))?;
    let fields: Vec<u64> = line.split_whitespace().skip(1).filter_map(|field| field.parse().ok()).collect();
    if fields.len() < 4 {
        return None;
    }
    let at = |i: usize| fields.get(i).copied().unwrap_or(0);
    // user nice system idle iowait irq softirq steal (guest is in user).
    let (user, nice, system, idle, iowait, irq, softirq, steal) = (at(0), at(1), at(2), at(3), at(4), at(5), at(6), at(7));
    Some(CpuTimes { user: user + nice, system: system + irq + softirq, idle: idle + iowait, total: user + nice + system + idle + iowait + irq + softirq + steal })
}

/// Busy, user and system shares between two looks at `/proc/stat`.
pub fn cpu_split(before: CpuTimes, now: CpuTimes) -> Option<(f32, f32, f32)> {
    let total = now.total.checked_sub(before.total).filter(|t| *t > 0)? as f32;
    let user = now.user.saturating_sub(before.user) as f32;
    let system = now.system.saturating_sub(before.system) as f32;
    let idle = now.idle.saturating_sub(before.idle) as f32;
    let busy = (100.0 - idle / total * 100.0).clamp(0.0, 100.0);
    Some((round1(busy), round1((user / total * 100.0).clamp(0.0, 100.0)), round1((system / total * 100.0).clamp(0.0, 100.0))))
}

/// The 1-minute load: `/proc/loadavg` (`0.52 0.58 …`) or macOS's
/// `sysctl -n vm.loadavg` (`{ 2.10 2.03 1.99 }`).
pub fn parse_load(text: &str) -> Option<f32> {
    text.split_whitespace().map(|word| word.trim_matches(|c| c == '{' || c == '}')).find(|word| !word.is_empty())?.parse::<f32>().ok().filter(|load| load.is_finite() && *load >= 0.0)
}

/// `/proc/meminfo`, in bytes: what is used, by cache, by buffers, and free.
pub fn parse_meminfo(text: &str) -> Option<(u64, Vec<MemorySegment>)> {
    let mut kb: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(key), Some(value)) = (parts.next(), parts.next())
            && let Ok(value) = value.parse::<u64>()
        {
            kb.insert(key.trim_end_matches(':'), value.saturating_mul(1024));
        }
    }
    let total = *kb.get("MemTotal")?;
    let free = kb.get("MemFree").copied().unwrap_or(0);
    let buffers = kb.get("Buffers").copied().unwrap_or(0);
    let cache = kb.get("Cached").copied().unwrap_or(0).saturating_add(kb.get("SReclaimable").copied().unwrap_or(0)).saturating_sub(kb.get("Shmem").copied().unwrap_or(0));
    let used = total.saturating_sub(free).saturating_sub(buffers).saturating_sub(cache);
    let segments = [("Used", used), ("Cache", cache), ("Buffers", buffers), ("Free", free)];
    Some((total, segments.into_iter().filter(|(_, bytes)| *bytes > 0).map(|(label, bytes)| MemorySegment { label: label.into(), bytes }).collect()))
}

/// macOS's `vm_stat`, in bytes: Active, Wired, Compressed, and the rest of
/// `total` as Free (inactive and cached pages among it, as Activity Monitor
/// counts them available).
pub fn parse_vm_stat(text: &str, total: u64) -> Option<Vec<MemorySegment>> {
    let page = text
        .lines()
        .next()
        .and_then(|head| head.split("page size of ").nth(1))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|size| size.parse::<u64>().ok())
        .unwrap_or(4096);
    let pages = |label: &str| -> Option<u64> {
        let line = text.lines().find(|line| line.trim_start().starts_with(label))?;
        line.rsplit(':').next()?.trim().trim_end_matches('.').parse::<u64>().ok()
    };
    let active = pages("Pages active")?.saturating_mul(page);
    let wired = pages("Pages wired down")?.saturating_mul(page);
    let compressed = pages("Pages occupied by compressor").unwrap_or(0).saturating_mul(page);
    let free = total.saturating_sub(active).saturating_sub(wired).saturating_sub(compressed);
    Some(
        [("Active", active), ("Wired", wired), ("Compressed", compressed), ("Free", free)]
            .into_iter()
            .map(|(label, bytes)| MemorySegment { label: label.into(), bytes })
            .collect(),
    )
}

/// macOS's `sysctl -n kern.memorystatus_vm_pressure_level`: 1, 2 or 4.
pub fn parse_pressure_level(text: &str) -> Option<String> {
    match text.trim() {
        "1" => Some("normal".into()),
        "2" => Some("warning".into()),
        "4" => Some("critical".into()),
        _ => None,
    }
}

/// macOS's `iostat -n0 -c2 -w1`: user and system shares over its last
/// second (its first line is since boot).
pub fn parse_iostat_cpu(text: &str) -> Option<(f32, f32, f32)> {
    let mut head: Option<Vec<&str>> = None;
    let mut last: Option<Vec<&str>> = None;
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.contains(&"us") && words.contains(&"sy") && words.contains(&"id") {
            head = Some(words);
        } else if head.is_some() && !words.is_empty() && words.iter().all(|word| word.parse::<f32>().is_ok()) {
            last = Some(words);
        }
    }
    let (head, last) = (head?, last?);
    let at = |name: &str| -> Option<f32> { last.get(head.iter().position(|word| *word == name)?)?.parse().ok() };
    let (user, system, idle) = (at("us")?, at("sy")?, at("id")?);
    Some((round1((100.0 - idle).clamp(0.0, 100.0)), user, system))
}

/// Whether a network interface is a machine's own link (Ethernet, Wi-Fi,
/// cellular), never loopback, a bridge, a tunnel or a container's pair:
/// those carry the same bytes again.
pub fn physical_interface(name: &str) -> bool {
    ["en", "eth", "wl", "ww"].iter().any(|prefix| name.starts_with(prefix))
}

/// `/proc/net/dev`: bytes received and sent by the physical interfaces.
pub fn parse_proc_net_dev(text: &str) -> Option<(u64, u64)> {
    let mut seen = false;
    let (mut rx, mut tx) = (0u64, 0u64);
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else { continue };
        if !physical_interface(name.trim()) {
            continue;
        }
        let fields: Vec<u64> = rest.split_whitespace().filter_map(|field| field.parse().ok()).collect();
        if fields.len() >= 9 {
            rx = rx.saturating_add(fields[0]);
            tx = tx.saturating_add(fields[8]);
            seen = true;
        }
    }
    seen.then_some((rx, tx))
}

/// macOS's `netstat -ibn`: bytes received and sent by the physical
/// interfaces, from their link rows (`<Link#n>`), read from the row's end
/// (a link row with no address has one column fewer).
pub fn parse_netstat_ibn(text: &str) -> Option<(u64, u64)> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next()?.split_whitespace().collect();
    let from_end = |name: &str| head.iter().position(|word| *word == name).map(|at| head.len() - at);
    let (ibytes, obytes) = (from_end("Ibytes")?, from_end("Obytes")?);
    let mut seen: HashMap<&str, (u64, u64)> = HashMap::new();
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < ibytes.max(obytes) || !words.get(2).is_some_and(|network| network.starts_with("<Link#")) || !physical_interface(words[0]) {
            continue;
        }
        let at = |back: usize| words.get(words.len() - back).and_then(|word| word.parse::<u64>().ok());
        if let (Some(rx), Some(tx)) = (at(ibytes), at(obytes)) {
            seen.insert(words[0], (rx, tx));
        }
    }
    (!seen.is_empty()).then(|| seen.values().fold((0u64, 0u64), |(rx, tx), (r, t)| (rx.saturating_add(*r), tx.saturating_add(*t))))
}

/// A number after `"key"=` or `"key" = ` in `ioreg`'s text.
fn ioreg_number(text: &str, key: &str) -> Option<u64> {
    let quoted = format!("\"{key}\"");
    let at = text.find(&quoted)? + quoted.len();
    let rest = text[at..].trim_start().strip_prefix('=')?.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn ioreg_text(text: &str, key: &str) -> Option<String> {
    let quoted = format!("\"{key}\"");
    let at = text.find(&quoted)? + quoted.len();
    let rest = text[at..].trim_start().strip_prefix('=')?.trim_start().strip_prefix('"')?;
    Some(rest.split('"').next()?.trim().to_owned()).filter(|name| !name.is_empty())
}

/// macOS's `ioreg -r -d 1 -w 0 -c IOAccelerator`: the GPU's busy share and
/// the memory it holds. None when it says no utilization.
pub fn parse_ioreg_gpu(text: &str) -> Option<GpuTelemetry> {
    let usage = ioreg_number(text, "Device Utilization %")?;
    let name = ioreg_text(text, "model").map_or_else(|| "GPU".to_owned(), |name| sanitize_name(&name));
    Some(GpuTelemetry {
        name,
        usage_pct: (usage as f32).clamp(0.0, 100.0),
        memory_used_bytes: ioreg_number(text, "In use system memory"),
        memory_total_bytes: None,
        history_pct: Vec::new(),
    })
}

/// `nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total
/// --format=csv,noheader,nounits`: the first GPU (memory in MiB).
pub fn parse_nvidia_smi(text: &str) -> Option<GpuTelemetry> {
    let line = text.lines().find(|line| !line.trim().is_empty())?;
    let fields: Vec<&str> = line.split(',').map(str::trim).collect();
    if fields.len() < 4 {
        return None;
    }
    let mib = |field: &str| field.parse::<u64>().ok().map(|mib| mib.saturating_mul(1024 * 1024));
    Some(GpuTelemetry { name: sanitize_name(fields[0]), usage_pct: fields[1].parse::<f32>().ok()?.clamp(0.0, 100.0), memory_used_bytes: mib(fields[2]), memory_total_bytes: mib(fields[3]), history_pct: Vec::new() })
}

/// macOS's `pmset -g batt`. None on a Mac with no battery.
pub fn parse_pmset_batt(text: &str) -> Option<BatteryTelemetry> {
    let on_ac = text.lines().next().is_some_and(|head| head.contains("AC Power"));
    let line = text.lines().find(|line| line.contains("InternalBattery"))?;
    let after = line.split_once(')').map_or(line, |(_, rest)| rest);
    let mut parts = after.split(';').map(str::trim);
    let charge = parts.next()?.trim_end_matches('%').trim().parse::<f32>().ok()?;
    let state = parts.next().unwrap_or("").to_ascii_lowercase();
    let rest = parts.next().unwrap_or("");
    let charging = state == "charging" || state == "finishing charge";
    let time_remaining_mins = rest.split_whitespace().next().and_then(|clock| {
        let (h, m) = clock.split_once(':')?;
        let mins = h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?;
        (mins > 0).then_some(mins)
    });
    Some(BatteryTelemetry { charge_pct: charge.clamp(0.0, 100.0), charging, power_source: if on_ac || state == "charged" || state.contains("ac attached") { "ac".into() } else { "battery".into() }, time_remaining_mins, health_pct: None })
}

/// macOS's `ioreg -r -c AppleSmartBattery`: what the battery holds now of
/// what it held new.
pub fn parse_ioreg_battery_health(text: &str) -> Option<f32> {
    let max = ioreg_number(text, "AppleRawMaxCapacity").or_else(|| ioreg_number(text, "NominalChargeCapacity"))?;
    let design = ioreg_number(text, "DesignCapacity").filter(|design| *design > 0)?;
    Some(round1((max as f32 / design as f32 * 100.0).clamp(0.0, 100.0)))
}

/// A Linux battery from `/sys/class/power_supply`: its files read by
/// `read` (a file's text by its name), and whether mains power is on.
pub fn linux_battery(read: impl Fn(&str) -> Option<String>, on_mains: Option<bool>) -> Option<BatteryTelemetry> {
    let number = |file: &str| read(file).and_then(|text| text.trim().parse::<f64>().ok());
    let charge = number("capacity")? as f32;
    let status = read("status").unwrap_or_default().trim().to_ascii_lowercase();
    let charging = status == "charging";
    let (now, full, design, rate) = match number("energy_full") {
        Some(full) => (number("energy_now"), Some(full), number("energy_full_design"), number("power_now")),
        None => (number("charge_now"), number("charge_full"), number("charge_full_design"), number("current_now")),
    };
    let health_pct = match (full, design) {
        (Some(full), Some(design)) if design > 0.0 => Some(round1((full / design * 100.0).clamp(0.0, 100.0) as f32)),
        _ => None,
    };
    let time_remaining_mins = match (status.as_str(), now, full, rate) {
        ("discharging", Some(now), _, Some(rate)) if rate > 0.0 => Some((now / rate * 60.0).round() as u32),
        ("charging", Some(now), Some(full), Some(rate)) if rate > 0.0 && full > now => Some(((full - now) / rate * 60.0).round() as u32),
        _ => None,
    }
    .filter(|mins| *mins > 0);
    let on_ac = on_mains.unwrap_or(status != "discharging");
    Some(BatteryTelemetry { charge_pct: charge.clamp(0.0, 100.0), charging, power_source: if on_ac { "ac".into() } else { "battery".into() }, time_remaining_mins, health_pct })
}

// --------------------------------------------------------------------------
// The OS itself
// --------------------------------------------------------------------------

/// Samples this machine: `sysinfo` for CPU, memory and processes, the OS's
/// own texts for the rest.
pub struct SystemCollector {
    system: sysinfo::System,
    primed: bool,
    cpu_times: Option<CpuTimes>,
    net: Option<(Instant, u64, u64)>,
    /// The battery's health changes over months: read once a run.
    battery_health: Option<Option<f32>>,
    /// Whether `nvidia-smi` answered (unasked yet: `None`).
    nvidia: Option<bool>,
}

impl Default for SystemCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemCollector {
    pub fn new() -> Self {
        Self { system: sysinfo::System::new(), primed: false, cpu_times: None, net: None, battery_health: None, nvidia: None }
    }

    fn refresh(&mut self) {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        // Each process's name, executable, memory and CPU: never its
        // command line nor its environment.
        self.system.refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new().with_cpu().with_memory().with_exe(UpdateKind::OnlyIfNotSet));
    }

    fn processes(&self) -> Vec<ProcInfo> {
        self.system
            .processes()
            .values()
            // A thread is listed beside its process on Linux: counted once.
            .filter(|process| process.thread_kind().is_none())
            .map(|process| ProcInfo { name: process.name().to_string_lossy().into_owned(), exe: process.exe().map(Path::to_path_buf), bytes: process.memory(), cpu_pct: process.cpu_usage() })
            .collect()
    }

    fn cpu(&mut self) -> Option<CpuTelemetry> {
        let cpus = self.system.cpus();
        if cpus.is_empty() {
            return None;
        }
        let cores = u32::try_from(cpus.len()).unwrap_or(u32::MAX);
        let mean = cpus.iter().map(sysinfo::Cpu::cpu_usage).sum::<f32>() / cpus.len() as f32;
        let mut cpu = CpuTelemetry { usage_pct: round1(mean.clamp(0.0, 100.0)), cores, load_1m: load_1m(), ..CpuTelemetry::default() };
        if let Some((busy, user, system)) = self.cpu_split() {
            cpu.usage_pct = busy;
            cpu.user_pct = Some(user);
            cpu.system_pct = Some(system);
        }
        Some(cpu)
    }

    #[cfg(target_os = "linux")]
    fn cpu_split(&mut self) -> Option<(f32, f32, f32)> {
        let now = parse_proc_stat(&std::fs::read_to_string("/proc/stat").ok()?)?;
        let before = self.cpu_times.replace(now)?;
        cpu_split(before, now)
    }

    #[cfg(target_os = "macos")]
    fn cpu_split(&mut self) -> Option<(f32, f32, f32)> {
        let _ = self.cpu_times;
        parse_iostat_cpu(&run("iostat", &["-n0", "-c2", "-w1"])?)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn cpu_split(&mut self) -> Option<(f32, f32, f32)> {
        let _ = self.cpu_times;
        None
    }

    fn memory(&self) -> Option<MemoryTelemetry> {
        let total = self.system.total_memory();
        if total == 0 {
            return None;
        }
        let used = self.system.used_memory().min(total);
        #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(unused_mut))]
        let mut memory = MemoryTelemetry { used_bytes: used, total_bytes: total, used_pct: pct_of(used, total), ..MemoryTelemetry::default() };
        #[cfg(target_os = "linux")]
        if let Some((_, breakdown)) = std::fs::read_to_string("/proc/meminfo").ok().as_deref().and_then(parse_meminfo) {
            memory.breakdown = breakdown;
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(breakdown) = run("vm_stat", &[]).and_then(|text| parse_vm_stat(&text, total)) {
                memory.breakdown = breakdown;
            }
            memory.pressure = run("sysctl", &["-n", "kern.memorystatus_vm_pressure_level"]).and_then(|text| parse_pressure_level(&text));
        }
        Some(memory)
    }

    fn gpu(&mut self) -> Option<GpuTelemetry> {
        #[cfg(target_os = "macos")]
        {
            let _ = self.nvidia;
            run("ioreg", &["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"]).and_then(|text| parse_ioreg_gpu(&text))
        }
        #[cfg(not(target_os = "macos"))]
        {
            if self.nvidia == Some(false) {
                return linux_amd_gpu();
            }
            let said = run("nvidia-smi", &["--query-gpu=name,utilization.gpu,memory.used,memory.total", "--format=csv,noheader,nounits"]).and_then(|text| parse_nvidia_smi(&text));
            self.nvidia = Some(said.is_some());
            said.or_else(linux_amd_gpu)
        }
    }

    fn network(&mut self) -> Option<NetworkTelemetry> {
        let (rx, tx) = net_counters()?;
        let now = Instant::now();
        let (at, rx0, tx0) = self.net.replace((now, rx, tx))?;
        let secs = now.duration_since(at).as_secs_f64();
        if secs <= 0.0 {
            return None;
        }
        let rate = |now: u64, before: u64| (now.saturating_sub(before) as f64 / secs).round() as u64;
        Some(NetworkTelemetry { rx_bytes_per_sec: rate(rx, rx0), tx_bytes_per_sec: rate(tx, tx0), history_rx: Vec::new(), history_tx: Vec::new() })
    }

    fn battery(&mut self) -> Option<BatteryTelemetry> {
        #[cfg(target_os = "macos")]
        {
            let mut battery = run("pmset", &["-g", "batt"]).and_then(|text| parse_pmset_batt(&text))?;
            let health = *self.battery_health.get_or_insert_with(|| run("ioreg", &["-r", "-c", "AppleSmartBattery"]).and_then(|text| parse_ioreg_battery_health(&text)));
            battery.health_pct = health;
            Some(battery)
        }
        #[cfg(target_os = "linux")]
        {
            let _ = self.battery_health;
            linux_power_supply()
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = self.battery_health;
            None
        }
    }
}

impl Collect for SystemCollector {
    fn sample(&mut self) -> Sample {
        if !self.primed {
            // CPU and network are the change since a look before: the
            // first look has none, so one is taken a moment before it.
            self.refresh();
            let _ = self.cpu_split_prime();
            let _ = self.network();
            std::thread::sleep(PRIME);
            self.primed = true;
        }
        self.refresh();
        let total = self.system.total_memory();
        let (memory_by_app, apps_cpu) = fold_apps(self.processes(), total);
        let telemetry = MachineTelemetry {
            sampled_at_ms: crate_now_ms(),
            interval_ms: TELEMETRY_INTERVAL_MS,
            os: pill_files::volumes::os_name().into(),
            cpu: self.cpu(),
            memory: self.memory(),
            gpu: self.gpu(),
            disk: startup_disk(),
            network: self.network(),
            battery: self.battery(),
            memory_by_app,
            power_by_app: Vec::new(),
        };
        Sample { telemetry, apps_cpu }
    }
}

impl SystemCollector {
    /// The first look at `/proc/stat` (Linux): kept for the next.
    fn cpu_split_prime(&mut self) -> Option<()> {
        #[cfg(target_os = "linux")]
        {
            self.cpu_times = parse_proc_stat(&std::fs::read_to_string("/proc/stat").ok()?);
        }
        Some(())
    }
}

fn crate_now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// A short OS command's output, or None (it is missing, it failed, or it
/// ran past a few seconds). Never a shell: its arguments as given.
#[cfg(unix)]
fn run(program: &str, args: &[&str]) -> Option<String> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::process::spawn_std(&mut command).ok()?;
    // Read beside the wait, so a long output never fills the pipe and stalls it.
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let reading = std::thread::Builder::new().name("pill-telemetry-cmd".into()).spawn(move || {
        let mut out = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut out).ok().map(|_| out)
    });
    let Ok(reader) = reading else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let until = Instant::now() + Duration::from_secs(4);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let out = reader.join().ok().flatten();
    if ok { out } else { None }
}

#[cfg(not(unix))]
fn run(_program: &str, _args: &[&str]) -> Option<String> {
    None
}

fn load_1m() -> Option<f32> {
    #[cfg(target_os = "linux")]
    {
        parse_load(&std::fs::read_to_string("/proc/loadavg").ok()?)
    }
    #[cfg(target_os = "macos")]
    {
        parse_load(&run("sysctl", &["-n", "vm.loadavg"])?)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

fn net_counters() -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        parse_proc_net_dev(&std::fs::read_to_string("/proc/net/dev").ok()?)
    }
    #[cfg(target_os = "macos")]
    {
        parse_netstat_ibn(&run("netstat", &["-ibn"])?)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// An AMD GPU's busy share from sysfs, where the kernel says it.
#[cfg(not(target_os = "macos"))]
fn linux_amd_gpu() -> Option<GpuTelemetry> {
    #[cfg(target_os = "linux")]
    {
        let cards = std::fs::read_dir("/sys/class/drm").ok()?;
        for card in cards.flatten() {
            let device = card.path().join("device");
            let Some(busy) = std::fs::read_to_string(device.join("gpu_busy_percent")).ok().and_then(|text| text.trim().parse::<f32>().ok()) else { continue };
            let bytes = |file: &str| std::fs::read_to_string(device.join(file)).ok().and_then(|text| text.trim().parse::<u64>().ok());
            return Some(GpuTelemetry { name: "AMD GPU".into(), usage_pct: busy.clamp(0.0, 100.0), memory_used_bytes: bytes("mem_info_vram_used"), memory_total_bytes: bytes("mem_info_vram_total"), history_pct: Vec::new() });
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
fn linux_power_supply() -> Option<BatteryTelemetry> {
    let supplies: Vec<std::path::PathBuf> = std::fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|entry| entry.path()).collect();
    let kind = |dir: &Path| std::fs::read_to_string(dir.join("type")).unwrap_or_default().trim().to_owned();
    let on_mains = supplies.iter().filter(|dir| kind(dir) == "Mains").map(|dir| std::fs::read_to_string(dir.join("online")).is_ok_and(|text| text.trim() == "1")).reduce(|a, b| a || b);
    let battery = supplies.iter().find(|dir| kind(dir) == "Battery" && !std::fs::read_to_string(dir.join("scope")).is_ok_and(|scope| scope.trim() == "Device"))?;
    linux_battery(|file| std::fs::read_to_string(battery.join(file)).ok(), on_mains)
}

/// The startup disk's space: where its data is (macOS keeps it apart from
/// the sealed system volume).
fn startup_disk() -> Option<DiskTelemetry> {
    #[cfg(unix)]
    {
        let data = Path::new("/System/Volumes/Data");
        let at = if cfg!(target_os = "macos") && data.is_dir() { data } else { Path::new("/") };
        let (total, available) = space(at)?;
        if total == 0 {
            return None;
        }
        let used = total.saturating_sub(available);
        Some(DiskTelemetry {
            volume_name: if cfg!(target_os = "macos") { "Startup disk".into() } else { "System".into() },
            mount_point: "/".into(),
            used_bytes: used,
            total_bytes: total,
            used_pct: pct_of(used, total),
            available_bytes: available,
        })
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// A volume's size and what is free, in bytes: from `statfs` on macOS
/// (whose block counts are 64-bit there), `statvfs` elsewhere.
#[cfg(target_os = "macos")]
fn space(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let at = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed `statfs` is a valid value to fill.
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: a path in a live C string and a `statfs` to fill.
    if unsafe { libc::statfs(at.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let unit = stat.f_bsize as u64;
    Some((stat.f_blocks.saturating_mul(unit), stat.f_bavail.saturating_mul(unit)))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn space(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let at = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed `statvfs` is a valid value to fill.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a path in a live C string and a `statvfs` to fill.
    if unsafe { libc::statvfs(at.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let unit = if stat.f_frsize > 0 { stat.f_frsize as u64 } else { stat.f_bsize as u64 };
    Some(((stat.f_blocks as u64).saturating_mul(unit), (stat.f_bavail as u64).saturating_mul(unit)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn helpers_fold_into_the_app_they_serve() {
        let chrome = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/131.0/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)";
        assert_eq!(app_name("Google Chrome Helper (Renderer)", Some(Path::new(chrome))), "Google Chrome");
        // By name alone, with no path to read.
        assert_eq!(app_name("Google Chrome Helper (Renderer)", None), "Google Chrome");
        assert_eq!(app_name("Google Chrome Helper (GPU)", None), "Google Chrome");
        assert_eq!(app_name("Google Chrome Helper", None), "Google Chrome");
        assert_eq!(app_name("Code Helper", None), "Visual Studio Code");
        assert_eq!(app_name("Code Helper (Plugin)", None), "Visual Studio Code");
        assert_eq!(app_name("Code Helper (Renderer)", Some(Path::new("/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Renderer).app/Contents/MacOS/Code Helper (Renderer)"))), "Visual Studio Code");
        assert_eq!(app_name("Slack Helper (Renderer)", None), "Slack");
        assert_eq!(app_name("Electron", Some(Path::new("/Applications/Slack.app/Contents/MacOS/Slack"))), "Slack");
        // Linux: the executable's own name (a process's is cut to 15), and
        // a browser's content processes said as the browser.
        assert_eq!(app_name("chrome", Some(Path::new("/opt/google/chrome/chrome"))), "Google Chrome");
        assert_eq!(app_name("Isolated Web Co", None), "Firefox");
        assert_eq!(app_name("code", Some(Path::new("/usr/share/code/code"))), "Visual Studio Code");
        assert_eq!(app_name("pill-node", Some(Path::new("/usr/local/bin/pill-node"))), "pill-node");
        assert_eq!(app_name("rust-analyzer-p", Some(Path::new("/home/ana/.cargo/bin/rust-analyzer-proc-macro-srv"))), "rust-analyzer-proc-macro-srv");
        assert_eq!(app_name("Code - Insiders Helper", Some(Path::new("/Applications/Visual Studio Code - Insiders.app/Contents/Frameworks/Code - Insiders Helper.app/Contents/MacOS/Code - Insiders Helper"))), "Visual Studio Code - Insiders");
        assert_eq!(app_name("Code - Insiders Helper (Renderer)", None), "Visual Studio Code - Insiders");
        // Windows.
        assert_eq!(app_name("Code.exe", None), "Visual Studio Code");
        // Nothing to say: Other, never an empty row.
        assert_eq!(app_name("", None), "Other");
    }

    /// A name is said alone: never a path, an argument, a flag's value or a
    /// title a process set for itself.
    #[test]
    fn a_name_never_carries_arguments_paths_or_secrets() {
        for (raw, want) in [
            ("python3 --api-key=sk-live-123 serve", "python3"),
            ("node /srv/app/server.js --token=ghp_abc", "node"),
            ("postgres: ana secrets_db 10.0.0.2(5432) idle", "postgres"),
            ("sshd: ana@pts/0", "sshd"),
            ("/usr/bin/ruby", "ruby"),
            ("worker\nTOKEN=abc", "worker"),
            ("app PASSWORD=hunter2", "app PASSWORD"),
        ] {
            let said = sanitize_name(raw);
            assert_eq!(said, want, "{raw:?}");
            for secret in ["sk-live", "ghp_", "secrets_db", "hunter2", "/srv", "TOKEN"] {
                assert!(!said.contains(secret), "{raw:?} said {said:?}");
            }
        }
        assert!(sanitize_name(&"x".repeat(200)).chars().count() <= APP_NAME_CHARS_MOST);
        // Folded apps say only names: no path reaches what is sent.
        let (memory, cpu) = fold_apps(
            [
                ProcInfo { name: "Google Chrome Helper (Renderer)".into(), exe: Some(PathBuf::from("/Applications/Google Chrome.app/Contents/Frameworks/x/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)")), bytes: 300, cpu_pct: 10.0 },
                ProcInfo { name: "python3 --api-key=sk-live-123".into(), exe: Some(PathBuf::from("/home/ana/.venv/bin/python3")), bytes: 200, cpu_pct: 5.0 },
            ],
            1000,
        );
        let said = serde_json::to_string(&(memory, cpu.iter().map(|app| app.app_name.clone()).collect::<Vec<_>>())).unwrap();
        for leak in ["/", "sk-live", "api-key", ".venv", "Contents"] {
            assert!(!said.contains(leak), "{said}");
        }
    }

    #[test]
    fn apps_are_folded_counted_and_ranked() {
        let p = |name: &str, bytes: u64, cpu: f32| ProcInfo { name: name.into(), exe: None, bytes, cpu_pct: cpu };
        let mut procs = vec![p("Google Chrome", 800, 2.0), p("Google Chrome Helper (Renderer)", 1200, 30.0), p("Google Chrome Helper (GPU)", 500, 8.0), p("Code Helper", 900, 1.0), p("Code Helper (Plugin)", 100, 40.0), p("kernel_task", 0, 3.0)];
        for i in 0..20 {
            procs.push(p(&format!("tool{i}"), 10 + i, 0.0));
        }
        let (memory, cpu) = fold_apps(procs, 10_000);
        assert_eq!(memory.len(), TELEMETRY_APPS);
        assert_eq!(memory[0], AppUsageRow { app_name: "Google Chrome".into(), bytes: 2500, pct: 25.0, process_count: 3 });
        assert_eq!((memory[1].app_name.as_str(), memory[1].bytes, memory[1].process_count), ("Visual Studio Code", 1000, 2));
        // An app with no memory is no memory row, but its CPU still counts.
        assert!(!memory.iter().any(|row| row.app_name == "kernel_task"));
        assert_eq!(cpu[0], AppCpu { app_name: "Visual Studio Code".into(), cpu_pct: 41.0, process_count: 2 });
        assert_eq!(cpu[1].app_name, "Google Chrome");
        assert!(cpu.iter().any(|app| app.app_name == "kernel_task"));
    }

    #[test]
    fn a_ring_keeps_the_newest_and_lets_the_oldest_go() {
        let mut ring = Ring::new(3);
        assert!(ring.is_empty());
        for value in 1..=5u8 {
            ring.push(value);
        }
        assert_eq!(ring.to_vec(), vec![3, 4, 5]);
        assert_eq!(ring.len(), 3);
        let mut minute = Ring::new(TELEMETRY_HISTORY);
        for value in 0..(TELEMETRY_HISTORY as u64 * 2) {
            minute.push(value);
        }
        assert_eq!(minute.len(), TELEMETRY_HISTORY);
        assert_eq!(minute.to_vec().first(), Some(&(TELEMETRY_HISTORY as u64)));
        ring.clear();
        assert!(ring.is_empty());
    }

    /// A collector that counts its samples and says a CPU share that climbs.
    struct Counting(Arc<AtomicUsize>);

    impl Collect for Counting {
        fn sample(&mut self) -> Sample {
            let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
            let telemetry = MachineTelemetry {
                os: "linux".into(),
                cpu: Some(CpuTelemetry { usage_pct: n as f32, cores: 4, ..CpuTelemetry::default() }),
                network: Some(NetworkTelemetry { rx_bytes_per_sec: n as u64, ..NetworkTelemetry::default() }),
                ..MachineTelemetry::default()
            };
            Sample { telemetry, apps_cpu: vec![AppCpu { app_name: "Busy".into(), cpu_pct: 50.0, process_count: 2 }, AppCpu { app_name: "Idle".into(), cpu_pct: 0.0, process_count: 1 }] }
        }
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < until, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Nothing is sampled until a read; reads keep it going with its
    /// history; with no read for its idle time it stops, and spends nothing.
    #[test]
    fn the_sampler_runs_only_while_read_and_pauses_when_idle() {
        let count = Arc::new(AtomicUsize::new(0));
        let made = count.clone();
        let sampler = Sampler::new(Duration::from_millis(10), Duration::from_millis(150), move || Box::new(Counting(made.clone())));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(count.load(Ordering::SeqCst), 0, "nothing sampled before a read");
        assert!(!sampler.is_running());

        let first = sampler.read(Duration::from_secs(2)).expect("a first sample");
        assert!(sampler.is_running());
        assert!(first.cpu.as_ref().is_some_and(|cpu| !cpu.history_pct.is_empty()), "{first:?}");
        // Read again while it samples: the history grows.
        wait_until("a few samples more", || count.load(Ordering::SeqCst) >= 4);
        let later = sampler.read(Duration::from_secs(2)).expect("a sample");
        assert!(later.cpu.as_ref().is_some_and(|cpu| cpu.history_pct.len() >= 3), "{later:?}");
        assert_eq!(later.network.as_ref().map(|net| net.history_rx.len()), later.cpu.as_ref().map(|cpu| cpu.history_pct.len()));
        // Power: the busy app ranked, an app with no CPU in its minute left out.
        assert_eq!(later.power_by_app.iter().map(|row| row.app_name.as_str()).collect::<Vec<_>>(), ["Busy"]);
        assert_eq!(later.power_by_app[0].energy_score, 50.0);

        // No read: it stops by itself, and samples no more.
        wait_until("the sampler pauses", || !sampler.is_running());
        let stopped_at = count.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(count.load(Ordering::SeqCst), stopped_at, "a paused sampler samples nothing");

        // A read starts it again, its history begun anew: its first point is
        // the first sample after the pause, none from before it.
        let again = sampler.read(Duration::from_secs(2)).expect("a sample after the pause");
        assert_eq!(again.cpu.as_ref().and_then(|cpu| cpu.history_pct.first()).map(|first| usize::from(*first)), Some(stopped_at + 1));
        assert!(sampler.is_running());
    }

    /// An app let go after an idle minute that bursts once is scored on the
    /// whole minute, never on its one point: 50% once in 30 samples is ~1.7.
    #[test]
    fn a_burst_after_an_idle_minute_scores_over_the_minute() {
        let mut histories = Histories::new();
        let quiet = || Sample { telemetry: MachineTelemetry::default(), apps_cpu: vec![AppCpu { app_name: "Steady".into(), cpu_pct: 1.0, process_count: 1 }] };
        for _ in 0..TELEMETRY_HISTORY {
            histories.take(quiet());
        }
        let mut burst = quiet();
        burst.apps_cpu.push(AppCpu { app_name: "Burst".into(), cpu_pct: 50.0, process_count: 3 });
        let telemetry = histories.take(burst);
        let row = telemetry.power_by_app.iter().find(|row| row.app_name == "Burst").expect("the burst is ranked");
        assert_eq!((row.cpu_pct, row.energy_score), (50.0, 1.7), "{row:?}");
        // One there all along keeps its own mean.
        assert_eq!(telemetry.power_by_app.iter().find(|row| row.app_name == "Steady").map(|row| row.energy_score), Some(1.0));
    }

    /// A sampler paused for idle lets its collector go: the next run makes
    /// a new one, primed afresh, never measuring across the gap.
    #[test]
    fn a_paused_sampler_starts_again_with_a_new_collector() {
        let made = Arc::new(AtomicUsize::new(0));
        let count = Arc::new(AtomicUsize::new(0));
        let (m, c) = (made.clone(), count.clone());
        let sampler = Sampler::new(Duration::from_millis(10), Duration::from_millis(80), move || {
            m.fetch_add(1, Ordering::SeqCst);
            Box::new(Counting(c.clone()))
        });
        sampler.read(Duration::from_secs(2)).expect("a first sample");
        assert_eq!(made.load(Ordering::SeqCst), 1);
        wait_until("the sampler pauses", || !sampler.is_running());
        assert!(sampler.lock().collector.is_none(), "the collector is let go while paused");
        sampler.read(Duration::from_secs(2)).expect("a sample after the pause");
        assert_eq!(made.load(Ordering::SeqCst), 2, "a new collector for the new run");
    }

    /// A collector that panics on its first sample, then samples as
    /// [`Counting`] does.
    struct PanicsOnce(Arc<AtomicUsize>);

    impl Collect for PanicsOnce {
        fn sample(&mut self) -> Sample {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("a collector that fails once");
            }
            Counting(Arc::new(AtomicUsize::new(0))).sample()
        }
    }

    /// A run whose collector panicked ends as a run (not running, readers
    /// woken), and the next read starts a new one that answers.
    #[test]
    fn a_read_after_a_panicked_run_starts_again() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let sampler = Sampler::new(Duration::from_millis(10), Duration::from_secs(30), move || Box::new(PanicsOnce(c.clone())));
        let first = sampler.read(Duration::from_secs(2));
        assert!(first.is_none(), "{first:?}");
        wait_until("the panicked run ends", || !sampler.is_running());
        let again = sampler.read(Duration::from_secs(2)).expect("a new run answers");
        assert!(again.cpu.is_some());
        assert!(sampler.is_running());
    }

    /// A minute's history holds at most [`TELEMETRY_HISTORY`] points.
    #[test]
    fn histories_hold_a_minute() {
        let count = Arc::new(AtomicUsize::new(0));
        let mut collector = Counting(count);
        let mut histories = Histories::new();
        let mut last = MachineTelemetry::default();
        for _ in 0..(TELEMETRY_HISTORY + 15) {
            last = histories.take(collector.sample());
        }
        let cpu = last.cpu.unwrap();
        assert_eq!(cpu.history_pct.len(), TELEMETRY_HISTORY);
        assert_eq!(cpu.history_pct.last(), Some(&45));
        assert_eq!(cpu.history_pct.first(), Some(&16));
    }

    #[test]
    fn proc_stat_says_busy_user_and_system() {
        let before = parse_proc_stat("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4\n").unwrap();
        let now = parse_proc_stat("cpu  160 0 70 880 70 10 10 0 0 0\n").unwrap();
        let (busy, user, system) = cpu_split(before, now).unwrap();
        // 200 ticks: 60 user, 40 system (20 + 10 irq + 10 softirq), 100 idle.
        assert_eq!((busy, user, system), (50.0, 30.0, 20.0));
        assert!(cpu_split(now, now).is_none(), "no time between them");
        assert!(parse_proc_stat("intr 1 2 3").is_none());
    }

    #[test]
    fn load_reads_on_linux_and_macos() {
        assert_eq!(parse_load("0.52 0.58 0.59 1/1234 5678\n"), Some(0.52));
        assert_eq!(parse_load("{ 2.10 2.03 1.99 }\n"), Some(2.10));
        assert_eq!(parse_load(""), None);
    }

    #[test]
    fn meminfo_says_used_cache_buffers_and_free() {
        let text = "MemTotal:       16000 kB\nMemFree:         2000 kB\nMemAvailable:    9000 kB\nBuffers:          500 kB\nCached:          6000 kB\nSReclaimable:     700 kB\nShmem:            200 kB\n";
        let (total, segments) = parse_meminfo(text).unwrap();
        assert_eq!(total, 16000 * 1024);
        let by: HashMap<&str, u64> = segments.iter().map(|s| (s.label.as_str(), s.bytes / 1024)).collect();
        assert_eq!(by["Cache"], 6500);
        assert_eq!(by["Buffers"], 500);
        assert_eq!(by["Free"], 2000);
        assert_eq!(by["Used"], 16000 - 2000 - 500 - 6500);
        assert_eq!(segments.iter().map(|s| s.bytes).sum::<u64>(), total);
    }

    #[test]
    fn vm_stat_says_active_wired_compressed_and_free() {
        let text = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                               12000.\nPages active:                            600000.\nPages inactive:                          580000.\nPages speculative:                        10000.\nPages throttled:                              0.\nPages wired down:                        200000.\nPages purgeable:                          30000.\n\"Translation faults\":                 123456789.\nPages occupied by compressor:            150000.\n";
        let total = 64 * 1024 * 1024 * 1024u64;
        let segments = parse_vm_stat(text, total).unwrap();
        let by: HashMap<&str, u64> = segments.iter().map(|s| (s.label.as_str(), s.bytes)).collect();
        assert_eq!(by["Active"], 600_000 * 16384);
        assert_eq!(by["Wired"], 200_000 * 16384);
        assert_eq!(by["Compressed"], 150_000 * 16384);
        assert_eq!(segments.iter().map(|s| s.bytes).sum::<u64>(), total);
        assert_eq!(segments.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["Active", "Wired", "Compressed", "Free"]);
        assert!(parse_vm_stat("nothing", total).is_none());
        assert_eq!(parse_pressure_level("1\n").as_deref(), Some("normal"));
        assert_eq!(parse_pressure_level("4").as_deref(), Some("critical"));
        assert_eq!(parse_pressure_level("7"), None);
    }

    #[test]
    fn iostat_says_the_last_second() {
        let text = "              cpu    load average\n    us  sy  id   1m   5m   15m\n     6   3  91  2.10 2.03 1.99\n    28  14  58  2.10 2.03 1.99\n";
        assert_eq!(parse_iostat_cpu(text), Some((42.0, 28.0, 14.0)));
        assert_eq!(parse_iostat_cpu("nothing here"), None);
    }

    #[test]
    fn network_counts_only_physical_links() {
        let linux = "Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo: 9999999 100 0 0 0 0 0 0 9999999 100 0 0 0 0 0 0\n  eth0: 1000 10 0 0 0 0 0 0 400 4 0 0 0 0 0 0\nwlp2s0: 500 5 0 0 0 0 0 0 100 1 0 0 0 0 0 0\ndocker0: 77777 1 0 0 0 0 0 0 77777 1 0 0 0 0 0 0\nveth12: 88888 1 0 0 0 0 0 0 88888 1 0 0 0 0 0 0\n";
        assert_eq!(parse_proc_net_dev(linux), Some((1500, 500)));
        let mac = "Name       Mtu   Network       Address            Ipkts Ierrs     Ibytes    Opkts Oerrs     Obytes  Coll\nlo0        16384 <Link#1>                        111     0     999999      111     0     999999     0\nlo0        16384 127           127.0.0.1         111     -     999999      111     -     999999     -\nen0        1500  <Link#11>   aa:bb:cc:dd:ee:ff  5000     0    7000000     3000     0    2000000     0\nen0        1500  192.168.1     192.168.1.20     5000     -    7000000     3000     -    2000000     -\nen5        1500  <Link#14>                         10     0       1000        5     0        200     0\nutun3      1380  <Link#20>                       900     0    5555555      900     0    5555555     0\n";
        assert_eq!(parse_netstat_ibn(mac), Some((7_001_000, 2_000_200)));
        assert!(physical_interface("en0") && physical_interface("eth1") && physical_interface("wlan0"));
        assert!(!physical_interface("lo0") && !physical_interface("utun3") && !physical_interface("veth9") && !physical_interface("docker0") && !physical_interface("tailscale0"));
    }

    #[test]
    fn gpus_read_from_ioreg_and_nvidia_smi() {
        let ioreg = "+-o AGXAcceleratorG14X  <class AGXAcceleratorG14X, id 0x1000004b1>\n    {\n      \"model\" = \"Apple M3 Max\"\n      \"PerformanceStatistics\" = {\"In use system memory (driver)\"=0,\"Alloc system memory\"=2306867200,\"Tiler Utilization %\"=7,\"Renderer Utilization %\"=11,\"Device Utilization %\"=12,\"In use system memory\"=897155072}\n    }\n";
        let gpu = parse_ioreg_gpu(ioreg).unwrap();
        assert_eq!((gpu.name.as_str(), gpu.usage_pct, gpu.memory_used_bytes), ("Apple M3 Max", 12.0, Some(897_155_072)));
        assert!(parse_ioreg_gpu("+-o IOService\n").is_none(), "no utilization: no GPU card");
        let nvidia = parse_nvidia_smi("NVIDIA GeForce RTX 4090, 37, 5120, 24564\n").unwrap();
        assert_eq!((nvidia.name.as_str(), nvidia.usage_pct, nvidia.memory_total_bytes), ("NVIDIA GeForce RTX 4090", 37.0, Some(24_564 * 1024 * 1024)));
        assert!(parse_nvidia_smi("").is_none());
    }

    #[test]
    fn batteries_read_from_pmset_ioreg_and_sysfs() {
        let charging = parse_pmset_batt("Now drawing from 'AC Power'\n -InternalBattery-0 (id=12345)\t87%; charging; 1:02 remaining present: true\n").unwrap();
        assert_eq!((charging.charge_pct, charging.charging, charging.power_source.as_str(), charging.time_remaining_mins), (87.0, true, "ac", Some(62)));
        let draining = parse_pmset_batt("Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t54%; discharging; 5:12 remaining present: true\n").unwrap();
        assert_eq!((draining.charging, draining.power_source.as_str(), draining.time_remaining_mins), (false, "battery", Some(312)));
        let estimating = parse_pmset_batt("Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t54%; discharging; (no estimate) present: true\n").unwrap();
        assert_eq!(estimating.time_remaining_mins, None);
        let full = parse_pmset_batt("Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining present: true\n").unwrap();
        assert_eq!((full.charging, full.power_source.as_str(), full.time_remaining_mins), (false, "ac", None));
        // A desktop Mac: no battery, no card.
        assert!(parse_pmset_batt("Now drawing from 'AC Power'\n").is_none());
        assert_eq!(parse_ioreg_battery_health("  \"AppleRawMaxCapacity\" = 4592\n  \"DesignCapacity\" = 5103\n"), Some(90.0));

        let files: HashMap<&str, &str> = [("capacity", "71\n"), ("status", "Discharging\n"), ("energy_now", "35000000"), ("energy_full", "48000000"), ("energy_full_design", "57000000"), ("power_now", "10500000")].into_iter().collect();
        let battery = linux_battery(|file| files.get(file).map(|text| (*text).to_owned()), Some(false)).unwrap();
        assert_eq!((battery.charge_pct, battery.charging, battery.power_source.as_str(), battery.time_remaining_mins, battery.health_pct), (71.0, false, "battery", Some(200), Some(84.2)));
        assert!(linux_battery(|_| None, None).is_none(), "a server: no battery");
    }

    /// pill-node's own sampler on the machine this runs on, read as the
    /// page reads it for a few seconds, its answer written to
    /// `PILL_TELEMETRY_DUMP` for the UI gate's pictures (Live-App-Only: a
    /// real machine's own telemetry, through the app's own page). Run by
    /// hand: `cargo test -p pill-node telemetry::tests::dump_live_telemetry
    /// -- --ignored`.
    #[test]
    #[ignore = "writes this machine's telemetry for the UI gate's pictures"]
    fn dump_live_telemetry() {
        let Ok(path) = std::env::var("PILL_TELEMETRY_DUMP") else { return };
        let sampler = Sampler::new(Duration::from_millis(u64::from(TELEMETRY_INTERVAL_MS)), Duration::from_millis(TELEMETRY_IDLE_MS), || Box::new(SystemCollector::new()));
        let mut last = None;
        for _ in 0..7 {
            last = sampler.read(Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(2_000));
        }
        let telemetry = sampler.read(Duration::from_secs(8)).or(last).expect("this machine sampled");
        std::fs::write(&path, serde_json::to_string_pretty(&telemetry).unwrap()).unwrap();
        eprintln!("wrote {path}: {} cpu points, {} apps", telemetry.cpu.as_ref().map_or(0, |cpu| cpu.history_pct.len()), telemetry.memory_by_app.len());
    }

    /// The real machine this runs on: whatever it can say, sampled twice,
    /// says nothing of any process but its name.
    #[test]
    fn this_machine_samples_without_leaking_a_command_line() {
        let mut collector = SystemCollector::new();
        let sample = collector.sample();
        let telemetry = sample.telemetry;
        assert!(!telemetry.os.is_empty());
        let cpu = telemetry.cpu.expect("every machine has a CPU");
        assert!(cpu.cores >= 1 && (0.0..=100.0).contains(&cpu.usage_pct), "{cpu:?}");
        let memory = telemetry.memory.expect("and memory");
        assert!(memory.total_bytes > 0 && memory.used_bytes <= memory.total_bytes);
        assert!(!telemetry.memory_by_app.is_empty() && telemetry.memory_by_app.len() <= TELEMETRY_APPS);
        let said = serde_json::to_string(&telemetry.memory_by_app).unwrap() + &serde_json::to_string(&sample.apps_cpu.iter().map(|app| &app.app_name).collect::<Vec<_>>()).unwrap();
        assert!(!said.contains('/') && !said.contains("--"), "{said}");
    }
}
