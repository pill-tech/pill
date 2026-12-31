//! `sandbox-kept`: sandboxes jobs make and keep, against the real record
//! (`reduce/job.rs`: `sandbox_unasked`, `owns_kept_sandbox`, `kept_bounded`
//! and `job.state`; `SqliteStore::kept_sandbox_jobs`), with a provider and a
//! hub the test plays as `pill-hub` behaves, and a hub that crashes between
//! making a sandbox and writing it down ([`CrashInjector`]).
//!
//! Threads of two projects (`t1`, `t2` and their Hive `h` in one, `t3` in
//! another) start jobs that keep their sandbox, bounded by a time to live
//! or not, pinned to boat.dev or sent wherever heavy jobs go. The provider
//! makes each kept sandbox (`sbx-j1`); the hub notes it in its ledger at
//! once (`hub/src/sandboxes.rs` `note_made`, right after
//! `create_sandbox_said`), then says so to the record (`hub.job_state`
//! running, with the sandbox), then runs the job (`run_in_reached`, which
//! notes it again: the same note). A crash between the note and the
//! record's word restarts the hub, as a plain restart does
//! (`hub/src/jobs.rs`, at start): every job still open is failed ("the hub
//! restarted while it ran"), and every sandbox the ledger notes is
//! destroyed (`destroy_leftovers`, `only_doomed = false`), a kept one said
//! destroyed on its job. A kept sandbox is in the ledger only until its
//! job's end is recorded; from then it is the member's and survives a
//! restart.
//!
//! A kept sandbox ends two ways:
//!
//! - its time to live runs out at the provider (`Lapse`, time passed to it):
//!   the record is not told (no pill-hub path says a lapse), and reads the
//!   time itself;
//! - someone destroys it with `sandbox.destroy` (`Destroy`,
//!   `hub/src/board.rs`): the provider is asked, and the record told
//!   `sandbox_destroyed` unless it says so already.
//!
//! What the record promises:
//!
//! - a job runs unasked in a kept sandbox only for the thread whose job
//!   kept it, or its project's Hive: never a sibling's, another project's,
//!   or an orphan's no job kept (`sandbox-never-shared`);
//! - never in a sandbox it was told is destroyed, by `sandbox.destroy` or a
//!   restart (`sandbox-destroyed-not-reused`);
//! - a sandbox kept with no time to live is asked, never kept unasked, and
//!   a job with no provider to run on is never made to wait for one
//!   (`sandbox-ttl-bounded`);
//! - after a restart, every sandbox the hub destroyed that the record knew
//!   reads destroyed on every job that kept it, and every job that was open
//!   is failed (`sandbox-orphan-reconciled`).
//!
//! A kept sandbox's time to live is the record's to read too (TEAR-W12-FU1,
//! `Job::keeps_sandbox_at`): once it ran out, the provider ended it,
//! whatever the record was told, so no job runs in it any more
//! (`sandbox-lapsed-not-reused`); and a job in a kept sandbox never asks
//! for longer than what is left of it (`sandbox-reuse-within-ttl`): a
//! reuse that would be cut short is refused, never run to lose its work.
//!
//! A destroy the provider fails (an outage: `Outage`, which makes every
//! destroy fail until it is toggled back) dooms the ledger's note, as the
//! real hub does (`destroy_leftovers`, `Ledger::doom`): the sandbox stays at
//! the provider and is not said destroyed. The hub's periodic retry
//! (`RetryReap`: `hub/src/jobs.rs`'s loop, `destroy_leftovers` with
//! `only_doomed = true`, run only while a note is doomed) destroys the
//! doomed ones alone, and says each destroyed only once it is (one already
//! gone counts as destroyed). Its job's end recorded lets go of a kept note
//! but never of a doomed one (`Ledger::forget_kept`). So:
//!
//! - the record never reads a sandbox destroyed that is still alive at the
//!   provider (`sandbox-said-destroyed-gone`);
//! - a periodic retry destroys only doomed sandboxes, never one live and
//!   not doomed, kept or a job's still (`sandbox-retry-only-doomed`);
//! - once the provider is back, a retry leaves nothing doomed, and every
//!   sandbox it destroyed that a job of the record kept reads destroyed on
//!   it (`sandbox-doomed-converges`).
//!
//! Planted bug `sandbox-destroy-unsaid`: `sandbox.destroy` never tells the
//! record, so the owner's next job is let run in the destroyed sandbox.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::command::*;
use pill_proto::sandbox_jobs::{JobPlacement, JobSandbox, PlacementReason};
use pill_proto::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use crate::sim::CrashInjector;
use crate::world::{made, Rec, MINUTE};

