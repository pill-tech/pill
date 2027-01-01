//! `sandbox-jobs`: two threads' sandbox jobs, each of a project of its own,
//! on a workspace of three sandbox providers, against the real record
//! (`reduce/job.rs`, `reduce/places.rs`, `reduce/reach.rs`) and the real
//! placement (`pill_proto::sandbox_jobs::job_providers_for`), while the
//! member reorders the providers, turns heavy jobs on and off for them and
//! sets whose work they reach (`reach.set`) between starts.
//!
//! The member starts jobs for `t1` and `t2` (a thread's end wakes it:
//! `notify_on_end`), pinned to a provider or not, keeping their sandbox or
//! not, of a size or with a GPU, or in a sandbox a job kept. The hub places
//! a job as `pill-hub`'s `jobs.rs` does: its thread's reach read as it takes
//! the job (`Placed.reaching`; one narrowed later is the next job's), on the
//! first provider `job_providers_for` gives, failing over to the next when
//! one fails, and says so (`hub.job_state` running, with its placement and
//! the sandbox it made and keeps); it ends jobs, destroys kept sandboxes
//! after they ended, and says late or repeated words of jobs that already
//! ended. Threads and the member stop jobs (`job.stop`); threads read ended
//! jobs' output (`hub.job_observed`).
//!
//! What the record and the placement promise:
//!
//! - a job that ended never runs again nor ends otherwise: a later word is
//!   skipped and changes nothing, but that the sandbox it kept is destroyed,
//!   and which one that is, with the provider it is on, where a job that
//!   asked to keep the one it makes ended before the record was told: taken
//!   from the first word that says, once, or nothing would lead back to it,
//!   and destroyed at once if the same word says that too
//!   (`job-terminal-immutable`);
//! - a job pinned to a provider, or naming a sandbox, never moves to
//!   another; an unpinned one goes only to providers that take heavy jobs
//!   and can take it, in the workspace's order (`job-provider-pin-respected`);
//! - a job is never started pinned to a provider whose reach leaves its
//!   thread's work out, nor placed on one, pinned or not; with none in reach
//!   it fails, never placed (`job-provider-reach-respected`);
//! - a job keeps the first sandbox it made, and only when it asked to keep
//!   one; a destroyed sandbox stays destroyed (`job-sandbox-id-write-once`);
//! - a stop before a job started ends it; its own thread's stop of a
//!   running job marks it, ending nothing; reading a running job's output
//!   counts no one told, and reading an ended one's counts the reader once
//!   (`job-stop-and-observe-sound`).
//!
//! Ids the record makes carry random bits: replies and snapshots name jobs
//! `j1`.., providers `p1`..`p3` (in the order they were added) and threads
//! `t1`, `t2`. The sandboxes the hub makes are named after their job
//! (`sbx-j1`, then `sbx-j1-2` on its next provider).
//!
//! Planted bug `job-failover-ignores-pin`: the hub's placement drops the
//! provider a job names before it asks `job_providers_for`, so a pinned job is
//! placed, and fails over, wherever heavy jobs go.

use pill_proto::command::*;
use pill_proto::sandbox_jobs::{job_providers_for, JobPlacement, PlacementReason};
use pill_proto::*;
use pill_record::{SqliteStore, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use crate::world::{Rec, MINUTE};

pub const BUG: &str = "job-failover-ignores-pin";
const HOST: &str = "record";
const THREADS: usize = 2;
/// The most jobs a trial starts: few, so the same ones are raced.
const JOBS_MOST: usize = 5;
/// The providers, as the scene adds them: boat.dev and Modal take heavy
/// jobs, E2B not (until the member turns it on).
const PROVIDERS: [&str; 3] = ["boat.dev", "modal.com", "e2b.dev"];

/// A job as the member asks it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobAsk {
    /// Pinned to provider `p` (0..3).
    #[serde(default)]
    pub pin: Option<usize>,
    #[serde(default)]
    pub keep: bool,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub gpu: bool,
    /// In the sandbox job `j` kept.
    #[serde(default)]
    pub reuse: Option<usize>,
}

/// Who says to stop a job.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Stopper {
    /// The thread it runs for, whose end it wakes.
    Own,
    /// The other thread, of another project, which answers for no job of its.
    Other,
    Member,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Done,
    Failed,
    Stopped,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum JobAct {
    /// The member starts a job for thread `t`.
    Start { t: usize, ask: JobAsk },
    /// The hub places job `j` on the first provider it may run on.
    Place { j: usize },
    /// Job `j`'s provider fails under it: the hub moves it to the next.
    Failover { j: usize },
    /// Job `j` ends, as its sandbox says.
    End { j: usize, how: End },
    /// The sandbox job `j` kept is destroyed.
    Destroy { j: usize },
    /// A late word of job `j`, reordered behind its end: that it runs (on
    /// another provider), or that it ended otherwise.
    Late { j: usize, how: Option<End> },
    /// One late word of job `j`, which ended, that both names the sandbox it
    /// made and says it is destroyed.
    LateGone { j: usize },
    /// Someone stops job `j`.
    Stop { j: usize, by: Stopper },
    /// Thread `t` reads what job `j` printed.
    Observe { j: usize, t: usize },
    /// The member moves the first provider last.
    Reorder,
    /// The member turns heavy jobs on or off for provider `p`.
    ToggleHeavy { p: usize },
    /// The member keeps provider `p` for thread `t`'s project alone, or
    /// (none) lets it serve every work again.
    Reach { p: usize, t: Option<usize> },
    /// A minute passes.
    Pass,
}

