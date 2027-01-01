//! The hub's sandbox reapers, warm bases and placement, driven through
//! their real types across seeded random schedules (TEAR-W12-FU2): the
//! ledger of sandboxes jobs made and `destroy_leftovers` at a start and
//! every so often; warm bases made, failed, put aside, retried and their
//! staging sandboxes reaped; and the placement scheduler's permits, pins
//! and exclusions.
//!
//! Each schedule is drawn from a fixed seed by a small generator of its
//! own, so a failure names its seed and the steps that led to it, and
//! replays. The provider is a stand-in plugin (a shell script) that keeps
//! each sandbox as a folder and notes what it was asked beside it.
//!
//! Run with `cargo test -p pill-hub --test sandbox_links sandbox_warm_reaper::`.

#[cfg(unix)]
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::Arc;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

#[cfg(unix)]
use pill_hub::keys::Keys;
use pill_hub::placement::{is_excluded, Ask, Grant, Out, Pace, Probe, Scheduler, Waiting, DEFAULT_FOLLOWUP_AT_ONCE, PER_THREAD_MAX_JOBS, PINNED_WAITS};
#[cfg(unix)]
use pill_hub::places::Places;
#[cfg(unix)]
use pill_hub::sandbox_warm::{Warm, WarmConfig};
#[cfg(unix)]
use pill_hub::sandboxes::{destroy_leftovers, Leased, Ledger, Sandboxes};
#[cfg(unix)]
use pill_hub::{Config, ManualClock};
use pill_proto::places::{JobCap, OverflowPolicy, ProviderJobLimits};
use pill_proto::sandbox_jobs::PlacementReason;
use pill_proto::{SandboxProvider, SandboxProviderId, Workspace};
use serde_json::json;

/// SplitMix64: a seeded generator of its own, so every schedule replays.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    /// An index into `weights`, drawn by weight.
    fn pick(&mut self, weights: &[u32]) -> usize {
        let total: u32 = weights.iter().sum();
        let mut at = self.next() % u64::from(total.max(1));
        for (i, w) in weights.iter().enumerate() {
            if at < u64::from(*w) {
                return i;
            }
            at -= u64::from(*w);
        }
        weights.len() - 1
    }
}

/// The steps a trial took, said when it fails.
struct Trace {
    what: &'static str,
    seed: u64,
    steps: Vec<String>,
}

impl Trace {
    fn new(what: &'static str, seed: u64) -> Trace {
        Trace { what, seed, steps: Vec::new() }
    }

    fn step(&mut self, step: String) {
        self.steps.push(step);
    }

    #[track_caller]
    fn check(&self, ok: bool, why: impl FnOnce() -> String) {
        if !ok {
            panic!("{} seed {:#x}: {}\nsteps:\n  {}", self.what, self.seed, why(), self.steps.join("\n  "));
        }
    }
}

/// A folder of its own, removed after.
#[cfg(unix)]
struct Scratch(PathBuf);

#[cfg(unix)]
impl Scratch {
    fn new(name: &str) -> Scratch {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let at = std::env::temp_dir().join(format!("pill-swr-{name}-{}-{nanos}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&at).unwrap();
        Scratch(at)
    }
}

#[cfg(unix)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes a plugin and runs it once: one another test's fork still holds
/// open for writing is busy for a moment (`ETXTBSY`), never after it ran.
#[cfg(unix)]
fn write_program(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    for _ in 0..400 {
        match std::process::Command::new(path).arg("describe").output() {
            Ok(_) => return,
            Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => panic!("{}: {e}", path.display()),
        }
    }
    panic!("{} stayed busy", path.display());
}

#[cfg(unix)]
fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// The folders under `dir`, by name.
#[cfg(unix)]
fn folders(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir).map(|all| all.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

/// Clears what a plugin noted and kept beside it, for the next trial.
#[cfg(unix)]
fn reset(here: &Path) {
    for entry in std::fs::read_dir(here).unwrap().filter_map(Result::ok) {
        let path = entry.path();
        if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("pill-sandbox-")) {
            continue;
        }
        if path.is_dir() {
            std::fs::remove_dir_all(&path).unwrap();
        } else {
            std::fs::remove_file(&path).unwrap();
        }
    }
}

fn provider_id(prefix: &str, n: u64) -> SandboxProviderId {
    SandboxProviderId::parse(&format!("sbx_{prefix}{n:022}")).unwrap()
}

fn provider(id: SandboxProviderId, name: &str, plugin: &Path, warm_bases: bool) -> SandboxProvider {
    serde_json::from_value(json!({ "id": id, "name": name, "kind": "custom", "plugin": plugin.display().to_string(), "added_at": 1, "use_for_heavy_jobs": true, "fields": { "warm_bases": warm_bases } })).unwrap()
}

// ---------------------------------------------------------------------------
// The ledger and `destroy_leftovers`.
// ---------------------------------------------------------------------------

/// A provider that keeps each sandbox as a folder under `boxes/`. Beside
/// it, `down`: every `destroy` fails (an outage); a sandbox not there is
/// `not_found`. Each `destroy` asked is noted in `destroy-asked`.
#[cfg(unix)]
const REAPED: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
case "$c" in
describe) echo '{"api":1,"name":"Reaped","fields":{}}' ;;
destroy) shift
  echo "$1" >> "$here/destroy-asked"
  if [ -f "$here/down" ]; then echo '{"error":{"code":"unavailable","message":"the provider is down"}}'; exit 1; fi
  if [ ! -d "$root/$1" ]; then echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; fi
  rm -rf "$root/$1"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

/// Providers a trial makes sandboxes at: the third is removed from the
/// workspace now and then, so a reap finds it gone.
#[cfg(unix)]
const PROVIDERS: usize = 3;

#[cfg(unix)]
#[derive(Clone, Debug)]
struct Note {
    job: String,
    kept: bool,
    doomed: bool,
}

/// A job's runner, as far as the ledger sees it.
#[cfg(unix)]
#[derive(Clone, Debug)]
struct Runner {
    job: String,
    p: usize,
    sandbox: String,
    keep: bool,
    /// Its end is in (destroyed, doomed or kept), not yet recorded.
    ended: bool,
}

/// What the ledger and the providers must hold, by the hub's rules.
#[cfg(unix)]
#[derive(Default)]
struct LedgerModel {
    notes: BTreeMap<(usize, String), Note>,
    /// Sandboxes alive at their provider.
    boxes: BTreeSet<(usize, String)>,
    /// Kept sandboxes whose job's end was recorded: the member's, never
    /// destroyed for it.
    member: BTreeSet<(usize, String)>,
    /// Notes let go because their provider was gone: left at it.
    abandoned: BTreeSet<(usize, String)>,
    /// Notes let go: what was last sent into each is let go with it.
    cleared: BTreeSet<(usize, String)>,
    down: [bool; PROVIDERS],
    runners: Vec<Runner>,
}

/// How often a trial reached each case, over every trial.
#[cfg(unix)]
#[derive(Default)]
struct LedgerReached {
    restart_destroyed_kept_unrecorded: usize,
    restart_destroyed_doomed: usize,
    periodic_spared_live: usize,
    forget_kept_held_doomed: usize,
    retry_converged: usize,
    gone_provider_let_go: usize,
    expired_counted_destroyed: usize,
    concurrent_reaps: usize,
}

#[cfg(unix)]
struct LedgerWorld<'a> {
    sandboxes: &'a Arc<Sandboxes>,
    ledger: Arc<Ledger>,
    heres: &'a [PathBuf],
    providers: Vec<SandboxProvider>,
    m: LedgerModel,
    trace: Trace,
    made: usize,
}