pub const BUG: &str = "sandbox-destroy-unsaid";
const HOST: &str = "record";
/// `t1`, `t2` (one project), `t3` (another), `h` (the first one's Hive).
const ACTORS: [&str; 4] = ["t1", "t2", "t3", "h"];
const HIVE: usize = 3;
const OTHER_PROJECT: usize = 2;
/// The most jobs that keep a sandbox in a trial.
const KEEPERS_MOST: usize = 4;
const CRASH_AT: &str = "made:record";

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SbxAct {
    /// Thread `t` starts a job keeping its sandbox: with a time to live or
    /// not, pinned to boat.dev or not.
    Keep { t: usize, ttl: bool, pinned: bool },
    /// The provider makes keeper `k`'s sandbox and the hub notes it; with
    /// `crash`, the hub dies before the record hears of it, and restarts.
    Made { k: usize, crash: bool },
    /// The hub restarts.
    Restart,
    /// Thread `t` starts a job in keeper `k`'s sandbox, by the name the
    /// provider gave it: for ten minutes, or (`long`) the default hour, more
    /// than any kept sandbox has left once made.
    Reuse { t: usize, k: usize, long: bool },
    /// Keeper `k`'s job ends; its sandbox stays, the member's now.
    End { k: usize },
    /// Time passes to keeper `k`'s sandbox's time to live: the provider ends
    /// every sandbox whose time ran out by then, and nothing tells the
    /// record (it reads the time itself).
    Lapse { k: usize },
    /// Someone destroys keeper `k`'s sandbox (`sandbox.destroy`).
    Destroy { k: usize },
    /// The member turns heavy jobs off (or back on) for every provider.
    HeavyOff,
    /// The provider goes down (or comes back): while it is down every
    /// destroy fails, `sandbox.destroy`'s and the hub's alike.
    Outage,
    /// The hub's periodic retry of destroys that failed (`only_doomed`).
    RetryReap,
    Pass,
}

/// A job that keeps a sandbox, as the trial made it.
#[derive(Clone, Debug, Serialize)]
struct Keeper {
    job: JobId,
    t: usize,
    /// Sandboxes the provider made for it, in order.
    made: Vec<String>,
}

/// A keeper as the record and the provider read after an action.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct KeeperView {
    pub t: usize,
    pub state: String,
    pub ended: bool,
    /// The sandbox the record says it kept.
    pub sandbox: Option<String>,
    pub made: usize,
}

/// A sandbox a restart destroyed, as the record reads it after.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Cleaned {
    pub name: String,
    pub k: usize,
    /// Whether every job of the record that kept it reads it destroyed;
    /// none when no job of the record kept it (an orphan).
    pub record_destroyed: Option<bool>,
    /// Its destroy failed (the provider was down): doomed, not destroyed.
    pub doomed: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SbxReply {
    pub ok: bool,
    /// `created`, `raised`, `refused:<kind>`, `done`, `skipped`, or none.
    pub outcome: Option<String>,
    /// A keeper the action made, by number.
    pub k: Option<usize>,
    pub t: Option<usize>,
    /// The sandbox a reuse named, and whose job made it (`t1`..).
    pub named: Option<String>,
    pub maker: Option<usize>,
    pub ttl: bool,
    pub pinned: bool,
    /// Whether any provider took heavy jobs when it was asked.
    pub heavy_any: bool,
    pub crashed: bool,
    /// The hub restarted on this action.
    pub restarted: bool,
    /// The hub's periodic retry ran on this action, and whether the
    /// provider was down then.
    pub retried: bool,
    pub outage: bool,
    /// The sandboxes the retry destroyed (or found gone), as `cleaned`.
    pub reaped: Vec<Cleaned>,
    /// The ledger's doomed notes after the action.
    pub doomed: Vec<String>,
    /// Keepers whose jobs were open when it restarted, and the record's
    /// state for each after.
    pub open_failed: Vec<(usize, String)>,
    pub cleaned: Vec<Cleaned>,
    /// The provider's live sandboxes, and how each other one ended:
    /// `lapsed`, `destroyed` (`sandbox.destroy`) or `restart`.
    pub live: Vec<String>,
    pub gone: BTreeMap<String, String>,
    /// What the record keeps: each sandbox a job made and kept, with
    /// whether every job that kept it reads it destroyed.
    pub kept: Vec<(String, bool)>,
    pub keepers: Vec<KeeperView>,
}