/// A job as the record holds it, in the trial's names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobView {
    pub thread: String,
    pub state: String,
    pub ended: bool,
    pub exit_code: Option<i32>,
    /// `[provider, reason]`.
    pub placement: Option<(String, String)>,
    pub keep: bool,
    pub pinned: Option<String>,
    pub sandbox_named: Option<String>,
    pub sandbox_id: Option<String>,
    pub sandbox_destroyed: bool,
    pub self_stopped: bool,
    pub notify: Option<String>,
    pub notified: Vec<String>,
}

/// Where a word of the hub's (`hub.job_state`) put a job, the sandbox it said
/// the job made and keeps, and whether it said that one is destroyed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Said {
    /// `[provider, reason]`.
    pub placement: Option<(String, String)>,
    pub sandbox_id: Option<String>,
    pub destroyed: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct JobReply {
    /// The job the action was about, if any.
    pub j: Option<usize>,
    /// The record took the command (or the action sent none).
    pub ok: bool,
    /// The record's answer by kind (`done`, `skipped`, …), or why it refused.
    pub output: Option<String>,
    pub before: Option<JobView>,
    pub after: Option<JobView>,
    /// What the hub said of the job, if the action was its word.
    pub said: Option<Said>,
    /// The providers the hub's placement gave the job, in order.
    pub candidates: Vec<String>,
    /// For checking them: the providers that take heavy jobs, reach its
    /// thread's work and can take this one, in the workspace's order, and
    /// every one that takes heavy jobs and reaches it at all.
    pub eligible: Vec<String>,
    pub heavy: Vec<String>,
    /// The providers that reach its thread's work, heavy jobs or not.
    pub in_reach: Vec<String>,
    /// The ones that take heavy jobs, whose reach leaves its work out.
    pub out_of_reach: Vec<String>,
    /// Every job after the command, `j1` first.
    pub all: Vec<JobView>,
}

/// What the hub keeps of a job it placed: the providers it may run on, in
/// order, and which it is on.
#[derive(Clone, Debug, Default)]
struct Placed {
    candidates: Vec<SandboxProviderId>,
    at: usize,
}

pub struct JobApp {
    rec: Rec,
    /// `t1` and `t2`, and the project each is in.
    threads: Vec<ThreadId>,
    projects: Vec<ProjectId>,
    /// Provider ids in the order they were added: `p1`..`p3`.
    providers: Vec<SandboxProviderId>,
    jobs: Vec<JobId>,
    placed: Vec<Option<Placed>>,
    /// The hub's word in the action being applied.
    said: Option<Said>,
    bug: bool,
}

fn kind_of<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| match v {
            Value::String(s) => Some(s),
            Value::Object(o) => o.get("kind").or_else(|| o.get("why")).and_then(Value::as_str).map(str::to_owned),
            _ => None,
        })
        .unwrap_or_else(|| "?".to_owned())
}

/// The record's rows as a reach reads them, as `pill-hub`'s `reach.rs` does.
struct Look<'a>(&'a SqliteStore);