#[cfg(unix)]
impl LedgerWorld<'_> {
    fn leased(&self, (p, sandbox): &(usize, String), note: &Note) -> Leased {
        Leased { provider: self.providers[*p].id.to_string(), sandbox: sandbox.clone(), job: note.job.clone(), doomed: note.doomed, kept: note.kept }
    }

    fn sorted(mut all: Vec<Leased>) -> Vec<Leased> {
        all.sort_by(|a, b| (&a.provider, &a.sandbox).cmp(&(&b.provider, &b.sandbox)));
        all
    }

    /// What `destroy_leftovers` must destroy, and does to the model: each
    /// note it looks at (only doomed ones, with `only_doomed`) let go where
    /// its provider is gone, doomed where its destroy fails, else destroyed
    /// (one already gone counted so) and let go.
    fn expect_reap(&mut self, listed: &[bool; PROVIDERS], only_doomed: bool) -> Vec<Leased> {
        let mut destroyed = Vec::new();
        let keys: Vec<(usize, String)> = self.m.notes.iter().filter(|(_, n)| !only_doomed || n.doomed).map(|(k, _)| k.clone()).collect();
        for key in keys {
            let note = self.m.notes[&key].clone();
            if !listed[key.0] {
                self.m.notes.remove(&key);
                self.m.cleared.insert(key.clone());
                if self.m.boxes.contains(&key) {
                    self.m.abandoned.insert(key);
                }
            } else if self.m.down[key.0] {
                self.m.notes.get_mut(&key).unwrap().doomed = true;
            } else {
                destroyed.push(self.leased(&key, &note));
                self.m.notes.remove(&key);
                self.m.boxes.remove(&key);
                self.m.cleared.insert(key);
            }
        }
        Self::sorted(destroyed)
    }

    async fn reap(&mut self, listed: [bool; PROVIDERS], only_doomed: bool) -> Vec<Leased> {
        let at: Vec<SandboxProvider> = (0..PROVIDERS).filter(|p| listed[*p]).map(|p| self.providers[p].clone()).collect();
        destroy_leftovers(self.sandboxes, &at, &self.ledger, only_doomed).await
    }

    /// Makes a sandbox for a new job and notes it at once, as its runner
    /// does (`note_made`), with what was sent into it.
    fn make(&mut self, rng: &mut Rng) {
        let p = rng.below(PROVIDERS);
        let keep = rng.chance(50);
        self.made += 1;
        let sandbox = format!("sb-{}", self.made);
        let job = format!("job_{}", self.made);
        std::fs::create_dir_all(self.heres[p].join("boxes").join(&sandbox)).unwrap();
        let pid = self.providers[p].id.to_string();
        self.ledger.add(Leased { provider: pid.clone(), sandbox: sandbox.clone(), job: job.clone(), doomed: false, kept: keep });
        self.ledger.set_upload_manifest(&pid, &sandbox, &BTreeSet::from(["src/main.rs".to_owned()]));
        self.m.notes.insert((p, sandbox.clone()), Note { job: job.clone(), kept: keep, doomed: false });
        self.m.boxes.insert((p, sandbox.clone()));
        self.trace.step(format!("make {sandbox} at p{p} for {job}{}", if keep { ", kept" } else { "" }));
        self.m.runners.push(Runner { job, p, sandbox, keep, ended: false });
    }

    /// A job's end destroys its sandbox (one it keeps too, when it broke
    /// before its start): let go once destroyed, else doomed.
    async fn end_destroying(&mut self, r: usize) {
        let Runner { p, sandbox, job, .. } = self.m.runners[r].clone();
        let key = (p, sandbox.clone());
        let done = self.sandboxes.destroy(&self.providers[p], &sandbox).await;
        let pid = self.providers[p].id.to_string();
        match &done {
            Ok(()) => self.ledger.remove(&pid, &sandbox),
            Err(_) => self.ledger.doom(&pid, &sandbox),
        }
        let expect = !self.m.down[p] && self.m.boxes.contains(&key);
        self.trace.step(format!("{job} ends, destroying {sandbox}: {done:?}"));
        self.trace.check(done.is_ok() == expect, || format!("{sandbox}'s destroy said {done:?}; the provider is {}", if self.m.down[p] { "down" } else { "up" }));
        if expect {
            self.m.notes.remove(&key);
            self.m.boxes.remove(&key);
            self.m.cleared.insert(key);
        } else if let Some(note) = self.m.notes.get_mut(&key) {
            note.doomed = true;
        }
        self.m.runners[r].ended = true;
    }

    /// A job's end keeps its sandbox: noted kept until its end is recorded.
    fn end_keeping(&mut self, r: usize) {
        let Runner { p, sandbox, job, .. } = self.m.runners[r].clone();
        self.ledger.keep(&self.providers[p].id.to_string(), &sandbox);
        if let Some(note) = self.m.notes.get_mut(&(p, sandbox.clone())) {
            note.kept = true;
        }
        self.trace.step(format!("{job} ends, keeping {sandbox}"));
        self.m.runners[r].ended = true;
    }

    /// A job's end is recorded: a sandbox it keeps is the member's from
    /// now on, a doomed one still destroyed.
    fn record(&mut self, r: usize, reached: &mut LedgerReached) {
        let runner = self.m.runners.remove(r);
        self.ledger.forget_kept(&runner.job);
        let mine: Vec<(usize, String)> = self.m.notes.iter().filter(|(_, n)| n.job == runner.job).map(|(k, _)| k.clone()).collect();
        for key in mine {
            let note = &self.m.notes[&key];
            if note.kept && !note.doomed {
                self.m.notes.remove(&key);
                self.m.member.insert(key);
            } else if note.kept && note.doomed {
                reached.forget_kept_held_doomed += 1;
            }
        }
        self.trace.step(format!("{}'s end recorded", runner.job));
    }

    /// Everything the ledger and the providers hold is as the model says.
    fn check(&self) {
        let noted = Self::sorted(self.ledger.all());
        let want = Self::sorted(self.m.notes.iter().map(|(k, n)| self.leased(k, n)).collect());
        self.trace.check(noted == want, || format!("the ledger notes {noted:?}, not {want:?}"));
        let alive: BTreeSet<(usize, String)> = (0..PROVIDERS).flat_map(|p| folders(&self.heres[p].join("boxes")).into_iter().map(move |s| (p, s))).collect();
        for kept in &self.m.member {
            self.trace.check(alive.contains(kept), || format!("the member's kept sandbox {kept:?} was destroyed"));
        }
        self.trace.check(alive == self.m.boxes, || format!("the providers hold {alive:?}, not {:?}", self.m.boxes));
        for (p, sandbox) in &self.m.cleared {
            let pid = self.providers[*p].id.to_string();
            self.trace.check(self.ledger.upload_manifest(&pid, sandbox).is_none(), || format!("{sandbox}'s note was let go, and what was sent into it is still noted"));
        }
        for (p, sandbox) in &self.m.member {
            let pid = self.providers[*p].id.to_string();
            self.trace.check(self.ledger.upload_manifest(&pid, sandbox).is_some(), || format!("the member's {sandbox} lost what was noted sent into it"));
        }
    }

    fn set_down(&mut self, p: usize, down: bool) {
        self.m.down[p] = down;
        let flag = self.heres[p].join("down");
        if down {
            std::fs::write(flag, "").unwrap();
        } else {
            let _ = std::fs::remove_file(flag);
        }
    }

    fn check_reaped(&self, got: Vec<Leased>, want: &[Leased], what: &str) {
        let got = Self::sorted(got);
        self.trace.check(got == want, || format!("{what} destroyed {got:?}, not {want:?}"));
    }
}