pub struct SbxApp {
    rec: Rec,
    actors: Vec<ThreadId>,
    boat: SandboxProviderId,
    keepers: Vec<Keeper>,
    /// The provider's ground truth: sandboxes alive, and how each other
    /// one ended.
    live: BTreeSet<String>,
    gone: BTreeMap<String, String>,
    /// The hub's ledger: sandboxes made for jobs whose end is not yet
    /// recorded, and those whose destroy failed, by name.
    ledger: BTreeMap<String, Noted>,
    crash: CrashInjector,
    heavy: bool,
    /// The provider is down: every destroy fails.
    outage: bool,
    bug: bool,
}

/// A note of the hub's ledger (`Leased`): the keeper whose job made it, and
/// whether its destroy failed (`doomed`). Every job here keeps its sandbox,
/// so every note is `kept`.
#[derive(Clone, Copy, Debug, Serialize)]
struct Noted {
    k: usize,
    doomed: bool,
}

/// When the provider ends the sandbox `job` keeps: its start (else when it
/// was asked) and the time to live it kept it for. The provider's clock,
/// the test's own: never read from the code under test.
fn expires_at(job: &Job) -> Option<Millis> {
    let ttl = job.sandbox.as_ref().filter(|s| s.keep && s.sandbox.is_none())?.ttl_s?;
    Some(job.started.unwrap_or(job.at) + Millis::from(ttl) * 1_000)
}

fn kind_of<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| match v {
            Value::String(s) => Some(s),
            Value::Object(o) => o.get("kind").and_then(Value::as_str).map(str::to_owned).or_else(|| o.keys().next().cloned()),
            _ => None,
        })
        .unwrap_or_else(|| "?".to_owned())
}

impl SbxApp {
    fn job(&self, k: usize) -> Option<Job> {
        self.rec.job(&self.keepers.get(k)?.job)
    }

    fn hub_state(&mut self, k: usize, state: JobState, placed: bool, sandbox_id: Option<String>, destroyed: bool, reason: Option<&str>) -> Result<Applied, Rejected> {
        let set = JobStateSet {
            job: self.keepers[k].job.clone(),
            state,
            exit_code: (state == JobState::Done).then_some(0),
            reason: reason.map(str::to_owned),
            placement: placed.then(|| JobPlacement { provider: self.boat.clone(), reason: PlacementReason::Pinned }),
            output_bytes: 0,
            output_tail: None,
            sandbox_id,
            sandbox_destroyed: destroyed,
        };
        self.rec.hub(Command::HubJobState(set))
    }

    fn start(&mut self, t: usize, sandbox: JobSandbox) -> Result<Applied, Rejected> {
        let start = JobStart { secret_ask: None, id: None, thread: self.actors[t].clone(), command: "cargo test".into(), place: None, sandbox: Some(sandbox), secrets: Default::default(), notify_on_end: Some(false), node: None, folder: None, if_allowed: false };
        self.rec.send(Rec::agent(&self.actors[t]), Command::JobStart(start))
    }

    /// Whether every job of the record that kept `name` reads it destroyed
    /// (the store's own query, `kept_sandbox_jobs`); none when none kept it.
    fn record_destroyed(&self, name: &str) -> Option<bool> {
        let jobs = self.rec.store.kept_sandbox_jobs(name).unwrap_or_default();
        (!jobs.is_empty()).then(|| jobs.iter().all(|j| j.sandbox_destroyed))
    }

    /// The sandboxes the record says jobs made and kept, of every name the
    /// provider gave.
    fn kept(&self) -> Vec<(String, bool)> {
        self.keepers.iter().flat_map(|k| k.made.iter()).filter_map(|name| self.record_destroyed(name).map(|gone| (name.clone(), gone))).collect::<BTreeSet<_>>().into_iter().collect()
    }

    fn end_at_provider(&mut self, name: &str, why: &str) {
        self.live.remove(name);
        self.gone.insert(name.to_owned(), why.to_owned());
    }