impl ReachLookup for Look<'_> {
    type Error = StoreError;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, StoreError> {
        self.0.find::<Thread>(id.as_str())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, StoreError> {
        self.0.find::<Project>(id.as_str())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, StoreError> {
        self.0.find::<Compartment>(id.as_str())
    }
}

fn state_name(state: JobState) -> String {
    kind_of(&state)
}

impl JobApp {
    fn p(&self, id: &SandboxProviderId) -> String {
        self.providers.iter().position(|p| p == id).map_or_else(|| "another provider".to_owned(), |at| format!("p{}", at + 1))
    }

    fn t(&self, id: &ThreadId) -> String {
        self.threads.iter().position(|t| t == id).map_or_else(|| "someone else".to_owned(), |at| format!("t{}", at + 1))
    }

    fn placement(&self, p: &JobPlacement) -> (String, String) {
        (self.p(&p.provider), p.reason.as_str().to_owned())
    }

    fn view_of(&self, job: &Job) -> JobView {
        JobView {
            thread: self.t(&job.thread),
            state: state_name(job.state),
            ended: job.state.ended(),
            exit_code: job.exit_code,
            placement: job.placement.as_ref().map(|p| self.placement(p)),
            keep: job.sandbox.as_ref().is_some_and(|s| s.keep),
            pinned: job.sandbox.as_ref().and_then(|s| s.provider.as_ref()).map(|p| self.p(p)),
            sandbox_named: job.sandbox.as_ref().and_then(|s| s.sandbox.clone()),
            sandbox_id: job.sandbox_id.clone(),
            sandbox_destroyed: job.sandbox_destroyed,
            self_stopped: job.self_stopped,
            notify: job.notify_thread.as_ref().map(|t| self.t(t)),
            notified: job.notified_threads.iter().map(|t| self.t(t)).collect(),
        }
    }

    fn view(&self, j: usize) -> Option<JobView> {
        let job = self.rec.job(self.jobs.get(j)?)?;
        Some(self.view_of(&job))
    }

    fn all(&self) -> Vec<JobView> {
        (0..self.jobs.len()).filter_map(|j| self.view(j)).collect()
    }

    /// What thread `id`'s work reaches as, read from the record now.
    fn reaching(&self, id: &ThreadId) -> Result<Reaching, String> {
        let row = self.rec.thread(id).ok_or_else(|| "its thread is gone".to_owned())?;
        reaching_of(&row, &Look(&self.rec.store)).map_err(|e| format!("its reach: {e}"))
    }

    /// The hub's placement: the providers `job_providers_for` gives thread
    /// `of`'s job, in order. With the planted bug, asked without the
    /// provider it names.
    fn candidates(&self, of: &ThreadId, asked: &JobSandbox) -> Result<Vec<SandboxProviderId>, String> {
        let providers = self.rec.providers();
        let reaching = self.reaching(of)?;
        let mut asked = asked.clone();
        if self.bug {
            asked.provider = None;
        }
        job_providers_for(&providers, &asked, Some(&reaching)).map(|found| found.into_iter().map(|p| p.id.clone()).collect())
    }

    /// Whether `provider` serves thread `of`'s work, told from the reach the
    /// trial set (its project's alone, or every work's), never by the rule
    /// the placement itself weighs it with.
    fn reaches(&self, provider: &SandboxProvider, of: &ThreadId) -> bool {
        let project = self.threads.iter().position(|t| t == of).map(|t| &self.projects[t]);
        match provider.reach.as_ref().map(|r| &r.projects) {
            None => true,
            Some(ProjectReach::Only { projects }) => project.is_some_and(|p| projects.contains(p)),
            Some(_) => false,
        }
    }

    /// What the placement should give, for the test to hold it to: the
    /// providers that take heavy jobs, reach the work and can take this one,
    /// in order; every one that takes heavy jobs and reaches it; every one
    /// that reaches it; and the ones for heavy jobs that do not.
    fn expect(&self, reply: &mut JobReply, of: &ThreadId, asked: &JobSandbox) {
        let (reach, not): (Vec<SandboxProvider>, Vec<SandboxProvider>) = self.rec.providers().into_iter().partition(|p| self.reaches(p, of));
        reply.eligible = reach.iter().filter(|p| p.use_for_heavy_jobs && p.check_job_request(asked).is_ok()).map(|p| self.p(&p.id)).collect();
        reply.heavy = reach.iter().filter(|p| p.use_for_heavy_jobs).map(|p| self.p(&p.id)).collect();
        reply.in_reach = reach.iter().map(|p| self.p(&p.id)).collect();
        reply.out_of_reach = not.iter().filter(|p| p.use_for_heavy_jobs).map(|p| self.p(&p.id)).collect();
    }

    fn hub_state(&mut self, j: usize, state: JobState, placement: Option<JobPlacement>, sandbox_id: Option<String>, destroyed: bool) -> Result<Applied, Rejected> {
        let exit_code = match state {
            JobState::Done => Some(0),
            JobState::Failed => Some(1),
            _ => None,
        };
        self.said = Some(Said { placement: placement.as_ref().map(|p| self.placement(p)), sandbox_id: sandbox_id.clone(), destroyed });
        let set = JobStateSet {
            job: self.jobs[j].clone(),
            state,
            exit_code,
            reason: (state == JobState::Failed).then(|| "the sandbox said so".to_owned()),
            placement,
            output_bytes: 0,
            output_tail: None,
            sandbox_id,
            sandbox_destroyed: destroyed,
        };
        self.rec.hub(Command::HubJobState(set))
    }

    fn sandbox_name(j: usize, at: usize) -> String {
        if at == 0 { format!("sbx-j{}", j + 1) } else { format!("sbx-j{}-{}", j + 1, at + 1) }
    }

    fn apply(&mut self, action: JobAct) -> Result<JobReply, Failure> {
        let mut reply = JobReply { ok: true, ..JobReply::default() };
        self.said = None;
        let j = match &action {
            JobAct::Place { j } | JobAct::Failover { j } | JobAct::End { j, .. } | JobAct::Destroy { j } | JobAct::Late { j, .. } | JobAct::LateGone { j } | JobAct::Stop { j, .. } | JobAct::Observe { j, .. } => Some(*j),
            _ => None,
        };
        reply.j = j;
        reply.before = j.and_then(|j| self.view(j));
        let job = j.and_then(|j| self.rec.job(&self.jobs[j]));
        let of = job.as_ref().map(|job| job.thread.clone());
        let asked = job.and_then(|job| job.sandbox);
        let applied: Option<Result<Applied, Rejected>> = match action {
            JobAct::Start { t, ask } => {
                let reuse = ask.reuse.and_then(|r| self.view(r)).and_then(|v| v.sandbox_id);
                let sandbox = JobSandbox {
                    provider: ask.pin.map(|p| self.providers[p].clone()),
                    sandbox: reuse.clone(),
                    upload: false,
                    keep: ask.keep && reuse.is_none(),
                    ttl_s: (ask.keep && reuse.is_none()).then_some(3_600),
                    size: ask.size.clone(),
                    gpu: ask.gpu.then(|| "T4".to_owned()),
                    ..JobSandbox::default()
                };
                let start = JobStart {
                    secret_ask: None,
                    id: None,
                    thread: self.threads[t].clone(),
                    command: "cargo test".into(),
                    place: None,
                    sandbox: Some(sandbox),
                    secrets: Default::default(),
                    notify_on_end: Some(true),
                    node: None,
                    folder: None,
                    if_allowed: false,
                };
                let applied = self.rec.send(self.rec.member(), Command::JobStart(start));
                if let Ok(applied) = &applied {
                    if let Output::Created { row } = &applied.output {
                        if let Ok(id) = row.id.parse::<JobId>() {
                            self.jobs.push(id);
                            self.placed.push(None);
                            reply.j = Some(self.jobs.len() - 1);
                        }
                    }
                }
                Some(applied)
            }
            JobAct::Place { j } => {
                let asked = asked.unwrap_or_default();
                match of.ok_or_else(|| "no such job".to_owned()).and_then(|of| self.candidates(&of, &asked)) {
                    Ok(found) => {
                        let first = found[0].clone();
                        let reason = if asked.provider.is_some() || asked.sandbox.is_some() { PlacementReason::Pinned } else { PlacementReason::Primary };
                        reply.candidates = found.iter().map(|p| self.p(p)).collect();
                        self.placed[j] = Some(Placed { candidates: found, at: 0 });
                        let made = (asked.keep && asked.sandbox.is_none()).then(|| Self::sandbox_name(j, 0));
                        Some(self.hub_state(j, JobState::Running, Some(JobPlacement { provider: first, reason }), made, false))
                    }
                    Err(_) => Some(self.hub_state(j, JobState::Failed, None, None, false)),
                }
            }
            JobAct::Failover { j } => {
                let asked = asked.unwrap_or_default();
                let Some(mut placed) = self.placed[j].clone() else { return self.finish(reply, None) };
                placed.at += 1;
                reply.candidates = placed.candidates.iter().map(|p| self.p(p)).collect();
                let applied = match placed.candidates.get(placed.at).cloned() {
                    Some(next) => {
                        let made = (asked.keep && asked.sandbox.is_none()).then(|| Self::sandbox_name(j, placed.at));
                        let reason = if asked.provider.is_some() || asked.sandbox.is_some() { PlacementReason::Pinned } else { PlacementReason::Failover };
                        self.hub_state(j, JobState::Running, Some(JobPlacement { provider: next, reason }), made, false)
                    }
                    // Every provider it may run on failed: it fails.
                    None => self.hub_state(j, JobState::Failed, None, None, false),
                };
                self.placed[j] = Some(placed);
                Some(applied)
            }
            JobAct::End { j, how } => {
                let state = match how {
                    End::Done => JobState::Done,
                    End::Failed => JobState::Failed,
                    End::Stopped => JobState::Stopped,
                };
                Some(self.hub_state(j, state, None, None, false))
            }
            JobAct::Destroy { j } => {
                let state = self.rec.job(&self.jobs[j]).map_or(JobState::Running, |job| job.state);
                if state == JobState::Queued {
                    None
                } else {
                    Some(self.hub_state(j, state, None, None, true))
                }
            }
            JobAct::Late { j, how } => {
                let state = match how {
                    None => JobState::Running,
                    Some(End::Done) => JobState::Done,
                    Some(End::Failed) => JobState::Failed,
                    Some(End::Stopped) => JobState::Stopped,
                };
                // Said of another provider, with a sandbox the record was
                // never told of: a job that asked to keep the one it makes,
                // and ended before the record was told which, takes this one
                // as the one it kept; any other job is left as it was.
                let other = self.providers.last().cloned().map(|provider| JobPlacement { provider, reason: PlacementReason::Failover });
                Some(self.hub_state(j, state, other, Some(format!("sbx-late-j{}", j + 1)), false))
            }
            JobAct::LateGone { j } => {
                // The sandbox it kept, or a first name for it where the
                // record was told none.
                let row = self.rec.job(&self.jobs[j]);
                let state = row.as_ref().map_or(JobState::Stopped, |job| job.state);
                let made = row.and_then(|job| job.sandbox_id).unwrap_or_else(|| format!("sbx-late-j{}", j + 1));
                let other = self.providers.last().cloned().map(|provider| JobPlacement { provider, reason: PlacementReason::Failover });
                Some(self.hub_state(j, state, other, Some(made), true))
            }
            JobAct::Stop { j, by } => {
                let thread = self.rec.job(&self.jobs[j]).map(|job| job.thread);
                let actor = match (by, thread) {
                    (Stopper::Member, _) | (_, None) => self.rec.member(),
                    (Stopper::Own, Some(thread)) => Rec::agent(&thread),
                    (Stopper::Other, Some(thread)) => {
                        let other = self.threads.iter().find(|t| **t != thread).cloned().unwrap_or(thread);
                        Rec::agent(&other)
                    }
                };
                Some(self.rec.send(actor, Command::JobStop(OnJob { job: self.jobs[j].clone() })))
            }
            JobAct::Observe { j, t } => Some(self.rec.hub(Command::HubJobObserved(JobObserved { job: self.jobs[j].clone(), thread: self.threads[t].clone(), turn: None }))),
            JobAct::Reorder => {
                let mut order: Vec<SandboxProviderId> = self.rec.providers().into_iter().map(|p| p.id).collect();
                order.rotate_left(1);
                let actor = self.rec.member();
                Some(self.rec.send(actor, Command::SandboxProviderReorder(SandboxProviderReorder { providers: order, sandboxes_at_once: None, threads_at_once: None, jobs_at_once: None })))
            }
            JobAct::ToggleHeavy { p } => {
                let heavy = self.rec.providers().iter().find(|row| row.id == self.providers[p]).is_some_and(|row| row.use_for_heavy_jobs);
                let id = self.providers[p].clone();
                Some(self.rec.update_provider(&id, json!({ "use_for_heavy_jobs": !heavy })))
            }
            JobAct::Reach { p, t } => {
                let reach = t.map(|t| Reach { projects: ProjectReach::Only { projects: vec![self.projects[t].clone()] }, ..Reach::nowhere() });
                let set = ReachSet { target: ReachTarget::SandboxProvider { provider: self.providers[p].clone() }, inherit: reach.is_none(), reach, force: true };
                Some(self.rec.send(self.rec.member(), Command::ReachSet(set)))
            }
            JobAct::Pass => {
                self.rec.pass(MINUTE);
                None
            }
        };
        self.finish(reply, applied)
    }

    fn finish(&self, mut reply: JobReply, applied: Option<Result<Applied, Rejected>>) -> Result<JobReply, Failure> {
        match applied {
            Some(Ok(applied)) => reply.output = Some(kind_of(&applied.output)),
            Some(Err(rejected)) => {
                reply.ok = false;
                reply.output = Some(format!("refused: {}", kind_of(&rejected)));
            }
            None => {}
        }
        reply.said = self.said.clone();
        if let Some(j) = reply.j {
            reply.after = self.view(j);
            if let Some(job) = self.rec.job(&self.jobs[j]) {
                let asked = job.sandbox.unwrap_or_default();
                self.expect(&mut reply, &job.thread, &asked);
            }
        }
        reply.all = self.all();
        Ok(reply)
    }
}

pub struct JobHost;

impl Host for JobHost {
    type App = JobApp;
    type Action = JobAct;
    type Reply = JobReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<JobApp, Failure> {
        let scene = || -> Result<JobApp, String> {
            let mut rec = Rec::new()?;
            // Each thread in a project of its own, so a provider's reach can
            // take in the work of one and leave out the other's.
            let (mut threads, mut projects) = (Vec::new(), Vec::new());
            for n in 1..=THREADS {
                let project = rec.project(&format!("Launch {n}"))?;
                let hive = rec.hive(&project)?;
                let workhorse = rec.project_role(&project, ProjectRole::Workhorse)?;
                threads.push(rec.thread_in(&project, &hive, &workhorse, &format!("Builder {n}"))?);
                projects.push(project);
            }
            let mut providers = Vec::new();
            for (at, plugin) in PROVIDERS.iter().enumerate() {
                providers.push(rec.sandbox_provider(plugin, at < 2)?);
            }
            // Sizes up to xlarge on boat.dev and E2B, large on Modal, whose
            // GPUs are allowed: a job of some size or with a GPU is passed
            // over by the providers that cannot take it.
            for (at, sizing) in [json!({ "max_size": "xlarge" }), json!({ "max_size": "large", "allow_gpu": true }), json!({ "max_size": "xlarge" })].into_iter().enumerate() {
                rec.update_provider(&providers[at], sizing).map_err(|r| format!("`sandbox_provider.update` was refused while setting the scene: {r}"))?;
            }
            Ok(JobApp { rec, threads, projects, providers, jobs: Vec::new(), placed: Vec::new(), said: None, bug: ctx.bug.as_deref() == Some(BUG) })
        };
        scene().map_err(|e| Failure::assert("scene", e))
    }

    fn act(&self, app: &mut JobApp, action: JobAct, _ctx: &HostCtx) -> Result<JobReply, Failure> {
        app.apply(action)
    }

    fn observe(&self, app: &JobApp, _ctx: &HostCtx) -> Option<Value> {
        let providers: Vec<Value> = app.rec.providers().iter().map(|p| json!({ "p": app.p(&p.id), "heavy": p.use_for_heavy_jobs, "reaches": app.threads.iter().filter(|t| app.reaches(p, t)).map(|t| app.t(t)).collect::<Vec<_>>() })).collect();
        Some(json!({ "jobs": app.all(), "providers": providers }))
    }
}

/// What the test keeps: each job as it last saw it, and the labels the last
/// step reached.
#[derive(Clone, Debug, Default, Serialize)]
pub struct JobsState {
    seen: Vec<JobView>,
    reached: Vec<(usize, &'static str)>,
}

const REACHED: [&str; 11] = ["passed-over-out-of-reach", "none-in-reach-fails", "pinned-job", "failover-move", "kept-sandbox-destroyed-after-end", "kept-sandbox-named-after-end", "kept-sandbox-named-and-destroyed-at-once", "self-stop-running", "observe-before-end", "observe-after-end", "terminal-ignored"];

fn fail(name: &str, message: String) -> Result<(), Failure> {
    Err(Failure::assert(name, message))
}

pub struct JobTest;

/// A job that had ended as `was`, after the hub said `said` of it (none: the
/// record took no word of it). Nothing of it changes but the sandbox it asked
/// to keep: where it has none yet and was not run in one it names, the word
/// that says which gives it that one, and where it is; and a word that says it
/// is destroyed, the same one or a later, destroys the one it then has.
fn ended_after(was: &JobView, said: Option<&Said>) -> JobView {
    let mut now = was.clone();
    let Some(said) = said else { return now };
    if said.sandbox_id.is_some() && was.sandbox_id.is_none() && was.keep && was.sandbox_named.is_none() {
        now.sandbox_id = said.sandbox_id.clone();
        now.placement = said.placement.clone().or(now.placement);
    }
    now.sandbox_destroyed |= said.destroyed && now.sandbox_id.is_some();
    now
}

/// Holds the placement to the reach of its providers: none it gives leaves
/// the work out.
fn reach_respected(r: &JobReply) -> Result<(), Failure> {
    match r.candidates.iter().find(|p| !r.in_reach.contains(p)) {
        Some(p) => fail("job-provider-reach-respected", format!("a job was given {p}, whose reach leaves its work out: only {:?} reach it", r.in_reach)),
        None => Ok(()),
    }
}

/// Holds the placement to what the record and the workspace say: a pinned
/// job only on its provider, one naming a sandbox only on the one provider
/// for heavy jobs in reach (with several, on none: which is never guessed),
/// any other only on the eligible ones in order.
fn pin_respected(r: &JobReply, view: &JobView) -> Result<(), Failure> {
    if r.candidates.is_empty() {
        return Ok(());
    }
    if let Some(pin) = &view.pinned {
        if r.candidates != vec![pin.clone()] {
            return fail("job-provider-pin-respected", format!("a job pinned to {pin} was given {:?} to run on", r.candidates));
        }
    } else if view.sandbox_named.is_some() {
        if r.candidates.len() != 1 || r.candidates != r.heavy {
            return fail("job-provider-pin-respected", format!("a job in a running sandbox was given {:?}, not the one heavy-job provider of {:?}", r.candidates, r.heavy));
        }
    } else if r.candidates != r.eligible {
        return fail("job-provider-pin-respected", format!("an unpinned job was given {:?}, not the providers that take heavy jobs and can take it, in order: {:?}", r.candidates, r.eligible));
    }
    Ok(())
}

impl Test for JobTest {
    type State = JobsState;
    type Action = JobAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "sandbox-jobs".to_owned(),
            description: Some("Two threads' sandbox jobs placed, failed over, stopped and read on three providers the member reorders: ended jobs stay ended, pins hold".to_owned()),
            max_steps: Some(22),
            bug: Some(BUG.to_owned()),
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: Some(REACHED.iter().map(|label| CoverRequirement { label: (*label).to_owned(), min_percent: 0.0 }).collect()),
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, JobHost)
    }

    fn state(&self) -> JobsState {
        JobsState::default()
    }

    fn choices(&self, w: &World<'_, JobsState>) -> Vec<Choice<JobAct>> {
        let app = w.app::<JobApp>(HOST);
        let jobs = app.all();
        let mut choices = Vec::new();
        if jobs.len() < JOBS_MOST {
            let kept: Vec<usize> = jobs.iter().enumerate().filter(|(_, v)| v.sandbox_id.is_some() && !v.sandbox_destroyed).map(|(j, _)| j).collect();
            for t in 0..THREADS {
                let plain = JobAsk { pin: None, keep: false, size: None, gpu: false, reuse: None };
                choices.push(Choice::exact(JobAct::Start { t, ask: plain.clone() }).weight(2));
                choices.push(Choice::exact(JobAct::Start { t, ask: JobAsk { keep: true, ..plain.clone() } }).weight(2));
                choices.push(Choice::exact(JobAct::Start { t, ask: JobAsk { pin: Some(t), ..plain.clone() } }).weight(2));
                choices.push(Choice::exact(JobAct::Start { t, ask: JobAsk { pin: Some(2), keep: true, ..plain.clone() } }));
                choices.push(Choice::exact(JobAct::Start { t, ask: JobAsk { size: Some("xlarge".into()), ..plain.clone() } }));
                choices.push(Choice::exact(JobAct::Start { t, ask: JobAsk { gpu: true, ..plain.clone() } }));
                if let Some(&r) = kept.first() {
                    choices.push(Choice::exact(JobAct::Start { t, ask: JobAsk { reuse: Some(r), ..plain.clone() } }));
                }
            }
        }
        for (j, view) in jobs.iter().enumerate() {
            match view.state.as_str() {
                "queued" => {
                    choices.push(Choice::exact(JobAct::Place { j }).weight(3));
                    choices.push(Choice::exact(JobAct::Stop { j, by: Stopper::Own }));
                    choices.push(Choice::exact(JobAct::Stop { j, by: Stopper::Member }));
                }
                "running" => {
                    choices.push(Choice::exact(JobAct::Failover { j }).weight(2));
                    choices.push(Choice::exact(JobAct::End { j, how: End::Done }).weight(2));
                    choices.push(Choice::exact(JobAct::End { j, how: End::Failed }));
                    choices.push(Choice::exact(JobAct::End { j, how: End::Stopped }));
                    choices.push(Choice::exact(JobAct::Stop { j, by: Stopper::Own }).weight(2));
                    choices.push(Choice::exact(JobAct::Stop { j, by: Stopper::Other }));
                    choices.push(Choice::exact(JobAct::Stop { j, by: Stopper::Member }));
                }
                _ => {
                    choices.push(Choice::exact(JobAct::Late { j, how: None }));
                    choices.push(Choice::exact(JobAct::Late { j, how: Some(End::Failed) }));
                    choices.push(Choice::exact(JobAct::Place { j }));
                    choices.push(Choice::exact(JobAct::Stop { j, by: Stopper::Own }));
                    if !view.sandbox_destroyed {
                        choices.push(Choice::exact(JobAct::LateGone { j }));
                    }
                }
            }
            if view.sandbox_id.is_some() && !view.sandbox_destroyed {
                choices.push(Choice::exact(JobAct::Destroy { j }).weight(2));
            }
            for t in 0..THREADS {
                choices.push(Choice::exact(JobAct::Observe { j, t }));
            }
        }
        choices.push(Choice::exact(JobAct::Reorder));
        for p in 0..PROVIDERS.len() {
            choices.push(Choice::exact(JobAct::ToggleHeavy { p }));
        }
        for p in 0..PROVIDERS.len() {
            for t in 0..THREADS {
                choices.push(Choice::exact(JobAct::Reach { p, t: Some(t) }));
            }
            choices.push(Choice::exact(JobAct::Reach { p, t: None }));
        }
        choices.push(Choice::exact(JobAct::Pass));
        choices
    }

    fn act(&self, w: &mut World<'_, JobsState>, action: JobAct) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, JobsState>, sent: &Sent, reply: Value) -> Result<(), Failure> {
        let action: JobAct = sent.decode()?;
        let r: JobReply = serde_json::from_value(reply).map_err(|e| Failure::assert("decode", format!("the reply: {e}")))?;
        let step = w.step;
        w.state.reached.retain(|(at, _)| *at == step);

        // Every job, against how it was last seen: an ended one stays as it
        // ended (but for its kept sandbox, `ended_after`), a kept sandbox is
        // never another, a destroyed one stays so.
        for (j, now) in r.all.iter().enumerate() {
            let name = format!("j{}", j + 1);
            if let Some(was) = w.state.seen.get(j) {
                if was.ended {
                    let mut expected = ended_after(was, r.said.as_ref().filter(|_| r.ok && r.j == Some(j)));
                    expected.notified = now.notified.clone();
                    if *now != expected {
                        return fail("job-terminal-immutable", format!("{name} had ended as {was:?} and is now {now:?}"));
                    }
                }
                if was.sandbox_id.is_some() && now.sandbox_id != was.sandbox_id {
                    return fail("job-sandbox-id-write-once", format!("{name}'s kept sandbox {:?} became {:?}", was.sandbox_id, now.sandbox_id));
                }
                if was.sandbox_destroyed && !now.sandbox_destroyed {
                    return fail("job-sandbox-id-write-once", format!("{name}'s destroyed sandbox is not destroyed any more"));
                }
            }
            if now.sandbox_id.is_some() && !now.keep {
                return fail("job-sandbox-id-write-once", format!("{name} keeps sandbox {:?} though it never asked to keep one", now.sandbox_id));
            }
            if now.sandbox_destroyed && now.sandbox_id.is_none() {
                return fail("job-sandbox-id-write-once", format!("{name}'s sandbox is destroyed though it kept none"));
            }
            if now.notified.iter().filter(|t| now.notified.iter().filter(|u| u == t).count() > 1).count() > 0 {
                return fail("job-stop-and-observe-sound", format!("{name} counts a thread told twice: {:?}", now.notified));
            }
        }
        w.state.seen = r.all.clone();

        // The record starts no job pinned to a provider out of its reach.
        if let (JobAct::Start { .. }, Some(pin)) = (&action, r.after.as_ref().and_then(|job| job.pinned.as_ref())) {
            if !r.in_reach.contains(pin) {
                return fail("job-provider-reach-respected", format!("a job pinned to {pin} was started, whose reach leaves its work out: only {:?} reach it", r.in_reach));
            }
        }

        let (Some(before), Some(after)) = (r.before.as_ref(), r.after.as_ref()) else {
            return Ok(());
        };
        let name = r.j.map_or_else(String::new, |j| format!("j{}", j + 1));
        if before.ended && r.ok {
            let changed = after != before;
            let named = before.sandbox_id.is_none() && after.sandbox_id.is_some();
            if named {
                // Held to the hub's word above, with every other job.
                w.state.reached.push((w.step, "kept-sandbox-named-after-end"));
                if after.sandbox_destroyed {
                    w.state.reached.push((w.step, "kept-sandbox-named-and-destroyed-at-once"));
                }
            }
            if changed && !named && !(after.sandbox_destroyed && !before.sandbox_destroyed) && after.notified == before.notified {
                return fail("job-terminal-immutable", format!("a word of ended {name} changed it: {before:?} became {after:?}"));
            }
            if !changed && r.output.as_deref() == Some("skipped") {
                w.state.reached.push((w.step, "terminal-ignored"));
            }
        }
        if let Some((provider, _)) = &after.placement {
            if let Some(pin) = &after.pinned {
                if provider != pin {
                    return fail("job-provider-pin-respected", format!("{name}, pinned to {pin}, runs on {provider}"));
                }
            }
        }
        match &action {
            JobAct::Place { .. } | JobAct::Failover { .. } if !before.ended => {
                // Its reach too is the hub's from when it took the job.
                if matches!(action, JobAct::Place { .. }) {
                    reach_respected(&r)?;
                    if r.in_reach.is_empty() && after.state != "failed" {
                        return fail("job-provider-reach-respected", format!("{name}, which no provider reaches, is {} once placed", after.state));
                    }
                    if r.ok && after.pinned.is_none() && !r.out_of_reach.is_empty() {
                        match (after.state.as_str(), r.heavy.first()) {
                            ("failed", None) => w.state.reached.push((w.step, "none-in-reach-fails")),
                            ("running", Some(_)) => w.state.reached.push((w.step, "passed-over-out-of-reach")),
                            _ => {}
                        }
                    }
                }
                // The providers it may run on are the hub's from when it
                // placed the job: held to the workspace as it was then.
                if matches!(action, JobAct::Place { .. }) || after.pinned.is_some() {
                    pin_respected(&r, after)?;
                }
                if matches!(action, JobAct::Place { .. }) && r.ok && after.pinned.is_some() && after.state == "running" {
                    w.state.reached.push((w.step, "pinned-job"));
                }
                let moved = matches!((&before.placement, &after.placement), (Some((a, _)), Some((b, _))) if a != b);
                if matches!(action, JobAct::Failover { .. }) && moved && after.pinned.is_none() && after.sandbox_named.is_none() {
                    w.state.reached.push((w.step, "failover-move"));
                }
            }
            JobAct::Destroy { .. } if before.ended && r.ok && !before.sandbox_destroyed && after.sandbox_destroyed => {
                w.state.reached.push((w.step, "kept-sandbox-destroyed-after-end"));
            }
            JobAct::Stop { by, .. } => {
                if !r.ok {
                    if after != before {
                        return fail("job-stop-and-observe-sound", format!("a refused stop of {name} changed it: {before:?} became {after:?}"));
                    }
                    if *by != Stopper::Other {
                        return fail("job-stop-and-observe-sound", format!("{by:?}'s stop of {name} was refused: {:?}", r.output));
                    }
                } else if *by == Stopper::Other {
                    return fail("job-stop-and-observe-sound", format!("a thread stopped the other's {name}"));
                }
                if r.ok && before.state == "queued" && after.state != "stopped" {
                    return fail("job-stop-and-observe-sound", format!("a stop of queued {name} left it {}", after.state));
                }
                if r.ok && before.state == "running" {
                    if after.state != "running" {
                        return fail("job-stop-and-observe-sound", format!("a stop of running {name} ended it at once: {}", after.state));
                    }
                    if *by == Stopper::Own && before.notify.as_ref() == Some(&before.thread) {
                        if !after.self_stopped {
                            return fail("job-stop-and-observe-sound", format!("{}'s own stop of running {name} was not marked", before.thread));
                        }
                        w.state.reached.push((w.step, "self-stop-running"));
                    }
                    if *by == Stopper::Member && after.self_stopped != before.self_stopped {
                        return fail("job-stop-and-observe-sound", format!("the member's stop of {name} marked it as its thread's own"));
                    }
                }
            }
            JobAct::Observe { t, .. } => {
                let reader = format!("t{}", t + 1);
                if !before.ended {
                    if r.output.as_deref() != Some("skipped") || after.notified != before.notified {
                        return fail("job-stop-and-observe-sound", format!("{reader} read running {name}: {:?}, told {:?} became {:?}", r.output, before.notified, after.notified));
                    }
                    w.state.reached.push((w.step, "observe-before-end"));
                } else {
                    if !after.notified.contains(&reader) {
                        return fail("job-stop-and-observe-sound", format!("{reader} read ended {name} and is not counted told: {:?}", after.notified));
                    }
                    if !before.notified.contains(&reader) {
                        w.state.reached.push((w.step, "observe-after-end"));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn check(&self, w: &World<'_, JobsState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(*label);
        }
        Ok(())
    }
}