#[cfg(unix)]
const LEDGER_TRIALS: u64 = 120;
#[cfg(unix)]
const LEDGER_STEPS: usize = 24;

/// Across seeded schedules of jobs making, keeping and destroying
/// sandboxes, providers going down and coming back or being removed, hub
/// restarts and periodic retries: a start destroys every sandbox still
/// noted (a kept one whose job's end was never recorded, and a doomed one,
/// among them); a periodic retry destroys only doomed ones, never one a
/// job still runs in or keeps; a recorded end lets go of a kept note but
/// never a doomed one; what was sent into a sandbox is let go with its
/// note; and once every provider is back, retries leave the ledger empty
/// and only the member's sandboxes alive.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ledger_destroys_what_jobs_left_and_never_what_runs_or_is_kept() {
    let scratch = Scratch::new("ledger");
    let heres: Vec<PathBuf> = (0..PROVIDERS)
        .map(|p| {
            let here = scratch.0.join(format!("p{p}"));
            std::fs::create_dir_all(&here).unwrap();
            write_program(&here.join("pill-sandbox-reaped"), REAPED);
            here
        })
        .collect();
    let keys = Arc::new(Keys::open(&scratch.0.join("keys.db"), &scratch.0.join("local.key")).unwrap());
    let sandboxes = Arc::new(Sandboxes::new(keys));
    let providers: Vec<SandboxProvider> = (0..PROVIDERS).map(|p| provider(provider_id("01JD", p as u64 + 1), &format!("P{p}"), &heres[p].join("pill-sandbox-reaped"), false)).collect();
    let mut reached = LedgerReached::default();
    for trial in 0..LEDGER_TRIALS {
        for here in &heres {
            reset(here);
        }
        let seed = 0x1ED6_E000 + trial;
        let ledger = Arc::new(Ledger::new(scratch.0.join(format!("ledger-{trial}")).join("sandbox-jobs.json")));
        let mut w = LedgerWorld { sandboxes: &sandboxes, ledger, heres: &heres, providers: providers.clone(), m: LedgerModel::default(), trace: Trace::new("ledger", seed), made: 0 };
        ledger_trial(&mut w, &mut Rng::new(seed), &mut reached).await;
    }
    let r = &reached;
    let all = [
        ("a start destroyed a kept sandbox whose job's end was never recorded", r.restart_destroyed_kept_unrecorded),
        ("a start destroyed a doomed sandbox", r.restart_destroyed_doomed),
        ("a periodic retry spared a live sandbox", r.periodic_spared_live),
        ("a recorded end held a kept, doomed note", r.forget_kept_held_doomed),
        ("a retry converged once its provider was back", r.retry_converged),
        ("a note of a removed provider was let go", r.gone_provider_let_go),
        ("a sandbox gone at its provider counted as destroyed", r.expired_counted_destroyed),
        ("a periodic retry ran beside jobs", r.concurrent_reaps),
    ];
    for (what, n) in all {
        assert!(n > 0, "no schedule reached it: {what}");
    }
}

#[cfg(unix)]
async fn ledger_trial(w: &mut LedgerWorld<'_>, rng: &mut Rng, reached: &mut LedgerReached) {
    let up = [true; PROVIDERS];
    for _ in 0..LEDGER_STEPS {
        let running: Vec<usize> = (0..w.m.runners.len()).filter(|r| !w.m.runners[*r].ended).collect();
        let ended: Vec<usize> = (0..w.m.runners.len()).filter(|r| w.m.runners[*r].ended).collect();
        let doomed_alive: Vec<(usize, String)> = w.m.notes.iter().filter(|(k, n)| n.doomed && w.m.boxes.contains(*k)).map(|(k, _)| k.clone()).collect();
        let weights = [
            if running.len() < 6 { 5 } else { 0 },
            if running.is_empty() { 0 } else { 3 },
            if running.iter().any(|r| w.m.runners[*r].keep) { 2 } else { 0 },
            if ended.is_empty() { 0 } else { 3 },
            if doomed_alive.is_empty() { 0 } else { 1 },
            2,
            3,
            2,
            1,
        ];
        match rng.pick(&weights) {
            0 => w.make(rng),
            1 => {
                let r = running[rng.below(running.len())];
                w.end_destroying(r).await;
            }
            2 => {
                let keepers: Vec<usize> = running.iter().copied().filter(|r| w.m.runners[*r].keep).collect();
                w.end_keeping(keepers[rng.below(keepers.len())]);
            }
            3 => {
                let r = ended[rng.below(ended.len())];
                w.record(r, reached);
            }
            4 => {
                // Its time to live ran out at the provider.
                let (p, sandbox) = doomed_alive[rng.below(doomed_alive.len())].clone();
                std::fs::remove_dir_all(w.heres[p].join("boxes").join(&sandbox)).unwrap();
                w.m.boxes.remove(&(p, sandbox.clone()));
                w.trace.step(format!("{sandbox} lapses at p{p}"));
                reached.expired_counted_destroyed += 1;
            }
            5 => {
                let p = rng.below(PROVIDERS);
                let down = !w.m.down[p];
                w.set_down(p, down);
                w.trace.step(format!("p{p} goes {}", if down { "down" } else { "up" }));
            }
            6 => {
                let listed = [true, true, rng.chance(70)];
                let live_spared = w.m.notes.iter().any(|(k, n)| !n.doomed && w.m.boxes.contains(k));
                let doomed_up = w.m.notes.iter().any(|((p, _), n)| n.doomed && !w.m.down[*p] && listed[*p]);
                let gone = w.m.notes.iter().any(|((p, _), n)| n.doomed && !listed[*p]);
                let want = w.expect_reap(&listed, true);
                w.trace.step(format!("a periodic retry (p2 listed: {})", listed[2]));
                let got = w.reap(listed, true).await;
                w.check_reaped(got, &want, "a periodic retry");
                reached.periodic_spared_live += usize::from(live_spared);
                reached.retry_converged += usize::from(doomed_up);
                reached.gone_provider_let_go += usize::from(gone);
            }
            7 => {
                // A periodic retry runs while jobs make, keep and destroy
                // sandboxes beside it: it looks at doomed notes alone, and
                // the jobs never doom one here (each destroys at a provider
                // that is up), so either order holds the same.
                let want = w.expect_reap(&up, true);
                let (sandboxes, ledger, at) = (w.sandboxes.clone(), w.ledger.clone(), w.providers.clone());
                let retry = tokio::spawn(async move { destroy_leftovers(&sandboxes, &at, &ledger, true).await });
                w.trace.step("a periodic retry beside jobs:".into());
                for _ in 0..1 + rng.below(3) {
                    let running: Vec<usize> = (0..w.m.runners.len()).filter(|r| !w.m.runners[*r].ended).collect();
                    let destroyable: Vec<usize> = running.iter().copied().filter(|r| !w.m.down[w.m.runners[*r].p]).collect();
                    let ended: Vec<usize> = (0..w.m.runners.len()).filter(|r| w.m.runners[*r].ended).collect();
                    match rng.below(3) {
                        1 if !destroyable.is_empty() => w.end_destroying(destroyable[rng.below(destroyable.len())]).await,
                        2 if !ended.is_empty() => w.record(ended[rng.below(ended.len())], reached),
                        _ => w.make(rng),
                    }
                }
                let got = retry.await.unwrap();
                w.check_reaped(got, &want, "a periodic retry beside jobs");
                reached.concurrent_reaps += 1;
            }
            _ => {
                // The hub stops and starts again: no runner is left, and
                // every note is destroyed.
                let listed = [true, true, rng.chance(70)];
                let kept_unrecorded = w.m.notes.iter().any(|((p, _), n)| n.kept && !n.doomed && listed[*p] && !w.m.down[*p]);
                let doomed = w.m.notes.iter().any(|((p, _), n)| n.doomed && listed[*p] && !w.m.down[*p]);
                w.m.runners.clear();
                let want = w.expect_reap(&listed, false);
                w.trace.step(format!("the hub restarts (p2 listed: {})", listed[2]));
                let got = w.reap(listed, false).await;
                w.check_reaped(got, &want, "a start");
                reached.restart_destroyed_kept_unrecorded += usize::from(kept_unrecorded);
                reached.restart_destroyed_doomed += usize::from(doomed);
            }
        }
        w.check();
    }
    // Every provider back: a retry leaves nothing doomed, and a start
    // nothing noted; only the member's sandboxes (and those of a provider
    // that was removed) are left.
    for p in 0..PROVIDERS {
        w.set_down(p, false);
    }
    w.trace.step("every provider is back: a periodic retry, then a start".into());
    let want = w.expect_reap(&up, true);
    let got = w.reap(up, true).await;
    w.check_reaped(got, &want, "the last periodic retry");
    w.trace.check(w.ledger.all().iter().all(|l| !l.doomed), || format!("doomed notes outlived a retry with every provider up: {:?}", w.ledger.all()));
    w.m.runners.clear();
    let want = w.expect_reap(&up, false);
    let got = w.reap(up, false).await;
    w.check_reaped(got, &want, "the last start");
    w.check();
    w.trace.check(w.ledger.all().is_empty(), || format!("notes outlived a start with every provider up: {:?}", w.ledger.all()));
    let left: BTreeSet<(usize, String)> = w.m.member.union(&w.m.abandoned).cloned().collect();
    w.trace.check(w.m.boxes == left, || format!("left alive {:?}, not the member's and the removed provider's {left:?}", w.m.boxes));
}