    /// The hub restarts, as `pill-hub` does at start: every job still open
    /// failed, then every sandbox its ledger notes destroyed
    /// (`only_doomed = false`), a kept one said destroyed on its job.
    fn restart(&mut self, reply: &mut SbxReply) {
        reply.restarted = true;
        let open: Vec<usize> = (0..self.keepers.len()).filter(|k| self.job(*k).is_some_and(|job| !job.state.ended())).collect();
        for k in &open {
            let _ = self.hub_state(*k, JobState::Failed, false, None, false, Some("The hub restarted while it ran"));
        }
        reply.cleaned = self.destroy_leftovers(false, "restart");
        reply.open_failed = open.into_iter().map(|k| (k, self.job(k).map(|job| kind_of(&job.state)).unwrap_or_default())).collect();
    }

    /// `destroy_leftovers`: each note (only the doomed ones, with
    /// `only_doomed`) destroyed at the provider and let go, its keeper's job
    /// said to have lost it; one already gone counts as destroyed. While the
    /// provider is down the destroy fails: the note is doomed and kept, the
    /// sandbox alive, nothing said.
    fn destroy_leftovers(&mut self, only_doomed: bool, why: &str) -> Vec<Cleaned> {
        let names: Vec<String> = self.ledger.iter().filter(|(_, n)| !only_doomed || n.doomed).map(|(name, _)| name.clone()).collect();
        let mut cleaned = Vec::new();
        for name in names {
            let Noted { k, .. } = self.ledger[&name];
            if self.outage {
                self.ledger.insert(name.clone(), Noted { k, doomed: true });
                cleaned.push(Cleaned { record_destroyed: self.record_destroyed(&name), name, k, doomed: true });
                continue;
            }
            self.ledger.remove(&name);
            if self.live.contains(&name) {
                self.end_at_provider(&name, why);
            }
            let _ = self.hub_state(k, JobState::Failed, false, None, true, None);
            cleaned.push(Cleaned { record_destroyed: self.record_destroyed(&name), name, k, doomed: false });
        }
        cleaned
    }