// ---------------------------------------------------------------------------
// Warm bases.
// ---------------------------------------------------------------------------

/// A provider that keeps warm bases (`fields.warm_bases`, `create --from`):
/// each sandbox a folder under `boxes/`, each base a file under `bases/`.
/// A sandbox `create` makes while another it made is still not destroyed
/// (the one in `flight/`) is noted in `overlaps`: two staging sandboxes at
/// once. Beside it, `destroy-fails`: every `destroy` fails. Each sandbox
/// made is noted in `made`, each destroyed in `destroyed`; when it was made,
/// and its first `destroy` ended (failed or not), by the times of
/// `times/<id>.made` and `times/<id>.ended`.
#[cfg(unix)]
const WARM: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root" "$here/bases" "$here/times"
c="$1"; shift
ended() { [ -e "$here/times/$1.ended" ] || : > "$here/times/$1.ended"; }
gone() { echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; }
case "$c" in
describe) echo '{"api":1,"name":"Warm Lab","create":["project","ttl","from","inbound","isolated"],"fields":{"warm_bases":true}}' ;;
create)
  n="sb-$$-$(od -An -N4 -tu4 /dev/urandom | tr -d ' ')"; : > "$here/times/$n.made"
  if mkdir "$here/flight" 2>/dev/null; then echo "$n" > "$here/flight/id"; else echo "$n" >> "$here/overlaps"; fi
  mkdir -p "$root/$n"; echo "$n" >> "$here/made"; echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; [ -d "$root/$1" ] || gone; echo "{\"id\":\"$1\",\"state\":\"running\"}" ;;
exec) shift; id="$1"; shift; [ -d "$root/$id" ] || exit 1; exec "$@" ;;
destroy) shift
  if [ "$(cat "$here/flight/id" 2>/dev/null)" = "$1" ]; then rm -rf "$here/flight"; fi
  if [ -f "$here/destroy-fails" ]; then ended "$1"; echo '{"error":{"code":"unavailable","message":"down"}}'; exit 1; fi
  [ -d "$root/$1" ] || { ended "$1"; gone; }
  rm -rf "$root/$1"; echo "$1" >> "$here/destroyed"; ended "$1"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