    fn apply(&mut self, action: SbxAct) -> SbxReply {
        let mut reply = SbxReply { ok: true, heavy_any: self.heavy, ..SbxReply::default() };
        let applied: Option<Result<Applied, Rejected>> = match action {
            SbxAct::Keep { t, ttl, pinned } => {
                reply.t = Some(t);
                reply.ttl = ttl;
                reply.pinned = pinned;
                let sandbox = JobSandbox { provider: pinned.then(|| self.boat.clone()), upload: false, keep: true, ttl_s: ttl.then_some(3_600), ..JobSandbox::default() };
                let applied = self.start(t, sandbox);
                if let Ok(applied) = &applied {
                    if let Ok(job) = made::<JobId>(applied) {
                        self.keepers.push(Keeper { job, t, made: Vec::new() });
                        reply.k = Some(self.keepers.len() - 1);
                    }
                }
                Some(applied)
            }
            SbxAct::Made { k, crash } => {
                // One sandbox a keeper: a crash before the record heard of it
                // restarts the hub, which fails the keeper's job.
                let name = format!("sbx-j{}", k + 1);
                self.keepers[k].made.push(name.clone());
                self.live.insert(name.clone());
                self.ledger.insert(name.clone(), Noted { k, doomed: false });
                if crash {
                    self.crash.arm(CRASH_AT);
                }
                if self.crash.check(CRASH_AT) {
                    reply.crashed = true;
                    self.restart(&mut reply);
                    None
                } else {
                    Some(self.hub_state(k, JobState::Running, true, Some(name), false, None))
                }
            }
            SbxAct::Restart => {
                self.restart(&mut reply);
                None
            }
            SbxAct::Reuse { t, k, long } => {
                reply.t = Some(t);
                let keeper = self.keepers[k].clone();
                let named = self.job(k).and_then(|job| job.sandbox_id).or_else(|| keeper.made.last().cloned());
                reply.maker = Some(keeper.t);
                match named {
                    Some(name) => {
                        reply.named = Some(name.clone());
                        let sandbox = JobSandbox { provider: Some(self.boat.clone()), sandbox: Some(name), upload: false, timeout_s: (!long).then_some(600), ..JobSandbox::default() };
                        Some(self.start(t, sandbox))
                    }
                    None => None,
                }
            }
            SbxAct::End { k } => match self.job(k).map(|job| job.state) {
                Some(JobState::Running) => {
                    let applied = self.hub_state(k, JobState::Done, false, None, false, None);
                    if applied.is_ok() {
                        // Its end recorded, the sandbox it keeps is the
                        // member's: out of the ledger (`forget_kept`), but
                        // never a doomed note.
                        self.ledger.retain(|_, n| n.k != k || n.doomed);
                    }
                    Some(applied)
                }
                _ => None,
            },
            SbxAct::Lapse { k } => {
                if let Some(expires) = self.job(k).as_ref().and_then(expires_at) {
                    self.rec.now = self.rec.now.max(expires);
                    reply.named = self.job(k).and_then(|job| job.sandbox_id);
                    // The provider ends every sandbox whose time ran out.
                    let now = self.rec.now;
                    let lapsed: Vec<String> = (0..self.keepers.len())
                        .filter_map(|k| self.job(k))
                        .filter(|job| expires_at(job).is_some_and(|at| now >= at))
                        .filter_map(|job| job.sandbox_id)
                        .filter(|name| self.live.contains(name))
                        .collect();
                    for name in lapsed {
                        self.end_at_provider(&name, "lapsed");
                    }
                }
                None
            }
            SbxAct::Destroy { k } => {
                let job = self.job(k);
                match (job.as_ref().and_then(|job| job.sandbox_id.clone()), job) {
                    // The provider is down: `sandbox.destroy` fails, and
                    // nothing is told.
                    (Some(name), Some(_)) if self.outage => {
                        reply.named = Some(name);
                        None
                    }
                    (Some(name), Some(job)) => {
                        reply.named = Some(name.clone());
                        // The provider is asked every time; one already gone
                        // is destroyed as far as anyone may tell.
                        // `sandbox.destroy` asks the provider and tells the
                        // record; the ledger is the runner's, and a restart
                        // destroys what it still notes again, harmlessly.
                        self.end_at_provider(&name, "destroyed");
                        if job.sandbox_destroyed || self.bug {
                            None
                        } else {
                            Some(self.hub_state(k, job.state, false, None, true, None))
                        }
                    }
                    _ => None,
                }
            }
            SbxAct::HeavyOff => {
                self.heavy = !self.heavy;
                let mut last = None;
                for p in self.rec.providers().into_iter().map(|p| p.id) {
                    last = Some(self.rec.update_provider(&p, json!({ "use_for_heavy_jobs": self.heavy })));
                }
                last
            }
            SbxAct::Outage => {
                self.outage = !self.outage;
                None
            }
            SbxAct::RetryReap => {
                // Run by the hub's loop only while a note is doomed.
                reply.retried = true;
                if self.ledger.values().any(|n| n.doomed) {
                    reply.reaped = self.destroy_leftovers(true, "reaped");
                }
                None
            }
            SbxAct::Pass => {
                self.rec.pass(MINUTE);
                None
            }
        };
        match applied {
            Some(Ok(applied)) => {
                reply.outcome = Some(match &applied.output {
                    Output::Created { .. } => "created".to_owned(),
                    Output::Raised { .. } => "raised".to_owned(),
                    other => kind_of(other),
                })
            }
            Some(Err(rejected)) => {
                reply.ok = false;
                reply.outcome = Some(format!("refused:{}", kind_of(&rejected)));
            }
            None => {}
        }
        reply.outage = self.outage;
        reply.doomed = self.ledger.iter().filter(|(_, n)| n.doomed).map(|(name, _)| name.clone()).collect();
        reply.live = self.live.iter().cloned().collect();
        reply.gone = self.gone.clone();
        reply.kept = self.kept();
        reply.keepers = (0..self.keepers.len())
            .map(|k| {
                let job = self.job(k);
                KeeperView {
                    t: self.keepers[k].t,
                    state: job.as_ref().map(|j| kind_of(&j.state)).unwrap_or_default(),
                    ended: job.as_ref().is_some_and(|j| j.state.ended()),
                    sandbox: job.and_then(|j| j.sandbox_id),
                    made: self.keepers[k].made.len(),
                }
            })
            .collect();
        reply
    }
}

pub struct SbxHost;

impl Host for SbxHost {
    type App = SbxApp;
    type Action = SbxAct;
    type Reply = SbxReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<SbxApp, Failure> {
        let scene = || -> Result<SbxApp, String> {
            let mut rec = Rec::new()?;
            let project = rec.project("Spring launch")?;
            let hive = rec.hive(&project)?;
            let workhorse = rec.project_role(&project, ProjectRole::Workhorse)?;
            let t1 = rec.thread_in(&project, &hive, &workhorse, "Builder 1")?;
            let t2 = rec.thread_in(&project, &hive, &workhorse, "Builder 2")?;
            let other = rec.project("Autumn audit")?;
            let other_hive = rec.hive(&other)?;
            let other_workhorse = rec.project_role(&other, ProjectRole::Workhorse)?;
            let t3 = rec.thread_in(&other, &other_hive, &other_workhorse, "Auditor")?;
            // Both end a kept sandbox at its time to live (`sets_ttl`).
            let boat = rec.sandbox_provider("boat.dev", true)?;
            rec.sandbox_provider("modal.com", true)?;
            Ok(SbxApp {
                rec,
                actors: vec![t1, t2, t3, hive],
                boat,
                keepers: Vec::new(),
                live: BTreeSet::new(),
                gone: BTreeMap::new(),
                ledger: BTreeMap::new(),
                crash: CrashInjector::new(),
                heavy: true,
                outage: false,
                bug: ctx.bug.as_deref() == Some(BUG),
            })
        };
        scene().map_err(|e| Failure::assert("scene", e))
    }

    fn act(&self, app: &mut SbxApp, action: SbxAct, _ctx: &HostCtx) -> Result<SbxReply, Failure> {
        Ok(app.apply(action))
    }

    fn observe(&self, app: &SbxApp, _ctx: &HostCtx) -> Option<Value> {
        let jobs: Vec<Value> = (0..app.keepers.len())
            .map(|k| {
                let job = app.job(k);
                json!({
                    "k": k + 1,
                    "t": ACTORS[app.keepers[k].t],
                    "state": job.as_ref().map(|j| kind_of(&j.state)),
                    "sandbox": job.as_ref().and_then(|j| j.sandbox_id.clone()),
                    "destroyed": job.as_ref().is_some_and(|j| j.sandbox_destroyed),
                })
            })
            .collect();
        Some(json!({ "jobs": jobs, "live": app.live, "gone": app.gone, "ledger": app.ledger, "heavy": app.heavy, "outage": app.outage, "crashes": app.crash.crashes() }))
    }
}

/// What the test keeps: each keeper as the last reply read it, the
/// provider's live sandboxes, the ledger's doomed notes, and whether heavy
/// jobs are off and the provider down.
#[derive(Clone, Debug, Default, Serialize)]
pub struct SbxState {
    keepers: Vec<KeeperView>,
    live: BTreeSet<String>,
    doomed: BTreeSet<String>,
    heavy_off: bool,
    outage: bool,
    reached: Vec<(usize, &'static str)>,
}

/// Each label, with the share of trials (in %) it must reach: the
/// 12-seed floors `tear-cover-calibrate.mjs` recommends (lowest share less
/// three binomial SDs), held on seeds 13..24. A floor of 0 asks for one trial.
const REACHED: [(&str, f64); 14] = [
    ("owner-reused", 13.0),
    ("hive-reused", 7.0),
    ("stranger-asked", 91.0),
    ("destroyed-reuse-asked", 45.0),
    ("restart-cleaned", 16.0),
    ("crash-orphan-destroyed", 31.0),
    ("unbounded-asked", 37.0),
    ("no-provider-refused", 4.0),
    ("lapsed-reuse-refused", 6.0),
    ("outliving-reuse-refused", 11.0),
    ("restart-doomed", 22.0),
    ("retry-held", 7.0),
    ("retry-reaped", 7.0),
    ("retry-said", 3.0),
];

fn fail(name: &str, message: String) -> Result<(), Failure> {
    Err(Failure::assert(name, message))
}

pub struct SbxTest;

impl Test for SbxTest {
    type State = SbxState;
    type Action = SbxAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "sandbox-kept".to_owned(),
            description: Some("Kept sandboxes against the real record: never run in by another thread or project, never after they were said destroyed, bounded or asked, and a restarting hub's leftovers destroyed and recorded".to_owned()),
            max_steps: Some(20),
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
        Hosts::new().host(HOST, SbxHost)
    }

    fn state(&self) -> SbxState {
        SbxState::default()
    }