warm) sub="$1"; shift
  case "$sub" in
  list) items=""; for b in "$here"/bases/*; do [ -e "$b" ] || continue; items="$items${items:+,}{\"name\":\"$(basename "$b")\",\"state\":\"ready\"}"; done
    echo "{\"bases\":[$items],\"next\":null}" ;;
  save) name=""; id=""; prev=""; for a in "$@"; do [ "$prev" = "--name" ] && name="$a"; [ "$prev" = "--" ] && id="$a"; prev="$a"; done
    [ -d "$root/$id" ] || gone
    : > "$here/bases/$name"; echo "{\"name\":\"$name\",\"state\":\"ready\"}" ;;
  delete) name=""; prev=""; for a in "$@"; do [ "$prev" = "--name" ] && name="$a"; prev="$a"; done
    rm -f "$here/bases/$name"; echo "{\"name\":\"$name\",\"deleted\":true}" ;;
  esac ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

#[cfg(unix)]
const BASE: &str = "pill-sandbox-base-v0-0-0-test";
#[cfg(unix)]
const FIRST: Duration = Duration::from_millis(30);
#[cfg(unix)]
const MOST: Duration = Duration::from_millis(120);

/// The wait after one more failure: the first, else twice the last, never
/// past the most.
#[cfg(unix)]
fn backoff(wait: Option<Duration>) -> Duration {
    wait.map_or(FIRST, |w| (w * 2).min(MOST))
}

/// How much shorter than it was the time between two files' times may be:
/// a file's is the kernel's last tick, 10 ms apart at the most.
#[cfg(unix)]
const TICK: Duration = Duration::from_millis(10);

/// What the warm bases must hold, by the hub's rules.
#[cfg(unix)]
#[derive(Default)]
struct WarmModel {
    /// The hub holds the base as ready.
    ready: bool,
    /// The base is saved at the provider.
    base: bool,
    /// The wait the last failure set, until a base is made.
    wait: Option<Duration>,
    /// No later than the last failure: it waits at least until `wait` after.
    cool_from: Option<Instant>,
    stage_fails: bool,
    destroy_fails: bool,
    /// Staging sandboxes noted, and whether each is doomed.
    noted: BTreeMap<String, bool>,
}

#[cfg(unix)]
impl WarmModel {
    /// Whether it surely waits out a failure until `at`.
    fn surely_cooling(&self, at: Instant) -> bool {
        matches!((self.cool_from, self.wait), (Some(from), Some(wait)) if at < from + wait)
    }
}

#[cfg(unix)]
#[derive(Default)]
struct WarmReached {
    one_made_for_many: usize,
    backoff_doubled: usize,
    backoff_capped: usize,
    success_cleared: usize,
    asked_while_cooling: usize,
    staging_doomed: usize,
    doomed_staging_reaped: usize,
    reaped_while_making: usize,
    crash_spared_by_retry: usize,
    crash_reaped_at_start: usize,
    broke_raced: usize,
}

#[cfg(unix)]
struct WarmWorld<'a> {
    places: &'a Arc<Places>,
    /// The hub's sandboxes, as the reaper and a direct make are given
    /// them (the places' own are the warm base's alone).
    sandboxes: &'a Sandboxes,
    here: &'a Path,
    provider: SandboxProvider,
    config: WarmConfig,
    warm: Arc<Warm>,
    m: WarmModel,
    trace: Trace,
}

#[cfg(unix)]
impl WarmWorld<'_> {
    async fn settle(&self) {
        let until = Instant::now() + Duration::from_secs(30);
        while self.warm.making_now(&self.provider.id) {
            self.trace.check(Instant::now() < until, || "a base was still being made after 30 s".into());
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    async fn reap(&self, only_doomed: bool) {
        self.warm.reap_leftovers(self.sandboxes, std::slice::from_ref(&self.provider), only_doomed).await;
    }

    /// A periodic retry, as the model has it: doomed staging sandboxes
    /// destroyed where the provider destroys, none other touched.
    fn reaped(&mut self, reached: &mut WarmReached) {
        if !self.m.destroy_fails {
            let before = self.m.noted.len();
            self.m.noted.retain(|_, doomed| !*doomed);
            reached.doomed_staging_reaped += before - self.m.noted.len();
        }
    }

    fn toggle(&mut self, file: &str) -> bool {
        let flag = self.here.join(file);
        let on = !flag.exists();
        if on {
            std::fs::write(flag, "").unwrap();
        } else {
            std::fs::remove_file(flag).unwrap();
        }
        on
    }

    /// The staging sandbox a make just finished with: destroyed, or noted
    /// doomed where its destroy failed.
    fn staged(&mut self, name: &str, reached: &mut WarmReached) {
        if self.m.destroy_fails {
            self.m.noted.insert(name.to_owned(), true);
            reached.staging_doomed += 1;
        } else {
            self.trace.check(lines(&self.here.join("destroyed")).iter().any(|d| d == name), || format!("the staging sandbox {name} was never destroyed"));
        }
    }

    /// A base made off the caller's way, by the model: failed (it waits
    /// longer) or made (its waits forgotten).
    fn made(&mut self, name: &str, from: Instant, reached: &mut WarmReached) {
        if self.m.stage_fails {
            reached.backoff_doubled += usize::from(self.m.wait.is_some());
            reached.backoff_capped += usize::from(self.m.wait == Some(MOST));
            self.m.wait = Some(backoff(self.m.wait));
            self.m.cool_from = Some(from);
        } else {
            reached.success_cleared += usize::from(self.m.wait.is_some());
            self.m.base = true;
            self.m.ready = true;
            self.m.wait = None;
            self.m.cool_from = None;
        }
        self.staged(name, reached);
    }

    /// Of `new` made in one round of asks, each after the first came only
    /// once the one before it failed and that failure's wait was over: on a
    /// slow machine an ask may look that late. Two at once, or one that did
    /// not wait, never.
    fn check_waited(&self, new: &[String]) {
        let mut wait = self.m.wait;
        for pair in new.windows(2) {
            wait = Some(backoff(wait));
            let at = |name: &str, what: &str| std::fs::metadata(self.here.join("times").join(format!("{name}.{what}"))).and_then(|m| m.modified()).ok();
            let between = at(&pair[0], "ended").zip(at(&pair[1], "made")).and_then(|(ended, made)| made.duration_since(ended).ok());
            let waited = self.m.stage_fails && between.zip(wait).is_some_and(|(between, wait)| between + TICK >= wait);
            self.trace.check(waited, || format!("{} staging sandboxes made in one round of asks, one {between:?} after the last ended, not {wait:?} after it failed", new.len()));
        }
    }

    fn check(&self) {
        let p = &self.provider.id;
        let overlaps = lines(&self.here.join("overlaps"));
        self.trace.check(overlaps.is_empty(), || format!("two staging sandboxes at once at one provider: {overlaps:?}"));
        let wait = self.warm.cooling_wait(p);
        self.trace.check(wait == self.m.wait, || format!("it waits {wait:?} after its failures, not {:?}", self.m.wait));
        if self.m.surely_cooling(Instant::now()) {
            // Read again after: it may only have ended since.
            self.trace.check(self.warm.cooling(p) || !self.m.surely_cooling(Instant::now()), || "a provider whose base just failed is not waiting it out".into());
        }
        let ledger = Ledger::new(self.config.ledger.clone().unwrap());
        let noted: BTreeMap<String, bool> = ledger.all().into_iter().map(|l| (l.sandbox, l.doomed)).collect();
        self.trace.check(noted == self.m.noted, || format!("the staging sandboxes noted are {noted:?}, not {:?}", self.m.noted));
        let alive = folders(&self.here.join("boxes"));
        let want: BTreeSet<String> = self.m.noted.keys().cloned().collect();
        self.trace.check(alive == want, || format!("the provider holds {alive:?}, not the noted {want:?}: a staging sandbox was left behind, or one noted destroyed"));
    }

    /// Asks for the base `n` times at once, maybe while periodic retries
    /// run, and checks what came of it by the model.
    async fn ask(&mut self, n: usize, reaps: bool, reached: &mut WarmReached) {
        let made_before = lines(&self.here.join("made")).len();
        let cooling_before = self.warm.cooling(&self.provider.id);
        let t0 = Instant::now();
        let asks: Vec<_> = (0..n)
            .map(|_| {
                let (warm, places, provider) = (self.warm.clone(), self.places.clone(), self.provider.clone());
                tokio::spawn(async move { warm.ready_base(&places, &provider).await })
            })
            .collect();
        if reaps {
            // The hub's periodic retry beside the make: it never touches
            // the staging sandbox being made, noted but not doomed.
            loop {
                self.reap(true).await;
                reached.reaped_while_making += usize::from(self.warm.making_now(&self.provider.id));
                if asks.iter().all(|a| a.is_finished()) && !self.warm.making_now(&self.provider.id) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            self.reaped(reached);
        }
        let mut said = Vec::new();
        for ask in asks {
            said.push(ask.await.unwrap());
        }
        let t1 = Instant::now();
        self.settle().await;
        let made = lines(&self.here.join("made"));
        let names = &made[made_before..];
        let new = names.len();
        self.trace.step(format!("{n} ask{} at once{}: {said:?}, {new} made", if n == 1 { "" } else { "s" }, if reaps { " beside retries" } else { "" }));
        self.check_waited(names);
        let base = Some(BASE.to_owned());
        if self.m.ready {
            self.trace.check(said.iter().all(|s| *s == base) && new == 0, || "a ready base is booted from, and never made again".into());
        } else if cooling_before {
            reached.asked_while_cooling += 1;
            if self.m.surely_cooling(t1) {
                self.trace.check(said.iter().all(Option::is_none) && new == 0, || "a base waiting out its failure was asked of or made".into());
            }
            self.trace.check(said.iter().all(|s| s.is_none() || *s == base), || format!("booted from {said:?}"));
            if self.m.base && said.iter().any(Option::is_some) {
                self.m.ready = true;
            }
            self.trace.check(new == 0 || !self.m.base, || "a base made again while one is ready at the provider".into());
            for name in names {
                self.made(name, t0, reached);
            }
        } else if self.m.base {
            self.trace.check(said.iter().all(|s| *s == base) && new == 0, || "a base ready at the provider is found, and never made again".into());
            self.m.ready = true;
        } else {
            // No thread waits for the base: it boots cold meanwhile (one
            // that asks once it is made, on a slow machine, boots from it).
            self.trace.check(said.iter().all(|s| s.is_none() || (*s == base && !self.m.stage_fails)), || format!("a missing base asked for said {said:?}"));
            self.trace.check(new >= 1, || format!("a missing base asked for {n} times at once was never made"));
            reached.one_made_for_many += usize::from(n > 1 && new == 1);
            for name in names {
                self.made(name, t0, reached);
            }
        }
    }
}

#[cfg(unix)]
const WARM_TRIALS: u64 = 48;
#[cfg(unix)]
const WARM_STEPS: usize = 14;

/// Across seeded schedules of threads asking for a provider's warm base
/// (many at once, beside periodic retries), staging that fails, destroys
/// that fail, bases put aside or forgotten, direct makes, and hubs
/// that stop mid-make and start again: never two staging sandboxes at once
/// for one provider; each failure waits twice as long as the last, up to
/// the most, until a base is made; a base put aside waits too; every
/// staging sandbox is destroyed, or noted doomed and destroyed by a later
/// retry; a periodic retry never touches one being made or one a stopped
/// hub left, and a start destroys that.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn warm_bases_are_made_once_back_off_and_leave_no_staging_sandbox() {
    let scratch = Scratch::new("warm");
    let here = scratch.0.join("plugin");
    std::fs::create_dir_all(&here).unwrap();
    let plugin = here.join("pill-sandbox-warm");
    write_program(&plugin, WARM);
    let keys = Arc::new(Keys::open(&scratch.0.join("keys.db"), &scratch.0.join("local.key")).unwrap());
    let (places, _transcripts) = places(&scratch.0, keys.clone());
    let sandboxes = Sandboxes::new(keys);
    let mut reached = WarmReached::default();
    for trial in 0..WARM_TRIALS {
        reset(&here);
        let seed = 0x3A63_0000 + trial;
        let config = WarmConfig {
            enabled: true,
            base_name: BASE.into(),
            staging: Some(format!("[ ! -e '{}' ]", here.join("staging-fails").display())),
            port: 41932,
            version: "0.0.0".into(),
            backoff_first: FIRST,
            backoff_most: MOST,
            miss_quiet: Duration::ZERO,
            ledger: Some(scratch.0.join(format!("warm-{trial}")).join("sandbox-warm-staging.json")),
            made: None,
        };
        // A provider of its own each trial: nothing read of another's.
        let provider = provider(provider_id("01JE", trial), "Warm Lab", &plugin, true);
        let mut w = WarmWorld { places: &places, sandboxes: &sandboxes, here: &here, provider, warm: Warm::new(config.clone()), config, m: WarmModel::default(), trace: Trace::new("warm", seed) };
        warm_trial(&mut w, &mut Rng::new(seed), &mut reached).await;
    }
    let r = &reached;
    let all = [
        ("one base made for many asks at once", r.one_made_for_many),
        ("a failure waited twice the last", r.backoff_doubled),
        ("a failure waited the most", r.backoff_capped),
        ("a base made cleared its waits", r.success_cleared),
        ("asked while waiting out a failure", r.asked_while_cooling),
        ("a staging sandbox noted doomed", r.staging_doomed),
        ("a doomed staging sandbox reaped", r.doomed_staging_reaped),
        ("a periodic retry ran while a base was made", r.reaped_while_making),
        ("a periodic retry spared what a stopped hub left", r.crash_spared_by_retry),
        ("a start destroyed what a stopped hub left", r.crash_reaped_at_start),
        ("a base put aside while it was made", r.broke_raced),
    ];
    for (what, n) in all {
        assert!(n > 0, "no schedule reached it: {what}");
    }
}

/// The hub's places, as `ready_base` takes them, over a record of its own,
/// and the transcripts the record reads from (kept as long as it is).
#[cfg(unix)]
fn places(dir: &Path, keys: Arc<Keys>) -> (Arc<Places>, pill_hub::transcripts::Transcripts) {
    let data = dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_800_000_000_000));
    let path = data.join("record.db");
    pill_hub::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let grouping = pill_hub::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
    let transcripts = pill_hub::transcripts::Transcripts::open(&data.join("transcripts.db"), grouping, pill_hub::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
    let record = pill_hub::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
    (Places::new(Arc::new(Config::at(&data)), record, keys), transcripts)
}

#[cfg(unix)]
async fn warm_trial(w: &mut WarmWorld<'_>, rng: &mut Rng, reached: &mut WarmReached) {
    if rng.chance(50) {
        w.m.stage_fails = w.toggle("staging-fails");
        w.trace.step("staging fails".into());
    }
    for step in 0..WARM_STEPS {
        let p = w.provider.id.clone();
        let weights = [6, 1, 1, 2, 2, if w.m.wait.is_some() { 3 } else { 0 }, 1, 1, 1, if !w.m.ready && !w.m.base && !w.warm.cooling(&p) { 2 } else { 0 }];
        match rng.pick(&weights) {
            0 => {
                let n = 1 + rng.below(5);
                let reaps = rng.chance(35);
                w.ask(n, reaps, reached).await;
            }
            1 => {
                let t = Instant::now();
                let base = w.warm.target(&p).base;
                w.warm.broke(&p, &base);
                w.m.ready = false;
                w.m.wait = Some(backoff(w.m.wait));
                w.m.cool_from = Some(t);
                w.trace.step("the base gave a sandbox that would not run".into());
            }
            2 => {
                w.warm.forget(&p, BASE);
                w.m.ready = false;
                w.trace.step("the base did not boot: forgotten".into());
            }
            3 => {
                w.m.stage_fails = w.toggle("staging-fails");
                w.trace.step(format!("staging {}", if w.m.stage_fails { "fails" } else { "works" }));
            }
            4 => {
                w.m.destroy_fails = w.toggle("destroy-fails");
                w.trace.step(format!("destroys {}", if w.m.destroy_fails { "fail" } else { "work" }));
            }
            5 => {
                // Waits out its failure: never sooner than its wait.
                let until = Instant::now() + Duration::from_secs(10);
                while w.warm.cooling(&p) {
                    w.trace.check(Instant::now() < until, || "a failure's wait never ended".into());
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                let (from, wait) = (w.m.cool_from.unwrap(), w.m.wait.unwrap());
                w.trace.check(from.elapsed() >= wait, || format!("its wait of {wait:?} ended after {:?}", from.elapsed()));
                w.trace.step(format!("waits out {wait:?}"));
            }
            6 => {
                w.reap(true).await;
                w.reaped(reached);
                w.trace.step("a periodic retry".into());
            }
            7 => {
                // Made now, by the hub's own call: the base, or why not;
                // its staging sandbox destroyed or doomed either way.
                let before = lines(&w.here.join("made")).len();
                let made = w.warm.make_now(w.sandboxes, &w.provider).await;
                let names = lines(&w.here.join("made"));
                w.trace.step(format!("made now: {made:?}"));
                w.trace.check(names.len() == before + 1, || "one staging sandbox for one make".into());
                let as_staged = match &made {
                    Ok(name) => name == BASE && !w.m.stage_fails,
                    Err(_) => w.m.stage_fails,
                };
                w.trace.check(as_staged, || format!("made now: {made:?}, staging {}", if w.m.stage_fails { "failing" } else { "working" }));
                w.m.base |= made.is_ok();
                w.staged(&names[names.len() - 1], reached);
            }
            8 => {
                // A hub stopped mid-make: its staging sandbox noted, not
                // doomed. A retry while a hub runs leaves it (it may be
                // one being made); the next start destroys it.
                let name = format!("sb-left-{step}");
                std::fs::create_dir_all(w.here.join("boxes").join(&name)).unwrap();
                Ledger::new(w.config.ledger.clone().unwrap()).add(Leased { provider: p.to_string(), sandbox: name.clone(), job: format!("warm-base:{BASE}"), doomed: false, kept: false });
                w.m.noted.insert(name.clone(), false);
                w.reap(true).await;
                w.reaped(reached);
                w.trace.step(format!("a hub stopped mid-make left {name}; a periodic retry"));
                w.check();
                reached.crash_spared_by_retry += 1;
                w.warm = Warm::new(w.config.clone());
                w.reap(false).await;
                if w.m.destroy_fails {
                    w.m.noted.values_mut().for_each(|doomed| *doomed = true);
                } else {
                    w.m.noted.clear();
                    reached.crash_reaped_at_start += 1;
                }
                let base = w.m.base;
                w.m = WarmModel { base, stage_fails: w.m.stage_fails, destroy_fails: w.m.destroy_fails, noted: std::mem::take(&mut w.m.noted), ..WarmModel::default() };
                w.trace.step("the hub starts again".into());
            }
            _ => {
                // The base is put aside while it is being made: it ends as
                // if one came before the other.
                let prev = w.m.wait;
                let made_before = lines(&w.here.join("made")).len();
                let t0 = Instant::now();
                let said = w.warm.ready_base(w.places, &w.provider).await;
                let raced = w.warm.making_now(&p);
                let base = w.warm.target(&p).base;
                w.warm.broke(&p, &base);
                w.settle().await;
                let made = lines(&w.here.join("made"));
                let wait = w.warm.cooling_wait(&p);
                w.trace.step(format!("asked ({said:?}), the base put aside {} it was made: waits {wait:?}", if raced { "while" } else { "after" }));
                // Made before it was answered, on a slow machine: booted from.
                w.trace.check(said.is_none() || (said.as_deref() == Some(BASE) && !w.m.stage_fails), || "a missing base was booted from".into());
                w.trace.check(made.len() == made_before + 1, || "a missing base asked for was not made once".into());
                let name = made[made.len() - 1].clone();
                w.staged(&name, reached);
                if w.m.stage_fails {
                    // Failed, and put aside: two failures, in either order.
                    let want = Some(backoff(Some(backoff(prev))));
                    w.trace.check(wait == want, || format!("two failures wait {wait:?}, not {want:?}"));
                    w.m.wait = want;
                    w.m.ready = false;
                } else {
                    // Made, then put aside: the first wait, not ready. Put
                    // aside, then made: no wait, ready.
                    w.trace.check(wait.is_none() || wait == Some(FIRST), || format!("made and put aside, it waits {wait:?}"));
                    w.m.base = true;
                    w.m.ready = wait.is_none();
                    w.m.wait = wait;
                }
                w.m.cool_from = Some(t0);
                reached.broke_raced += usize::from(raced);
            }
        }
        w.check();
    }
    // Destroys work again: a retry leaves no staging sandbox.
    if w.m.destroy_fails {
        w.m.destroy_fails = w.toggle("destroy-fails");
    }
    w.settle().await;
    w.reap(true).await;
    w.reaped(reached);
    w.trace.step("destroys work: a periodic retry".into());
    w.check();
    w.trace.check(w.m.noted.is_empty(), || format!("staging sandboxes outlived a retry: {:?}", w.m.noted));
}

// ---------------------------------------------------------------------------
// Placement.
// ---------------------------------------------------------------------------

/// A job waiting for a provider, and what it asked.
struct Asked {
    waiting: Waiting,
    ask: Ask,
}

#[derive(Default)]
struct PlacementReached {
    pinned_held_beside_room: usize,
    excluded_taken_once_over: usize,
    untaken_grant_let_go: usize,
    overflowed: usize,
    cap_reached: usize,
    refused_every_one_failed: usize,
    breaker_opened: usize,
    cooled_down: usize,
}

const PLACEMENT_TRIALS: u64 = 300;
const PLACEMENT_STEPS: usize = 40;
const COOLDOWN: Duration = Duration::from_millis(50);
const BREAKER_AFTER: u32 = 2;
const BREAKER_OPEN: Duration = Duration::from_millis(80);

/// Across seeded schedules of jobs asking (pinned or not, some passing
/// providers over for a while or for good), leaving, letting their
/// provider go (some before a job given one takes it), providers out of
/// capacity or failing, and time passing (the clock paused, so each runs
/// alike): no permit is ever leaked, nor any cap passed; a pinned job never
/// moves to another provider and says it waits pinned; a provider a job
/// passed over is never given it until that is over; nor one cooling down,
/// past its breaker or closed to overflow; and no job waits that could
/// start now.
#[tokio::test]
async fn placement_never_leaks_a_permit_moves_a_pinned_job_or_takes_an_excluded_provider() {
    tokio::time::pause();
    let mut reached = PlacementReached::default();
    for trial in 0..PLACEMENT_TRIALS {
        placement_trial(0x91AC_0000 + trial, &mut reached).await;
    }
    let r = &reached;
    let all = [
        ("a pinned job waited while another provider had room", r.pinned_held_beside_room),
        ("a provider passed over was given the job once that was over", r.excluded_taken_once_over),
        ("a provider given and never taken was let go", r.untaken_grant_let_go),
        ("a job overflowed", r.overflowed),
        ("the workspace's cap was reached", r.cap_reached),
        ("a job every provider failed was refused", r.refused_every_one_failed),
        ("a breaker opened", r.breaker_opened),
        ("a provider cooled down", r.cooled_down),
    ];
    for (what, n) in all {
        assert!(n > 0, "no schedule reached it: {what}");
    }
}

/// What the scheduler is told of each provider, by the model.
struct Told {
    ids: Vec<SandboxProviderId>,
    max: Vec<u32>,
    policy: Vec<OverflowPolicy>,
    cool_until: Vec<Option<tokio::time::Instant>>,
    failures: Vec<u32>,
    open_until: Vec<Option<tokio::time::Instant>>,
}

impl Told {
    fn of(&self, id: &SandboxProviderId) -> usize {
        self.ids.iter().position(|i| i == id).expect("one of its providers")
    }

    /// A grant, as the rules allow it.
    fn check_grant(&self, trace: &Trace, g: &Grant, ask: &Ask, reached: &mut PlacementReached) {
        let p = self.of(&g.provider);
        let said = || format!("{ask:?} was given P{p} ({:?})", g.reason);
        trace.check(ask.candidates.contains(&g.provider), || format!("{}: not one it may run on", said()));
        if ask.pinned {
            trace.check(g.provider == ask.candidates[0] && g.reason == PlacementReason::Pinned, || format!("{}: a pinned job moved", said()));
        } else {
            trace.check(g.reason != PlacementReason::Pinned, || format!("{}: pinned, unasked", said()));
            trace.check(self.open_until[p].is_none_or(|until| g.at >= until), || format!("{}: past its open breaker", said()));
        }
        trace.check(!is_excluded(ask.out.get(&g.provider), g.at), || format!("{}: a provider it passed over, before that was over", said()));
        if matches!(ask.out.get(&g.provider), Some(Out::Full(_))) {
            reached.excluded_taken_once_over += 1;
        }
        trace.check(self.cool_until[p].is_none_or(|until| g.at >= until), || format!("{}: while it cooled down", said()));
        if g.reason == PlacementReason::Overflow {
            reached.overflowed += 1;
            trace.check(ask.overflow, || format!("{}: overflow, which the job never takes", said()));
            trace.check(self.policy[p] != OverflowPolicy::Never, || format!("{}: overflow, which the provider never takes", said()));
        }
    }
}

async fn placement_trial(seed: u64, reached: &mut PlacementReached) {
    let mut rng = Rng::new(seed);
    let mut trace = Trace::new("placement", seed);
    let ids: Vec<SandboxProviderId> = (1..=3).map(|n| provider_id("01JF", n)).collect();
    let policies = [OverflowPolicy::WhenFull, OverflowPolicy::Never, OverflowPolicy::AfterWait];
    let max: Vec<u32> = (0..3).map(|_| 1 + rng.below(3) as u32).collect();
    let policy: Vec<OverflowPolicy> = (0..3).map(|_| policies[rng.below(3)]).collect();
    let at_once = rng.chance(50).then(|| 2 + rng.below(4) as u32);
    let cap = at_once.map_or(16, |n| n as usize);
    let mut w: Workspace = serde_json::from_value(json!({ "name": "W", "rev": 1, "created_rev": 1 })).unwrap();
    for (n, id) in ids.iter().enumerate() {
        w.sandbox_providers.push(provider(id.clone(), &format!("P{n}"), Path::new("/opt/pill-sandbox-none"), false));
        w.sandbox_jobs.providers.insert(id.clone(), ProviderJobLimits { max_jobs: Some(JobCap::Count(max[n])), overflow: Some(policy[n]), overflow_wait_s: Some(30), ..ProviderJobLimits::default() });
    }
    w.sandbox_jobs.at_once = at_once.map(JobCap::Count);
    trace.step(format!("max {max:?}, overflow {policy:?}, at once {at_once:?}"));
    let pace = Pace { cooldown: COOLDOWN, breaker_after: BREAKER_AFTER, breaker_open: BREAKER_OPEN, requeue_most: Duration::from_secs(1), tick: Duration::from_millis(10), save_every: Duration::from_secs(3600), followup_at_once: DEFAULT_FOLLOWUP_AT_ONCE, per_thread_max_jobs: PER_THREAD_MAX_JOBS };
    let (s, _notices) = Scheduler::new(16, pace, None);
    s.configure(Some(&w));
    let mut told = Told { ids: ids.clone(), max, policy, cool_until: vec![None; 3], failures: vec![0; 3], open_until: vec![None; 3] };
    let mut pending: Vec<Asked> = Vec::new();
    let mut held: Vec<(Grant, Ask)> = Vec::new();
    for _ in 0..PLACEMENT_STEPS {
        let now = tokio::time::Instant::now();
        let weights = [5, if held.is_empty() { 0 } else { 4 }, if pending.is_empty() { 0 } else { 2 }, 3, 1, 1, if held.is_empty() || pending.is_empty() { 0 } else { 2 }];
        match rng.pick(&weights) {
            0 => {
                let pinned = rng.chance(25);
                let mut order: Vec<usize> = vec![0, 1, 2];
                for i in (1..order.len()).rev() {
                    order.swap(i, rng.below(i + 1));
                }
                order.truncate(if pinned { 1 } else { 1 + rng.below(3) });
                let mut out = std::collections::HashMap::new();
                if rng.chance(30) {
                    let c = order[rng.below(order.len())];
                    out.insert(ids[c].clone(), Out::Full(now + Duration::from_millis(10 + rng.below(90) as u64)));
                }
                if rng.chance(8) {
                    let c = order[rng.below(order.len())];
                    out.insert(ids[c].clone(), Out::Failed);
                }
                let since = now.checked_sub(Duration::from_secs(rng.below(60) as u64)).unwrap_or(now);
                let ask = Ask { group: format!("g{}", rng.below(4)), thread: None, high_priority: false, run_next: false, candidates: order.iter().map(|c| ids[*c].clone()).collect(), pinned, overflow: rng.chance(85), out, since, not_before: None, capacity_key: None, spooled: false, existing_sandbox: None };
                trace.step(format!("asks: {ask:?}"));
                let waiting = s.ask(ask.clone());
                pending.push(Asked { waiting, ask });
            }
            1 => {
                let (grant, _) = held.remove(rng.below(held.len()));
                trace.step(format!("a job on P{} ends", told.of(&grant.provider)));
                drop(grant);
            }
            2 => {
                let gone = pending.remove(rng.below(pending.len()));
                trace.step(format!("a waiting job leaves: {:?}", gone.ask));
            }
            3 => {
                let by = Duration::from_millis(rng.below(60) as u64);
                trace.step(format!("{by:?} pass"));
                tokio::time::advance(by).await;
            }
            4 => {
                let p = rng.below(3);
                told.cool_until[p] = Some(s.capacity_exhausted(&ids[p]));
                reached.cooled_down += 1;
                trace.step(format!("P{p} is out of capacity"));
            }
            5 => {
                let p = rng.below(3);
                s.failed(&ids[p]);
                told.failures[p] += 1;
                if told.failures[p] >= BREAKER_AFTER {
                    told.open_until[p] = Some(now + BREAKER_OPEN);
                    reached.breaker_opened += 1;
                }
                trace.step(format!("P{p} failed a job"));
            }
            _ => {
                // A job ends, and one waiting leaves before it takes the
                // room that freed: what it was given is let go with it.
                let (grant, _) = held.remove(rng.below(held.len()));
                drop(grant);
                let given = s.running().0 > held.len();
                let gone = pending.remove(rng.below(pending.len()));
                drop(gone);
                reached.untaken_grant_let_go += usize::from(given);
                trace.step("a job ends, and one waiting leaves before it takes its room".into());
            }
        }
        // The run loop's tick: the workspace read again, what may start
        // started.
        s.configure(Some(&w));
        let mut i = 0;
        while i < pending.len() {
            if let Some(g) = pending[i].waiting.try_take() {
                told.check_grant(&trace, &g, &pending[i].ask, reached);
                trace.step(format!("given P{} ({:?})", told.of(&g.provider), g.reason));
                let asked = pending.remove(i);
                held.push((g, asked.ask));
                continue;
            }
            if let Some(why) = pending[i].waiting.refused() {
                let ask = &pending[i].ask;
                trace.check(ask.candidates.iter().all(|c| ask.out.get(c).is_some_and(Out::is_failed)), || format!("{ask:?} was refused ({why}), and a provider it may run on did not fail it"));
                reached.refused_every_one_failed += 1;
                pending.remove(i);
                continue;
            }
            i += 1;
        }
        let mut on = [0usize; 3];
        for (g, _) in &held {
            on[told.of(&g.provider)] += 1;
        }
        for (p, (running, max)) in on.iter().zip(&told.max).enumerate() {
            trace.check(*running <= *max as usize, || format!("P{p} runs {running} jobs, past its {max}"));
        }
        trace.check(held.len() <= cap, || format!("{} jobs run, past the workspace's {cap}", held.len()));
        reached.cap_reached += usize::from(held.len() == cap);
        let (running, _) = s.running();
        trace.check(running == held.len(), || format!("{running} permits held, for {} jobs given a provider: one leaked", held.len()));
        let queued = s.status()["queued"].as_u64().unwrap_or(u64::MAX) as usize;
        trace.check(queued == pending.len(), || format!("{queued} queued, for {} jobs waiting", pending.len()));
        let now = tokio::time::Instant::now();
        for a in &pending {
            if held.len() < cap {
                let probe = s.probe(&a.ask);
                trace.check(!matches!(probe, Probe::Now(_)), || format!("{:?} waits, and could start now: {probe:?}", a.ask));
            }
            if a.ask.pinned {
                let p = told.of(&a.ask.candidates[0]);
                if held.len() < cap && !is_excluded(a.ask.out.get(&a.ask.candidates[0]), now) {
                    let said = s.waiting_on(a.waiting.ticket());
                    trace.check(said.ends_with(PINNED_WAITS), || format!("a pinned job waiting says {said:?}"));
                }
                reached.pinned_held_beside_room += usize::from((0..3).any(|q| q != p && on[q] < told.max[q] as usize));
            }
        }
    }
    // Every job gone: every permit let go.
    pending.clear();
    held.clear();
    s.configure(Some(&w));
    let (running, _) = s.running();
    trace.check(running == 0, || format!("{running} permits held once every job was gone"));
    trace.check(s.status()["queued"] == 0, || format!("{} queued once every job was gone", s.status()["queued"]));
}