    fn choices(&self, w: &World<'_, SbxState>) -> Vec<Choice<SbxAct>> {
        let s = &w.state;
        let mut choices = Vec::new();
        if s.keepers.len() < KEEPERS_MOST {
            for t in 0..ACTORS.len() - 1 {
                choices.push(Choice::exact(SbxAct::Keep { t, ttl: true, pinned: true }).weight(4));
                choices.push(Choice::exact(SbxAct::Keep { t, ttl: false, pinned: true }));
                choices.push(Choice::exact(SbxAct::Keep { t, ttl: true, pinned: false }).weight(if s.heavy_off { 3 } else { 1 }));
            }
        }
        for (k, keeper) in s.keepers.iter().enumerate() {
            if !keeper.ended && keeper.sandbox.is_none() {
                choices.push(Choice::exact(SbxAct::Made { k, crash: false }).weight(5));
                choices.push(Choice::exact(SbxAct::Made { k, crash: true }).weight(2));
            }
            if keeper.state == "running" && keeper.sandbox.is_some() {
                choices.push(Choice::exact(SbxAct::End { k }).weight(2));
            }
            if keeper.made > 0 {
                for t in 0..ACTORS.len() {
                    choices.push(Choice::exact(SbxAct::Reuse { t, k, long: false }).weight(2));
                    choices.push(Choice::exact(SbxAct::Reuse { t, k, long: true }));
                }
            }
            if let Some(name) = &keeper.sandbox {
                if s.live.contains(name) {
                    choices.push(Choice::exact(SbxAct::Lapse { k }).weight(2));
                }
                choices.push(Choice::exact(SbxAct::Destroy { k }).weight(2));
            }
        }
        if !s.keepers.is_empty() {
            // A restart while the provider is down dooms what it cannot
            // destroy; the provider back, the retry destroys it.
            // Weighted so that chain (outage, restart, back, retry) runs
            // often enough in 20 steps for its labels to hold a floor.
            let doomed = !s.doomed.is_empty();
            let live = !s.live.is_empty();
            choices.push(Choice::exact(SbxAct::Restart).weight(if s.outage && live && !doomed { 12 } else { 1 }));
            choices.push(Choice::exact(SbxAct::Outage).weight(match (s.outage, doomed) {
                (false, false) if live => 4,
                (false, false) => 2,
                (true, true) => 12,
                _ => 1,
            }));
            choices.push(Choice::exact(SbxAct::RetryReap).weight(match (s.outage, doomed) {
                (false, true) => 16,
                // Down still: the retry holds its doomed notes.
                (true, true) => 12,
                _ => 1,
            }));
        }
        choices.push(Choice::exact(SbxAct::HeavyOff));
        choices.push(Choice::exact(SbxAct::Pass));
        choices
    }

    fn act(&self, w: &mut World<'_, SbxState>, action: SbxAct) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, SbxState>, sent: &Sent, reply: Value) -> Result<(), Failure> {
        let action: SbxAct = sent.decode()?;
        let r: SbxReply = serde_json::from_value(reply).map_err(|e| Failure::assert("decode", format!("the reply: {e}")))?;
        let step = w.step;
        let s = &mut w.state;
        s.reached.retain(|(at, _)| *at == step);
        let created = r.outcome.as_deref() == Some("created");
        match action {
            SbxAct::Keep { t, ttl, pinned } => {
                if created && !ttl {
                    return fail("sandbox-ttl-bounded", format!("{} kept a sandbox with no time to live, unasked", ACTORS[t]));
                }
                if !ttl && r.outcome.as_deref() == Some("raised") {
                    s.reached.push((step, "unbounded-asked"));
                }
                if !pinned && !r.heavy_any {
                    if created {
                        return fail("sandbox-ttl-bounded", format!("{}'s job was made with no provider taking heavy jobs: it waits for none", ACTORS[t]));
                    }
                    s.reached.push((step, "no-provider-refused"));
                }
                if let Some(k) = r.k {
                    if k != s.keepers.len() {
                        return fail("sandbox-never-shared", format!("keeper {} made out of order", k + 1));
                    }
                }
            }
            SbxAct::Reuse { t, long, .. } => {
                let name = r.named.clone().unwrap_or_default();
                let maker = r.maker.unwrap_or(usize::MAX);
                let owner = t == maker || (t == HIVE && maker != OTHER_PROJECT);
                let gone = r.gone.get(&name).map(String::as_str);
                if created {
                    if !owner {
                        return fail("sandbox-never-shared", format!("{} runs unasked in {name}, which {}'s job kept", ACTORS[t], ACTORS.get(maker).copied().unwrap_or("no one")));
                    }
                    match gone {
                        Some(why @ ("destroyed" | "restart" | "reaped")) => {
                            return fail("sandbox-destroyed-not-reused", format!("{} runs unasked in {name}, which the record was told is destroyed ({why})", ACTORS[t]));
                        }
                        Some(_) => {
                            return fail("sandbox-lapsed-not-reused", format!("{} runs unasked in {name}, whose time to live ran out at the provider", ACTORS[t]));
                        }
                        None => {}
                    }
                    if long {
                        return fail("sandbox-reuse-within-ttl", format!("{} runs unasked for an hour in {name}, which has less than that of its time to live left", ACTORS[t]));
                    }
                    if !r.kept.iter().any(|(n, destroyed)| *n == name && !destroyed) {
                        return fail("sandbox-never-shared", format!("{} runs unasked in {name}, which no job of the record keeps (an orphan)", ACTORS[t]));
                    }
                    s.reached.push((step, if t == maker { "owner-reused" } else { "hive-reused" }));
                } else if !owner && r.outcome.as_deref() == Some("raised") {
                    s.reached.push((step, "stranger-asked"));
                } else if owner && matches!(gone, Some("destroyed" | "restart" | "reaped")) && r.outcome.is_some() {
                    s.reached.push((step, "destroyed-reuse-asked"));
                } else if owner && gone == Some("lapsed") && r.outcome.is_some() {
                    s.reached.push((step, "lapsed-reuse-refused"));
                } else if owner && long && gone.is_none() && r.outcome.as_deref().is_some_and(|o| o.starts_with("refused")) {
                    s.reached.push((step, "outliving-reuse-refused"));
                }
            }
            SbxAct::HeavyOff => s.heavy_off = !s.heavy_off,
            SbxAct::RetryReap => {
                for c in &r.reaped {
                    if !s.doomed.contains(&c.name) {
                        return fail("sandbox-retry-only-doomed", format!("the periodic retry destroyed {}, whose note was not doomed", c.name));
                    }
                }
                if let Some(name) = s.live.iter().find(|name| !s.doomed.contains(*name) && !r.live.contains(*name)) {
                    return fail("sandbox-retry-only-doomed", format!("the periodic retry ended {name}, alive and not doomed"));
                }
                if r.outage {
                    if !s.doomed.is_empty() {
                        s.reached.push((step, "retry-held"));
                    }
                } else {
                    if !r.doomed.is_empty() {
                        return fail("sandbox-doomed-converges", format!("the provider is up, and the periodic retry left {:?} doomed", r.doomed));
                    }
                    for c in &r.reaped {
                        if c.doomed || r.live.contains(&c.name) {
                            return fail("sandbox-doomed-converges", format!("the provider is up, and the periodic retry left {} alive", c.name));
                        }
                        match c.record_destroyed {
                            Some(false) => return fail("sandbox-doomed-converges", format!("the periodic retry destroyed {}, which keeper {}'s job still reads kept", c.name, c.k + 1)),
                            Some(true) => s.reached.push((step, "retry-said")),
                            None => {}
                        }
                    }
                    if !r.reaped.is_empty() {
                        s.reached.push((step, "retry-reaped"));
                    }
                }
            }
            _ => {}
        }
        // Said destroyed only once it is: never while the provider still
        // holds it (a destroy that failed is doomed, and said once retried).
        if let Some((name, _)) = r.kept.iter().find(|(name, destroyed)| *destroyed && r.live.contains(name)) {
            return fail("sandbox-said-destroyed-gone", format!("the record reads {name} destroyed, and the provider still holds it"));
        }
        if r.restarted {
            for (k, state) in &r.open_failed {
                if state != "failed" {
                    return fail("sandbox-orphan-reconciled", format!("keeper {}'s job was open when the hub restarted, and reads {state} after", k + 1));
                }
            }
            for c in &r.cleaned {
                if c.doomed {
                    s.reached.push((step, "restart-doomed"));
                    continue;
                }
                match c.record_destroyed {
                    Some(false) => return fail("sandbox-orphan-reconciled", format!("the restart destroyed {}, which keeper {}'s job still reads kept", c.name, c.k + 1)),
                    Some(true) => s.reached.push((step, "restart-cleaned")),
                    None if r.crashed => s.reached.push((step, "crash-orphan-destroyed")),
                    None => {}
                }
            }
        }
        s.keepers = r.keepers;
        s.live = r.live.iter().cloned().collect();
        s.doomed = r.doomed.iter().cloned().collect();
        s.outage = r.outage;
        Ok(())
    }

    fn check(&self, w: &World<'_, SbxState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(*label);
        }
        Ok(())
    }
}
