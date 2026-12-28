//! Reading the limits of the subscriptions the hub holds, and keeping
//! their Cloud Code projects found.
//!
//! One task. For every hub-held sign-in an added harness runs on
//! ([`pill_proto::AccountView::sign_in_in_use`]; one whose harnesses are all
//! on pill-router or an API provider is left alone: no limits, models,
//! project or saved resets, and what was kept of it is let go until a
//! harness runs on it again) whose provider's descriptor says how its
//! limits are read (`quota`), it reads them every `quota.every_ms`
//! (5 min, give or take a fifth so the accounts are not read all at once)
//! while the account is usable or limited, and soon after the gateway says
//! its provider answered "try later" (at most once in 30 s for one
//! account). What it reads goes to the record as `hub.account_read`: the
//! plan, the windows and, when a window that was used up has room again,
//! `back`. The picker routes by those windows.
//!
//! A read refused with 401 renews the sign-in once and reads again; refused
//! again, the account needs signing in. A 403 is written into the windows'
//! `error`, keeping their last figures: chat may still work.
//!
//! A provider whose quota names no limits to read (`summary`: Muse Code's,
//! which only lists models) is never read: no limits asked for, no token
//! fetched, no `hub.account_read` written. Its models alone are asked for
//! (`discover`), as every other's are: at sign-in, at hub start, every
//! 6 h, and on Refresh.
//!
//! The same task finds an account's Cloud Code project again when Cloud
//! Code refused it, or when it has none yet, at most once an hour for one
//! account.
//!
//! OpenCode's Go limits are read at its console ([`opencode`]): a Free
//! account has none, and reads as no windows, never as a sign-in refused.
//!
//! Claude's and Codex's limits are read the same way, and with each
//! provider's saved resets (Antigravity's banked resets, Claude's grants,
//! Codex's reset credits). With every reading the hub plans the saved
//! resets ([`plan`]) and writes what it advises on each; one the member
//! armed is spent when the plan says now, on that fresh reading. A spent
//! reset is claimed at its provider ([`redeem`]), under one request id
//! however often that is retried.

pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod discover;
pub mod opencode;
pub mod plan;
pub mod redeem;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use pill_gateway::hub::{AccountView, Accounts, CredentialError, Credentials, Learned};
use pill_proto::command::{AccountRead, AccountSpendReset};
use pill_proto::{AccountKind, AccountState, Command, Millis, SavedReset, Window};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Semaphore};

use crate::clock::Clock;
use crate::gateway::{Feed, Upkeep};
use crate::oauth::call;
use crate::providers::Descriptor;
use crate::record::Record;
use crate::signed_in::Held;

/// The least time between two reads of one account the gateway asked for.
const STALE_EVERY_MS: Millis = 30_000;
/// The least time between two searches for one account's project, and
/// between two readings of its plan (`loadCodeAssist`) once it has one.
const REDISCOVER_EVERY_MS: Millis = 60 * 60_000;
/// How often the task looks at what is due.
const LOOK_EVERY: Duration = Duration::from_secs(15);
/// How long one read may take.
const WITHIN: Duration = Duration::from_secs(20);
/// How many accounts are read, or have their project looked for, at once:
/// one slow account (an onboarding waited for, a slow network) holds up
/// none of the others.
pub const AT_ONCE: usize = 4;
/// How many times a found project is kept over a sign-in renewed meanwhile.
const KEEP_TRIES: u32 = 3;
/// How often the record's spends are matched with the claims kept, and a
/// claim left open is taken up again.
const RECONCILE_EVERY_MS: Millis = 60_000;
/// How long after its last try an open claim is taken up again.
const RETRY_OPEN_AFTER_MS: Millis = 15 * 60_000;

/// How the task is set.
#[derive(Clone, Debug)]
pub struct Pace {
    pub look_every: Duration,
    /// The wait between onboarding tries.
    pub onboard_wait: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        let onboard_wait = std::env::var("PILL_HUB_ONBOARD_WAIT_MS")
            .ok()
            .and_then(|ms| ms.parse().ok())
            .map(Duration::from_millis)
            .unwrap_or_else(crate::cloudcode::onboard_wait);
        let look_every = std::env::var("PILL_HUB_QUOTA_LOOK_MS").ok().and_then(|ms| ms.parse().ok()).map(Duration::from_millis).unwrap_or(LOOK_EVERY);
        Pace { look_every, onboard_wait }
    }
}

/// What the task keeps of each account.
#[derive(Default)]
struct Seen {
    /// When it is next read.
    due: Millis,
    /// When it was last read.
    read: Millis,
    /// When its project (or, once it has one, its plan) was last looked for.
    looked: Option<Millis>,
    /// When its models were last asked for.
    discovered: Option<Millis>,
    /// Its models are to be asked for at once: a member asked, or a
    /// harness changed.
    discover_asked: bool,
    /// It was usable when last seen: one that turns usable (signed in) has
    /// its models asked for.
    was_ok: bool,
}

/// Starts the task. The gateway's feed tells it what the gateway saw.
pub fn start(feed: Arc<Feed>, record: Record, clock: Arc<dyn Clock>, pace: Pace) -> tokio::task::JoinHandle<()> {
    let (tx, rx) = mpsc::unbounded_channel();
    feed.tell_upkeep(tx);
    tokio::spawn(run(feed, record, clock, pace, rx))
}

/// A share of `every` either side, so accounts are not all read at once.
fn jitter(every: Millis) -> Millis {
    let mut bytes = [0u8; 2];
    let _ = getrandom::fill(&mut bytes);
    let spread = every / 5;
    if spread <= 0 {
        return every;
    }
    let r = u16::from_le_bytes(bytes) as Millis % (2 * spread + 1);
    every - spread + r
}

/// The hub-held sign-ins whose limits are read, with their providers: never
/// one leased from the grant broker, which the hub holds no token of (its
/// limits are pill-router's to keep), nor a direct sign-in no added harness
/// runs on ([`AccountView::sign_in_in_use`]): its limits, models, project
/// and saved resets are left alone, and what was kept of it is let go, so
/// it is looked at afresh once a harness runs on it again.
fn readable(accounts: &[AccountView]) -> Vec<(AccountView, Arc<Descriptor>)> {
    let providers = crate::providers::registry();
    accounts
        .iter()
        .filter(|a| a.kind == AccountKind::SignIn && !a.leased && a.sign_in_in_use())
        .filter_map(|a| providers.find(&a.provider).filter(|d| d.quota.is_some()).map(|d| (a.clone(), d)))
        .collect()
}

/// Whether the hub reads a provider's limits: its quota names where
/// (`summary`). One that only lists its models (Muse Code's) is never read.
fn reads_limits(descriptor: &Descriptor) -> bool {
    descriptor.quota.as_ref().is_some_and(crate::providers::Quota::reads_limits)
}

/// One account's turn of work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    /// Its project looked for (or its plan read again), then its limits read.
    Rediscover { then_read: bool },
    /// Its limits read.
    Read,
    /// Its models asked for.
    Discover,
}

/// The accounts being worked on now, and how many may be at once.
struct Working {
    busy: Arc<std::sync::Mutex<HashSet<String>>>,
    slots: Arc<Semaphore>,
}

impl Working {
    fn new(at_once: usize) -> Self {
        Working { busy: Arc::default(), slots: Arc::new(Semaphore::new(at_once.max(1))) }
    }

    /// Starts `job` for an account in a task of its own, unless the
    /// account is being worked on already: then it is not started twice.
    /// Waits for a slot inside the task, so the loop never waits.
    #[allow(clippy::too_many_arguments)]
    fn start(&self, job: Job, feed: &Arc<Feed>, record: &Record, clock: &Arc<dyn Clock>, account: &AccountView, descriptor: &Arc<Descriptor>, wait: Duration) -> bool {
        let (feed, record, clock, account, descriptor) = (feed.clone(), record.clone(), clock.clone(), account.clone(), descriptor.clone());
        let name = account.name.clone();
        self.spawn_for(&name, async move {
            match job {
                Job::Rediscover { then_read } => {
                    rediscover(&feed, &*clock, &account, &descriptor, wait).await;
                    if then_read {
                        // Read with what was found: its plan, its project.
                        let fresh = feed.accounts_now().iter().find(|a| a.name == account.name).cloned().unwrap_or(account);
                        read(&feed, &record, &*clock, &fresh, &descriptor).await;
                    }
                }
                Job::Read => read(&feed, &record, &*clock, &account, &descriptor).await,
                Job::Discover => discover::discover(&feed, &record, &*clock, &account, &descriptor).await,
            }
        })
    }

    /// Runs `work` for the account `name` in a task of its own, once a slot
    /// is free, unless work for it is under way already. Never waits.
    fn spawn_for(&self, name: &str, work: impl std::future::Future<Output = ()> + Send + 'static) -> bool {
        if !self.busy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(name.to_owned()) {
            return false;
        }
        let (busy, slots, name) = (self.busy.clone(), self.slots.clone(), name.to_owned());
        tokio::spawn(async move {
            // Taken off the list however the task ends.
            struct Done(Arc<std::sync::Mutex<HashSet<String>>>, String);
            impl Drop for Done {
                fn drop(&mut self) {
                    self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.1);
                }
            }
            let _done = Done(busy, name);
            let Ok(_slot) = slots.acquire_owned().await else { return };
            work.await;
        });
        true
    }
}

async fn run(feed: Arc<Feed>, record: Record, clock: Arc<dyn Clock>, pace: Pace, mut told: mpsc::UnboundedReceiver<Upkeep>) {
    let mut seen: HashMap<String, Seen> = HashMap::new();
    let mut ticker = tokio::time::interval(pace.look_every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let working = Working::new(AT_ONCE);
    let mut reconciled: Option<Millis> = None;
    loop {
        let asked = tokio::select! {
            what = told.recv() => match what {
                Some(what) => Some(what),
                None => return,
            },
            _ = ticker.tick() => None,
        };
        let now = clock.now();
        let accounts = readable(&feed.accounts_now());
        seen.retain(|name, _| accounts.iter().any(|(a, _)| &a.name == name));
        // Claims left open by a hub that stopped, or by a try that could
        // not be sent, are sent again under their own ids; a spend in the
        // record with no claim kept (lost on its way) is claimed. At once
        // the accounts are known, then every minute.
        if !accounts.is_empty() && reconciled.is_none_or(|at| now - at >= RECONCILE_EVERY_MS) {
            let first = reconciled.is_none();
            reconciled = Some(now);
            for (account, descriptor, reset_id, spend, left) in reconcile(&feed, &record, &accounts, first, now).await {
                tokio::spawn(claim(feed.clone(), record.clone(), clock.clone(), account, descriptor, reset_id, spend, left));
            }
        }
        if let Some(Upkeep::Discover(name)) = &asked {
            for (account, _) in accounts.iter().filter(|(a, _)| name.as_ref().is_none_or(|n| *n == a.name)) {
                seen.entry(account.name.clone()).or_default().discover_asked = true;
            }
        }
        let start = |job: Job, account: &AccountView, descriptor: &Arc<Descriptor>| working.start(job, &feed, &record, &clock, account, descriptor, pace.onboard_wait);
        match asked {
            Some(Upkeep::QuotaStale(name)) => {
                let Some((account, descriptor)) = accounts.iter().find(|(a, _)| a.name == name) else { continue };
                // A provider whose limits the hub does not read (Muse
                // Code's): nothing to read again.
                if !reads_limits(descriptor) {
                    continue;
                }
                let entry = seen.entry(name.clone()).or_default();
                if now - entry.read < STALE_EVERY_MS {
                    continue;
                }
                // Being read now: that read is the fresh one.
                if start(Job::Read, account, descriptor) {
                    entry.read = now;
                    let every = descriptor.quota.as_ref().map_or(300_000, |q| q.every_ms);
                    entry.due = now + jitter(every);
                }
            }
            Some(Upkeep::Claim { account: name, reset_id, spend, left }) => {
                let Some((account, descriptor)) = accounts.iter().find(|(a, _)| a.name == name) else {
                    eprintln!("pill-hub: a saved reset of `{name}` was spent, and its limits are not read by the hub: it is claimed once they are");
                    continue;
                };
                tokio::spawn(claim(feed.clone(), record.clone(), clock.clone(), account.clone(), descriptor.clone(), reset_id, spend, left));
            }
            Some(Upkeep::Rediscover(name)) => {
                let Some((account, descriptor)) = accounts.iter().find(|(a, _)| a.name == name) else { continue };
                let entry = seen.entry(name.clone()).or_default();
                if entry.looked.is_some_and(|at| now - at < REDISCOVER_EVERY_MS) {
                    continue;
                }
                if start(Job::Rediscover { then_read: false }, account, descriptor) {
                    entry.looked = Some(now);
                }
            }
            Some(Upkeep::Discover(_)) | None => {
                for (account, descriptor) in &accounts {
                    let ok = matches!(account.state, AccountState::Ok | AccountState::Limited);
                    let entry = seen.entry(account.name.clone()).or_default();
                    let turned_ok = ok && !entry.was_ok;
                    entry.was_ok = ok;
                    if !ok {
                        continue;
                    }
                    // Its models: once signed in, every few hours, and when
                    // asked. Its limits wait for the next look.
                    let discover_due = discover::lists_models(descriptor)
                        && !account.credential.trim().is_empty()
                        && (turned_ok || entry.discover_asked || entry.discovered.is_none_or(|at| now - at >= pill_proto::catalog::DISCOVER_EVERY_MS));
                    if discover_due && start(Job::Discover, account, descriptor) {
                        entry.discovered = Some(now);
                        entry.discover_asked = false;
                        continue;
                    }
                    // Its project looked for, or, once it has one, its plan
                    // read again (an upgrade is noticed): at most hourly.
                    let look = descriptor.cloudcode() && feed.held_of(account).is_some() && entry.looked.is_none_or(|at| now - at >= REDISCOVER_EVERY_MS);
                    // Its limits, where the hub reads them: never for a
                    // provider that only lists its models (Muse Code's).
                    let read_due = reads_limits(descriptor) && now >= entry.due;
                    let job = match (look, read_due) {
                        (true, then_read) => Job::Rediscover { then_read },
                        (false, true) => Job::Read,
                        (false, false) => continue,
                    };
                    if start(job, account, descriptor) {
                        if look {
                            entry.looked = Some(now);
                        }
                        if read_due {
                            entry.read = now;
                            let every = descriptor.quota.as_ref().map_or(300_000, |q| q.every_ms);
                            entry.due = now + jitter(every);
                        }
                    }
                }
            }
        }
    }
}

/// Finds an account's Cloud Code project again, or reads its plan again,
/// and keeps what was found with its sign-in as a newer version.
pub async fn rediscover(feed: &Feed, clock: &dyn Clock, account: &AccountView, descriptor: &Descriptor, wait: Duration) {
    if !descriptor.cloudcode() {
        return;
    }
    let Ok(credential) = feed.current(account).await else { return };
    let Ok(client) = feed.renewer().client().await else { return };
    let found = match crate::cloudcode::discover_project(client, descriptor, credential.secret.expose(), wait).await {
        Ok(found) => found,
        Err(missed) => {
            eprintln!("pill-hub: the Cloud Code project of `{}` was not found: {missed}", account.name);
            return;
        }
    };
    if let Err(err) = keep_found(feed.keys(), &account.credential, &found, clock.now()) {
        eprintln!("pill-hub: the Cloud Code project of `{}` could not be kept: {err}", account.name);
    }
}

/// Keeps what was found with the sign-in kept under `credential`. A sign-in
/// renewed meanwhile (a newer version) is read again and what was found put
/// on it, a few times, so nothing found is lost to a renewal. `Ok(false)`
/// where there was nothing to change.
pub(crate) fn keep_found(keys: &crate::keys::Keys, credential: &str, found: &crate::cloudcode::Found, now: Millis) -> Result<bool, String> {
    keep_found_with(keys, credential, found, now, |_| {})
}

/// The same; `meanwhile` runs before each write (tests renew there).
fn keep_found_with(keys: &crate::keys::Keys, credential: &str, found: &crate::cloudcode::Found, now: Millis, mut meanwhile: impl FnMut(u32)) -> Result<bool, String> {
    for attempt in 0..KEEP_TRIES {
        let Some((value, version)) = keys.secret(credential) else { return Err("its sign-in is no longer kept".into()) };
        if !Held::is_held(&value) {
            return Err("what is kept is not its sign-in".into());
        }
        let mut held = Held::from_secret(&value);
        let before = held.clone();
        held.take_found(found);
        if held == before {
            return Ok(false);
        }
        meanwhile(attempt);
        if keys.put_secret_if(credential, &held.to_secret(), version, now)?.is_some() {
            return Ok(true);
        }
        // Renewed meanwhile: read again, and try once more.
    }
    Err(format!("its sign-in kept changing; tried {KEEP_TRIES} times"))
}

/// Keeps the plan a read said (`paid`) with an OpenCode sign-in kept under
/// `credential`, over a renewal made meanwhile as [`keep_found`] does.
/// `Ok(false)` where it was as it was.
pub(crate) fn keep_plan(keys: &crate::keys::Keys, credential: &str, paid: bool, now: Millis) -> Result<bool, String> {
    for _ in 0..KEEP_TRIES {
        let Some((value, version)) = keys.secret(credential) else { return Err("its sign-in is no longer kept".into()) };
        if !Held::is_held(&value) {
            return Err("what is kept is not its sign-in".into());
        }
        let mut held = Held::from_secret(&value);
        let before = held.clone();
        opencode::take_paid(&mut held, paid);
        if held == before {
            return Ok(false);
        }
        if keys.put_secret_if(credential, &held.to_secret(), version, now)?.is_some() {
            return Ok(true);
        }
    }
    Err(format!("its sign-in kept changing; tried {KEEP_TRIES} times"))
}

/// What one reading of an account gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub windows: Vec<Window>,
    /// Its saved resets. None: the provider said nothing of them.
    pub resets: Option<Vec<SavedReset>>,
}

/// What one read gave.
enum Got {
    Read(Reading),
    Refused,
    Failed(String),
}

/// One account's limits, read; refused, its sign-in renewed once and read
/// again. None where nothing more is to be done: refused for good, which
/// the account is told (it needs signing in).
async fn gather(feed: &Feed, clock: &dyn Clock, account: &AccountView, descriptor: &Descriptor) -> Option<Got> {
    let quota = descriptor.quota.clone()?;
    let mut got = read_once(feed, account, descriptor, &quota, clock.now()).await;
    // Claude's and Codex's limits are read at an address of their own,
    // which a sign-in that chats may not be let into (a setup token without
    // the usage scope): refused there, the account is not signed out. Its
    // limits say what went wrong, and only a renewal its provider refused,
    // or chat itself, says it needs signing in.
    let own_address = matches!(quota.kind.as_str(), "claude" | "codex");
    if matches!(got, Got::Refused) {
        if own_address && !feed.held_of(account).is_some_and(|(held, _)| held.renewable()) {
            return Some(Got::Failed("its limits refused this sign-in: it may not read them".into()));
        }
        // Renewed once, and read again.
        match feed.renew_refused(account).await {
            Ok(_) => got = read_once(feed, account, descriptor, &quota, clock.now()).await,
            Err(CredentialError::SignIn(why)) if !own_address || why.starts_with(crate::gateway::RENEWAL_REFUSED) => {
                // Refused for good: the account needs signing in, and says so.
                feed.learned(&account.name, Learned::SignIn { cause: why }, clock.now()).await;
                return None;
            }
            Err(CredentialError::SignIn(why) | CredentialError::Later(why)) => got = Got::Failed(why),
        }
        if matches!(got, Got::Refused) {
            if own_address {
                return Some(Got::Failed("its limits refused even a renewed token: it may not read them".into()));
            }
            let cause = "its provider refused its renewed token when its limits were read: sign in again".to_owned();
            feed.learned(&account.name, Learned::SignIn { cause }, clock.now()).await;
            return None;
        }
    }
    Some(got)
}

/// Reads one account's limits and tells the record.
async fn read(feed: &Feed, record: &Record, clock: &dyn Clock, account: &AccountView, descriptor: &Descriptor) {
    read_and(feed, record, clock, account, descriptor, false).await;
}

/// The same; `back` where a claim just cleared its windows.
async fn read_and(feed: &Feed, record: &Record, clock: &dyn Clock, account: &AccountView, descriptor: &Descriptor, back: bool) {
    let Some(got) = gather(feed, clock, account, descriptor).await else { return };
    let reading = match got {
        Got::Read(reading) if !reading.windows.is_empty() => reading,
        Got::Read(_) => return,
        Got::Failed(error) => {
            // The last good figures stay, with what went wrong.
            if account.windows.is_empty() {
                eprintln!("pill-hub: the limits of `{}` could not be read: {error}", account.name);
                return;
            }
            let windows = account.windows.iter().cloned().map(|mut w| {
                w.error = Some(error.clone());
                w
            }).collect();
            Reading { windows, resets: None }
        }
        Got::Refused => return,
    };
    write(feed, record, clock, account, descriptor, reading, back).await;
}

/// Writes a reading of an account to the record (`hub.account_read`), with
/// what the planner advises on each of its saved resets; then spends one
/// the member armed where the plan says now.
pub async fn write(feed: &Feed, record: &Record, clock: &dyn Clock, account: &AccountView, descriptor: &Descriptor, reading: Reading, force_back: bool) {
    let now = clock.now();
    let held = feed.held_of(account).map(|(held, _)| held);
    let plan_name = held.as_ref().and_then(|h| descriptor.plan_of(h.tier.as_deref(), h.tier_name.as_deref())).map(|p| p.name.clone());
    let Reading { windows, resets } = reading;
    let fresh = windows.iter().all(|w| w.error.is_none());
    if fresh {
        plan::Burns::global().saw(&account.name, &windows, now);
    }
    let back = force_back || account.windows.iter().any(|before| before.used >= 1.0 && windows.iter().any(|w| w.name == before.name && w.error.is_none() && w.used < 1.0));
    // The plan, over the provider's whole pool as the record has it, with
    // this reading in place of the account's.
    let rows = record
        .read(|store| {
            let sealed = plan::Sealed::of(&store.all::<pill_proto::Compartment>()?, &store.all::<pill_proto::Project>()?);
            Ok((store.all::<pill_proto::Account>()?, sealed))
        })
        .await
        .ok();
    let mut saved = resets.clone();
    let mut spend: Vec<SavedReset> = Vec::new();
    // Claims sent with no answer that said, which this reading shows went
    // through, are settled: no later spend joins one of them.
    if let (true, Some(read)) = (fresh, &resets) {
        for id in redeem::settled_by(&feed.keys().claims_open_of(&account.name), read) {
            if let Err(err) = feed.keys().claim_settle(&id, "a reading showed it spent", now) {
                eprintln!("pill-hub: a claim of `{}` was seen spent and not kept so: {err}", account.name);
            }
        }
    }
    if let Some((rows, sealed)) = rows {
        let own = rows.iter().find(|r| r.name == account.name);
        let mine: Vec<SavedReset> = match (&resets, own) {
            (Some(read), Some(row)) => carry(read, &row.saved_resets),
            (Some(read), None) => read.clone(),
            (None, Some(row)) => row.saved_resets.clone(),
            (None, None) => Vec::new(),
        };
        let pool = pool_of(&rows, &sealed, descriptor, &account.name, &windows, &mine);
        if !mine.is_empty() {
            let planned = plan::plan(&pool, plan::Burns::global(), now);
            let mut advised = mine.clone();
            plan::advise(&planned, &account.name, &mut advised);
            // Spent by the hub only on what the provider said just now: never
            // on resets carried over from an earlier reading.
            if resets.is_some() {
                for step in planned.steps.iter().filter(|s| s.now && s.account == account.name) {
                    if let Some(r) = mine.iter().find(|r| r.id == step.reset_id) {
                        if redeem::may_spend_by_itself(r, &windows, true, now) {
                            spend.push(r.clone());
                        }
                    }
                }
            }
            if resets.is_some() || own.is_some_and(|row| row.saved_resets.iter().map(|r| &r.advice).ne(advised.iter().map(|r| &r.advice))) {
                saved = Some(advised);
            }
        }
    }
    let command = Command::HubAccountRead(AccountRead { account: account.name.clone(), plan: plan_name, windows: Some(windows), saved_resets: saved, back });
    if let Err(err) = record.hub(format!("account-read:{}:{now}", account.name), command).await {
        eprintln!("pill-hub: the limits of `{}` were read and not written: {err}", account.name);
        return;
    }
    // Armed, and the plan says now: spent once in this hour.
    for r in spend {
        let hour = now / 3_600_000;
        let command = Command::HubResetSpend(AccountSpendReset { account: account.name.clone(), reset_id: Some(r.id.clone()).filter(|id| !id.is_empty()), clears: r.clears.clone() });
        if let Err(err) = record.hub(format!("reset-spend:{}:{}:{hour}", account.name, r.id), command).await {
            eprintln!("pill-hub: the saved reset `{}` of `{}` was due and not spent: {err}", r.id, account.name);
        }
    }
}

/// The pool a reading of `account` is planned in: the provider's accounts
/// as the record has them, each under the provider's own id (an alias is
/// the same pool), with this reading in place of the account's.
fn pool_of(rows: &[pill_proto::Account], sealed: &plan::Sealed, descriptor: &Descriptor, account: &str, windows: &[Window], mine: &[SavedReset]) -> Vec<plan::PlanAccount> {
    rows.iter()
        .filter(|r| descriptor.is(&r.provider))
        .map(|r| {
            let worth = descriptor.worth_of(Some(r.plan.as_str()).filter(|p| !p.trim().is_empty())).unwrap_or(1.0);
            let mut p = plan::PlanAccount::of_in(r, worth, sealed);
            p.provider = descriptor.id.clone();
            if r.name == account {
                p.windows = windows.to_vec();
                p.resets = mine.to_vec();
            }
            p
        })
        .collect()
}

/// The member's choices on each reset, carried over a reading: the record
/// keeps them too, and the plan is to see them.
fn carry(read: &[SavedReset], was: &[SavedReset]) -> Vec<SavedReset> {
    read.iter()
        .cloned()
        .map(|mut r| {
            if let Some(w) = was.iter().find(|w| if r.id.is_empty() || w.id.is_empty() { w.clears == r.clears } else { w.id == r.id }) {
                r.when_best = r.left > 0 && w.when_best;
            }
            r
        })
        .collect()
}

/// Whether a provider's resets of a scope were seen to start the week again.
fn clocks() -> &'static std::sync::Mutex<HashMap<String, bool>> {
    static CLOCKS: std::sync::OnceLock<std::sync::Mutex<HashMap<String, bool>>> = std::sync::OnceLock::new();
    CLOCKS.get_or_init(Default::default)
}

fn restarts(provider: &str, scope: &str) -> bool {
    clocks().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&format!("{provider}:{scope}")).copied().unwrap_or(false)
}

/// The spend a record event is: one spend, one claim.
pub fn spend_of(seq: u64) -> String {
    format!("event:{seq}")
}

/// The resets being claimed now, by account and reset: one at a time.
fn in_flight() -> &'static std::sync::Mutex<HashSet<String>> {
    static FLYING: std::sync::OnceLock<std::sync::Mutex<HashSet<String>>> = std::sync::OnceLock::new();
    FLYING.get_or_init(Default::default)
}

/// Held while a reset is claimed; let go however the claim ends.
struct Flight(String);

impl Flight {
    fn take(account: &str, reset_id: &str) -> Option<Flight> {
        let key = format!("{account}\u{0}{reset_id}");
        in_flight().lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.clone()).then_some(Flight(key))
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        in_flight().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.0);
    }
}

/// A claim to send: the account, its provider, the reset, the spend and
/// what the record left of it.
type ToClaim = (AccountView, Arc<Descriptor>, String, String, Option<u32>);

/// What is to be claimed: each spend in the record over the last day with
/// no claim kept, and each claim left open whose last try is a while ago
/// (all of them on `first`, when the hub has just started). A reset being
/// claimed now is left to that claim.
async fn reconcile(feed: &Feed, record: &Record, accounts: &[(AccountView, Arc<Descriptor>)], first: bool, now: Millis) -> Vec<ToClaim> {
    let names: Vec<String> = accounts.iter().map(|(a, _)| a.name.clone()).collect();
    let since = now - crate::keys::claims::JOIN_WITHIN_MS;
    let spent = record
        .read(move |store| {
            use pill_record::RecordStore as _;
            let mut out = Vec::new();
            for name in names {
                let row = pill_proto::RowRef { kind: pill_proto::RowKind::Account, id: name.clone() };
                for e in store.events_of(&row, pill_proto::EventKind::AccountResetSpent)?.into_iter().filter(|e| e.at >= since) {
                    let reset_id = e.detail["reset_id"].as_str().unwrap_or_default().to_owned();
                    out.push((name.clone(), reset_id, spend_of(e.seq), e.detail["left"].as_u64().map(|n| n as u32)));
                }
            }
            Ok(out)
        })
        .await
        .unwrap_or_else(|err| {
            eprintln!("pill-hub: the spent saved resets could not be read from the record: {err}");
            Vec::new()
        });
    let of = |name: &str| accounts.iter().find(|(a, _)| a.name == name);
    let mut out: Vec<ToClaim> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (name, reset_id, spend, left) in spent {
        if reset_id.is_empty() || feed.keys().spend_kept(&name, &spend) {
            continue;
        }
        if let Some((account, descriptor)) = of(&name) {
            if seen.insert((name.clone(), reset_id.clone())) {
                out.push((account.clone(), descriptor.clone(), reset_id, spend, left));
            }
        }
    }
    for open in feed.keys().claims_open(since) {
        if !first && now - open.at < RETRY_OPEN_AFTER_MS {
            continue;
        }
        if let Some((account, descriptor)) = of(&open.account) {
            if seen.insert((open.account.clone(), open.reset_id.clone())) {
                out.push((account.clone(), descriptor.clone(), open.reset_id.clone(), open.spend.clone(), open.expect_left));
            }
        }
    }
    out
}

/// Claims one spent saved reset at its provider, then reads the account
/// again so the record says what the provider does. The claim is kept
/// before anything that may fail: a token that cannot be had now, or a
/// network that does not answer, leaves it open, and it is sent again.
#[allow(clippy::too_many_arguments)]
pub async fn claim(feed: Arc<Feed>, record: Record, clock: Arc<dyn Clock>, account: AccountView, descriptor: Arc<Descriptor>, reset_id: String, spend: String, left: Option<u32>) {
    use crate::keys::claims::ClaimState;
    if reset_id.is_empty() {
        eprintln!("pill-hub: a saved reset of `{}` with no id was spent: it cannot be claimed", account.name);
        return;
    }
    // One claim of a reset at a time: another under way takes this spend up.
    let Some(_flight) = Flight::take(&account.name, &reset_id) else { return };
    let Some(quota) = descriptor.quota.clone() else { return };
    // Codex's request id is made from its workspace, kept with its sign-in.
    let workspace = feed.held_of(&account).and_then(|(held, _)| held.account_id);
    let claim = match redeem::claim_for(feed.keys(), &quota.kind, &account, workspace.as_deref(), &reset_id, &spend, left, clock.now()) {
        Ok(claim) => claim,
        Err(why) => {
            eprintln!("pill-hub: the saved reset `{reset_id}` of `{}` could not be kept to claim, and is tried again: {why}", account.name);
            return;
        }
    };
    if !claim.state.open() {
        return;
    }
    let fail = |why: String| {
        let _ = feed.keys().claim_set(&claim.request_id, ClaimState::Failed, &why, false, clock.now());
        eprintln!("pill-hub: the saved reset `{reset_id}` of `{}` was not claimed: {why}", account.name);
    };
    // Not sent, and to be sent again.
    let later = |why: String| {
        let _ = feed.keys().claim_set(&claim.request_id, claim.state, &why, false, clock.now());
        eprintln!("pill-hub: the saved reset `{reset_id}` of `{}` was not claimed yet, and is tried again: {why}", account.name);
    };
    let Some(path) = quota.claim_reset.clone() else {
        return fail("its provider has no way to claim a saved reset".into());
    };
    let base = redeem::base_of(&quota.kind, &account.address);
    if let Err(why) = crate::signed_in::token_address_among(&base, &descriptor.hosts()) {
        return fail(why);
    }
    let (access, project, workspace) = match redeem::credential_of(&feed, &account).await {
        Ok(found) => found,
        Err(why) => return later(why),
    };
    let client = match feed.renewer().client().await {
        Ok(client) => client,
        Err(why) => return later(why),
    };
    let target = redeem::Target { kind: &quota.kind, base: &base, path: &path, access: &access, project: project.as_deref(), workspace: workspace.as_deref(), account: &account.name, descriptor: &descriptor };
    let renew = || {
        let (feed, account) = (feed.clone(), account.clone());
        async move { feed.renew_refused(&account).await.ok().map(|c| c.secret.expose().to_owned()) }
    };
    let now = { let clock = clock.clone(); move || clock.now() };
    let (state, summary) = redeem::settle(feed.keys(), client, &target, &claim, renew, &now, &redeem::RETRY_AFTER).await;
    if state != ClaimState::Done {
        // Read again all the same: the record is to say what the provider has.
        read(&feed, &record, &*clock, &account, &descriptor).await;
        return;
    }
    let fresh = feed.accounts_now().iter().find(|a| a.name == account.name).cloned().unwrap_or(account);
    match (quota.kind.as_str(), summary) {
        // Antigravity's answer is its new summary: written at once.
        ("antigravity", Some(summary)) => {
            let free = feed.held_of(&fresh).is_some_and(|(h, _)| h.free());
            let windows = antigravity::from_summary(&summary, &quota.families, &fresh.models, free, clock.now());
            if windows.is_empty() {
                read_and(&feed, &record, &*clock, &fresh, &descriptor, true).await;
                return;
            }
            // A week that moved: this scope's resets start it again.
            let name = fresh.name.clone();
            let row = record.read(move |store| store.find::<pill_proto::Account>(&name)).await.ok().flatten();
            if let Some(spent) = row.as_ref().and_then(|row| row.saved_resets.iter().find(|r| r.id == reset_id)) {
                if redeem::restarted(&fresh.windows, &windows, &spent.cleared()) {
                    clocks().lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(format!("{}:{}", descriptor.id, spent.scope), true);
                }
            }
            let id = descriptor.id.clone();
            let resets = summary.get("bankedResets").is_some().then(|| antigravity::banked_from_summary(&summary, &quota.families, &fresh.models, &|scope| restarts(&id, scope), clock.now()));
            write(&feed, &record, &*clock, &fresh, &descriptor, Reading { windows, resets }, true).await;
        }
        // Claude and Codex: read again at once.
        _ => read_and(&feed, &record, &*clock, &fresh, &descriptor, true).await,
    }
}

async fn read_once(feed: &Feed, account: &AccountView, descriptor: &Descriptor, quota: &crate::providers::Quota, now: Millis) -> Got {
    // No limits to read (Muse Code's quota only lists its models): nothing
    // read, nothing failed, and its token never fetched for it.
    if !quota.reads_limits() || quota.kind == "muse" {
        return Got::Read(Reading::default());
    }
    let credential = match feed.current(account).await {
        Ok(credential) => credential,
        Err(error) => return Got::Failed(error.to_string()),
    };
    let client = match feed.renewer().client().await {
        Ok(client) => client,
        Err(why) => return Got::Failed(why),
    };
    let access = credential.secret.expose();
    if matches!(quota.kind.as_str(), "claude" | "codex") {
        return read_oauth(client, account, descriptor, quota, access, credential.account_id.as_deref(), now).await;
    }
    if quota.kind == "opencode" {
        let (got, paid) = opencode::read(client, descriptor, &account.address, &quota.summary, access, credential.account_id.as_deref(), now).await;
        // The plan the read said, kept where it changed: an upgrade to Go,
        // or a Go plan that lapsed, is noticed here.
        if let Some(paid) = paid {
            if let Err(err) = keep_plan(feed.keys(), &account.credential, paid, now) {
                eprintln!("pill-hub: the plan of `{}` could not be kept: {err}", account.name);
            }
        }
        return got;
    }
    let Some(project) = credential.project.clone() else { return Got::Failed("no Cloud Code project yet".into()) };
    // The token goes only to the provider's own hosts.
    let base = account.address.as_str();
    if let Err(why) = crate::signed_in::token_address_among(base, &descriptor.hosts()) {
        return Got::Failed(why);
    }
    let held: Option<Held> = feed.held_of(account).map(|(h, _)| h);
    // Only a truly free account keeps its weekly windows alone: one whose
    // tier is not known yet is read in full.
    let free = held.as_ref().is_some_and(|h| h.free());
    match quota.kind.as_str() {
        "antigravity" => {
            match post(client, descriptor, base, &quota.summary, access, &project).await {
                Ok(answer) => {
                    let windows = antigravity::from_summary(&answer, &quota.families, &account.models, free, now);
                    if !windows.is_empty() {
                        let id = descriptor.id.clone();
                        let resets = answer.get("bankedResets").is_some().then(|| antigravity::banked_from_summary(&answer, &quota.families, &account.models, &|scope| restarts(&id, scope), now));
                        return Got::Read(Reading { windows, resets });
                    }
                }
                Err(Posted::Refused) => return Got::Refused,
                Err(Posted::Failed(_)) => {}
            }
            // The per-model figures, where the summary gave nothing.
            let Some(path) = quota.models.as_deref() else { return Got::Read(Reading::default()) };
            match post(client, descriptor, base, path, access, &project).await {
                Ok(answer) => Got::Read(Reading { windows: antigravity::from_models(&answer, &account.models, &descriptor.models, now), resets: None }),
                Err(Posted::Refused) => Got::Refused,
                Err(Posted::Failed(why)) => Got::Failed(why),
            }
        }
        other => Got::Failed(format!("limits of the kind `{other}` are not read")),
    }
}

/// Claude's or Codex's limits and saved resets, read at the account's
/// origin.
async fn read_oauth(client: &crate::decisions::Https, account: &AccountView, descriptor: &Descriptor, quota: &crate::providers::Quota, access: &str, workspace: Option<&str>, now: Millis) -> Got {
    let base = redeem::origin(&account.address);
    if let Err(why) = crate::signed_in::token_address_among(&base, &descriptor.hosts()) {
        return Got::Failed(why);
    }
    let headers = match quota.kind.as_str() {
        "claude" => redeem::claude_headers(access),
        _ => redeem::codex_headers(access, workspace),
    };
    let get = |path: String| {
        let headers = headers.clone();
        async move {
            let mut request = hyper::Request::get(&path);
            for (name, value) in &headers {
                request = request.header(*name, value.as_str());
            }
            let request = request.body(Full::new(Bytes::new())).map_err(|_| Posted::Failed("the limits cannot be asked for".into()))?;
            let (status, answer) = call(client, request, WITHIN).await.map_err(Posted::Failed)?;
            match status {
                200..=299 => serde_json::from_slice::<Value>(&answer).map_err(|_| Posted::Failed("the limits came back with no JSON".into())),
                401 => Err(Posted::Refused),
                status => Err(Posted::Failed(format!("its limits answered {status}"))),
            }
        }
    };
    let usage = match get(format!("{base}{}", quota.summary)).await {
        Ok(usage) => usage,
        Err(Posted::Refused) => return Got::Refused,
        Err(Posted::Failed(why)) => return Got::Failed(why),
    };
    if quota.kind == "claude" {
        let read = claude::from_usage(&usage, &account.models, now);
        let resets = usage.get("cedar_ember").is_some().then_some(read.resets);
        return Got::Read(Reading { windows: read.windows, resets });
    }
    let windows = codex::windows(&usage, now);
    let resets = match quota.credits.as_deref() {
        Some(path) if codex::has_credits(&usage) => match get(format!("{base}{path}")).await {
            Ok(credits) => Some(codex::resets(&credits, &windows, now)),
            // The credits stay as they were.
            Err(_) => None,
        },
        // None available: none saved.
        _ => usage.get("rate_limit_reset_credits").is_some().then(Vec::new),
    };
    Got::Read(Reading { windows, resets })
}

/// The `hub.reset_plan` read: the plan over the accounts the caller may
/// see (a thread only those whose reach covers it), from the record as it
/// stands and the use the hub has seen.
pub async fn reset_plan(record: &Record, actor: &pill_proto::Actor, args: Value, now: Millis) -> Result<Value, String> {
    let asked: pill_proto::reads::ResetPlanArgs = serde_json::from_value(args).map_err(|err| format!("the arguments do not fit: {err}"))?;
    let caller = match actor {
        pill_proto::Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    };
    let (accounts, sealed) = record
        .read(move |store| {
            let sealed = plan::Sealed::of(&store.all::<pill_proto::Compartment>()?, &store.all::<pill_proto::Project>()?);
            let accounts = store.all::<pill_proto::Account>()?;
            let accounts = match &caller {
                Some(id) => match store.find::<pill_proto::Thread>(id.as_str())? {
                    Some(row) => {
                        let reaching = crate::reach::reaching(store, &row)?;
                        crate::upkeep::kept_to(Some(&reaching), accounts, Vec::new()).0
                    }
                    None => return Ok(None),
                },
                None => accounts,
            };
            Ok(Some((accounts, sealed)))
        })
        .await
        .map_err(|err| err.to_string())?
        .ok_or("the calling thread does not exist")?;
    let providers = crate::providers::registry();
    let pool: Vec<plan::PlanAccount> = accounts
        .iter()
        .filter(|a| asked.provider.as_deref().is_none_or(|p| providers.find(&a.provider).is_some_and(|d| d.is(p)) || a.provider.eq_ignore_ascii_case(p)))
        .map(|a| {
            let worth = providers.find(&a.provider).and_then(|d| d.worth_of(Some(a.plan.as_str()).filter(|p| !p.trim().is_empty()))).unwrap_or(1.0);
            let mut p = plan::PlanAccount::of_in(a, worth, &sealed);
            if let Some(d) = providers.find(&a.provider) {
                p.provider = d.id.clone();
            }
            p
        })
        .collect();
    serde_json::to_value(plan::plan(&pool, plan::Burns::global(), now)).map_err(|err| err.to_string())
}

enum Posted {
    Refused,
    Failed(String),
}

/// One quota call, with the provider's own client's headers.
async fn post(client: &crate::decisions::Https, descriptor: &Descriptor, base: &str, path: &str, access: &str, project: &str) -> Result<Value, Posted> {
    let url = format!("{}{path}", base.trim_end_matches('/'));
    let mut request = hyper::Request::post(&url);
    for (name, value) in redeem::cloudcode_headers(descriptor, access) {
        request = request.header(name, value);
    }
    let body = json!({ "project": project }).to_string();
    let request = request.body(Full::new(Bytes::from(body))).map_err(|_| Posted::Failed(format!("{path} cannot be called")))?;
    let (status, answer) = call(client, request, WITHIN).await.map_err(Posted::Failed)?;
    match status {
        200..=299 => serde_json::from_slice(&answer).map_err(|_| Posted::Failed(format!("{path} answered with no JSON"))),
        401 => Err(Posted::Refused),
        403 => Err(Posted::Failed(format!("{path} answered 403: the account may not read its limits"))),
        _ => Err(Posted::Failed(format!("{path} answered {status}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;
    use crate::cloudcode::Found;
    use crate::keys::Keys;
    use std::collections::BTreeMap;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-quota-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn held(access: &str, project: Option<&str>, tier: Option<&str>, paid: Option<bool>) -> Held {
        let mut held = Held::from_secret(access);
        held.project = project.map(str::to_owned);
        held.tier = tier.map(str::to_owned);
        held.paid = paid;
        held
    }

    fn account(name: &str, provider: &str, address: &str) -> AccountView {
        AccountView {
            name: name.into(),
            provider: provider.into(),
            kind: AccountKind::SignIn,
            format: "gemini".into(),
            address: address.into(),
            credential: format!("account:{name}"),
            key_in: None,
            models: BTreeMap::from([("gemini-2.5-pro".to_string(), "gemini-2.5-pro".to_string())]),
            state: AccountState::Ok,
            cause: None,
            until: None,
            locks: Vec::new(),
            windows: Vec::new(),
            billed_by_use: false,
            threads: 0,
            created_rev: Default::default(),
            renew_lead_ms: None,
            harnesses: Vec::new(),
            only_harnesses: false,
            withheld: Default::default(),
            leased: false,
            model_caps: Default::default(),
        }
    }

    fn found(project: &str, tier: &str, paid: bool) -> Found {
        Found { project: project.into(), tier: Some(tier.into()), tier_name: None, paid }
    }

    #[test]
    fn a_project_found_is_kept_over_a_renewal_made_meanwhile() {
        let dir = scratch("cas");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        keys.put_secret("account:a", &held("old-access", None, None, None).to_secret(), 1).unwrap();
        // The sign-in is renewed just before the first write: that write
        // misses, and the project goes on the renewed one.
        let kept = keep_found_with(&keys, "account:a", &found("proj-1", "g1-pro-tier", true), 2, |attempt| {
            if attempt == 0 {
                keys.put_secret("account:a", &held("renewed-access", None, None, None).to_secret(), 2).unwrap();
            }
        });
        assert_eq!(kept, Ok(true));
        let now = Held::from_secret(&keys.secret("account:a").unwrap().0);
        assert_eq!((now.access.as_str(), now.project.as_deref(), now.tier.as_deref(), now.paid), ("renewed-access", Some("proj-1"), Some("g1-pro-tier"), Some(true)));
        // Nothing new: nothing written.
        let version = keys.secret("account:a").unwrap().1;
        assert_eq!(keep_found(&keys, "account:a", &found("proj-1", "g1-pro-tier", true), 3), Ok(false));
        assert_eq!(keys.secret("account:a").unwrap().1, version);
        // Renewed before every write: given up on, and said so.
        let mut n = 10;
        let kept = keep_found_with(&keys, "account:a", &found("proj-2", "g1-pro-tier", true), 4, |_| {
            n += 1;
            keys.put_secret("account:a", &held(&format!("access-{n}"), Some("proj-1"), Some("g1-pro-tier"), Some(true)).to_secret(), 4).unwrap();
        });
        assert!(kept.is_err(), "{kept:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_free_account_is_one_with_no_paid_tier_and_not_known_is_not_free() {
        assert!(held("a", None, Some("standard-tier"), Some(false)).free());
        assert!(!held("a", None, Some("free-tier"), Some(true)).free());
        assert!(!held("a", None, None, None).free(), "not known yet: read in full");
        assert!(held("a", None, Some("free-tier"), None).free(), "kept before it was asked: by its tier");
        assert!(!held("a", None, Some("g1-pro-tier"), None).free());
    }

    #[tokio::test]
    async fn a_plan_upgrade_is_noticed_when_the_plan_is_read_again() {
        let (base, seen) = crate::cloudcode::tests::fake(|_| (200, r#"{"cloudaicompanionProject":"proj-a","currentTier":{"id":"standard-tier"},"paidTier":{"id":"g1-ultra-tier","name":"Google AI Ultra"}}"#.into())).await;
        let mut descriptor = (*crate::providers::registry().find("google-antigravity").unwrap()).clone();
        descriptor.control_address = Some(base.clone());
        let dir = scratch("upgrade");
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        keys.put_secret("account:ag", &held("access", Some("proj-a"), Some("g1-pro-tier"), Some(true)).to_secret(), 1).unwrap();
        let ag = account("ag", "google-antigravity", &base);
        let clock: Arc<dyn Clock> = Arc::new(ManualClock::at(1_000));
        let feed = Feed::for_tests(&dir, keys.clone(), clock.clone(), vec![ag.clone()]);
        assert_eq!(descriptor.plan_of(feed.held_of(&ag).unwrap().0.tier.as_deref(), None).unwrap().name, "Pro");
        rediscover(&feed, &*clock, &ag, &descriptor, Duration::ZERO).await;
        assert_eq!(seen.lock().unwrap().iter().filter(|s| s.path.ends_with("loadCodeAssist")).count(), 1, "its plan was asked for though its project was known");
        let (now, _) = feed.held_of(&ag).unwrap();
        assert_eq!((now.project.as_deref(), now.tier.as_deref(), now.paid), (Some("proj-a"), Some("g1-ultra-tier"), Some(true)));
        assert_eq!(descriptor.plan_of(now.tier.as_deref(), now.tier_name.as_deref()).unwrap().name, "Ultra");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_renewal_refused_for_good_while_limits_are_read_signs_the_account_out() {
        let (base, _) = crate::cloudcode::tests::fake(|_| (401, r#"{"error":{"code":401,"status":"UNAUTHENTICATED"}}"#.into())).await;
        let descriptor = crate::providers::registry().find("google-antigravity").unwrap();
        let dir = scratch("signout");
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        // Nothing to renew it with: the renewal is refused for good.
        keys.put_secret("account:gc", &held("access", Some("proj-a"), Some("standard-tier"), Some(false)).to_secret(), 1).unwrap();
        let gc = account("gc", "google-antigravity", &base);
        let clock: Arc<dyn Clock> = Arc::new(ManualClock::at(1_000));
        let feed = Feed::for_tests(&dir, keys, clock.clone(), vec![gc.clone()]);
        assert!(gather(&feed, &*clock, &gc, &descriptor).await.is_none());
        let after = feed.accounts_now().iter().find(|a| a.name == "gc").cloned().unwrap();
        assert_eq!(after.state, AccountState::SignIn, "{:?}", after.cause);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn one_slow_account_holds_up_no_other_and_none_is_worked_on_twice() {
        let working = Working::new(AT_ONCE);
        let (release, held) = tokio::sync::oneshot::channel::<()>();
        assert!(working.spawn_for("slow", async move {
            let _ = held.await;
        }));
        // Already under way: not started again.
        assert!(!working.spawn_for("slow", async {}));
        let (tx, mut rx) = mpsc::unbounded_channel();
        for name in ["a", "b", "c"] {
            let tx = tx.clone();
            assert!(working.spawn_for(name, async move {
                let _ = tx.send(name);
            }));
        }
        let mut done = Vec::new();
        for _ in 0..3 {
            done.push(tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("the others are not held up").unwrap());
        }
        done.sort();
        assert_eq!(done, ["a", "b", "c"]);
        let _ = release.send(());
        // Done: it may be worked on again.
        for _ in 0..100 {
            if working.spawn_for("slow", async {}) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the slow account was never let go");
    }
}

#[cfg(test)]
mod claim_tests {
    use super::*;
    use crate::clock::ManualClock;
    use crate::keys::claims::ClaimState;
    use crate::keys::Keys;
    use pill_proto::{Applied, Envelope, MemberId};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const NOW: Millis = 1_800_000_000_000;
    const DAY: Millis = 24 * 3_600_000;

    pub(super) struct World {
        dir: std::path::PathBuf,
        pub(super) keys: Arc<Keys>,
        clock: Arc<ManualClock>,
        pub(super) record: Record,
        owner: MemberId,
        n: AtomicUsize,
        _transcripts: crate::transcripts::Transcripts,
    }

    impl World {
        pub(super) async fn new(name: &str) -> World {
            let dir = std::env::temp_dir().join(format!("pill-hub-claim-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(ManualClock::at(NOW));
            let path = dir.join("record.db");
            let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
            let (tx, _rx) = mpsc::unbounded_channel();
            let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
            let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
            let record = Record::open(&path, transcripts.said().unwrap(), clock.clone(), tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
            let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
            World { dir, keys, clock, record, owner, n: AtomicUsize::new(0), _transcripts: transcripts }
        }

        pub(super) fn clock(&self) -> Arc<dyn Clock> {
            self.clock.clone()
        }

        pub(super) async fn member(&self, name: &str, args: Value) -> Applied {
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let id = format!("test-{}", self.n.fetch_add(1, Ordering::SeqCst));
            self.record.apply(Envelope::new(id, pill_proto::Actor::Member { member: self.owner.clone() }, command)).await.unwrap_or_else(|err| panic!("{name}: {err:?}"))
        }

        async fn account(&self, name: &str, provider: &str, address: &str) {
            self.member("account.add", json!({ "name": name, "provider": provider, "kind": "key", "format": "messages", "address": address, "credential": format!("key-{name}") })).await;
        }

        async fn read(&self, name: &str, windows: Vec<Window>, resets: Vec<SavedReset>) {
            let command = Command::HubAccountRead(AccountRead { account: name.into(), plan: None, windows: Some(windows), saved_resets: Some(resets), back: false });
            self.record.hub(format!("read-{}", self.n.fetch_add(1, Ordering::SeqCst)), command).await.unwrap();
        }

        pub(super) async fn row(&self, name: &str) -> pill_proto::Account {
            let name = name.to_owned();
            self.record.read(move |store| store.find::<pill_proto::Account>(&name)).await.unwrap().unwrap()
        }

        pub(super) fn feed(&self, accounts: Vec<AccountView>) -> Arc<Feed> {
            Feed::for_tests(&self.dir, self.keys.clone(), self.clock(), accounts)
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    pub(super) fn view(name: &str, provider: &str, address: &str) -> AccountView {
        AccountView {
            name: name.into(),
            provider: provider.into(),
            kind: AccountKind::SignIn,
            format: "messages".into(),
            address: address.into(),
            credential: format!("account:{name}"),
            key_in: None,
            models: BTreeMap::new(),
            state: AccountState::Ok,
            cause: None,
            until: None,
            locks: Vec::new(),
            windows: Vec::new(),
            billed_by_use: false,
            threads: 0,
            created_rev: Default::default(),
            renew_lead_ms: None,
            harnesses: Vec::new(),
            only_harnesses: false,
            withheld: Default::default(),
            leased: false,
            model_caps: Default::default(),
        }
    }

    fn week(used: f64, resets_in: Millis) -> Window {
        Window { name: "seven_day".into(), kind: pill_proto::WindowKind::Week, used, resets_at: Some(NOW + resets_in), read_at: Some(NOW), error: None, allowance: None }
    }

    fn grant(id: &str, left: u32) -> SavedReset {
        SavedReset { id: id.into(), label: id.into(), clears: "seven_day".into(), clears_windows: vec!["seven_day".into()], scope: "all".into(), left, usable: true, expires_at: Some(NOW + 30 * DAY), ..SavedReset::default() }
    }

    /// Claude's usage, with `left` of the grant `g-all` still to spend.
    fn usage(left: u32) -> String {
        json!({
            "five_hour": {"utilization": 10.0, "resets_at": "2027-01-15T10:00:00Z"},
            "seven_day": {"utilization": 0.0, "resets_at": "2027-01-20T00:00:00Z"},
            "cedar_ember": {"grants": [{"id": "g-all", "label": "Weekly reset", "clears": ["seven_day"], "resets_left": left, "ends_at": "2027-03-01T00:00:00Z", "usable_now": true}]}
        })
        .to_string()
    }

    fn held(access: &str) -> String {
        Held::from_secret(access).to_secret()
    }

    /// A spend the handoff lost is found in the record and claimed; a try
    /// that could not be sent (no token to be had) is kept open and taken up
    /// again; the claim, sent twice under one id over a 5xx, is done, and
    /// the provider's reading is written.
    #[tokio::test]
    async fn a_spend_lost_on_its_way_is_claimed_from_the_record_and_a_try_not_sent_is_taken_up_again() {
        let w = World::new("lost").await;
        let tries = Arc::new(AtomicUsize::new(0));
        let t = tries.clone();
        let (base, seen) = crate::cloudcode::tests::fake(move |seen| {
            if seen.path.ends_with("/api/oauth/profile") {
                return (200, r#"{"organization":{"uuid":"org-lost"}}"#.into());
            }
            if seen.path.starts_with("/api/oauth/usage") {
                return (200, usage(1));
            }
            match t.fetch_add(1, Ordering::SeqCst) {
                0 => (503, "{}".into()),
                _ => (200, r#"{"result":"reset"}"#.into()),
            }
        })
        .await;
        let name = format!("cl-lost-{}", std::process::id());
        w.account(&name, "claude", &base).await;
        w.read(&name, vec![week(1.0, 5 * DAY)], vec![grant("g-all", 2)]).await;
        // Spent; the handoff to the upkeep never came (no gateway listened).
        let spent = w.member("account.spend_reset", json!({ "account": name, "reset_id": "g-all" })).await;
        let seq = spent.events.iter().find(|e| e.kind == pill_proto::EventKind::AccountResetSpent).unwrap().seq;
        let account = view(&name, "claude", &base);
        let descriptor = crate::providers::registry().find("claude").unwrap();
        let feed = w.feed(vec![account.clone()]);
        let pool = vec![(account.clone(), descriptor.clone())];
        let found = reconcile(&feed, &w.record, &pool, true, NOW).await;
        assert_eq!(found.len(), 1);
        let (_, _, reset_id, spend, left) = found[0].clone();
        assert_eq!((reset_id.as_str(), spend.clone(), left), ("g-all", spend_of(seq), Some(1)));
        // No token to be had yet: kept open, nothing sent.
        claim(feed.clone(), w.record.clone(), w.clock(), account.clone(), descriptor.clone(), reset_id.clone(), spend.clone(), left).await;
        let open = w.keys.claims_open(0);
        assert_eq!(open.len(), 1, "a claim that could not be sent is kept");
        assert_eq!((open[0].state, open[0].tries, open[0].expect_left), (ClaimState::Pending, 0, Some(1)));
        assert!(!open[0].detail.is_empty());
        assert!(w.keys.spend_kept(&name, &spend));
        assert_eq!(tries.load(Ordering::SeqCst), 0);
        // Kept: not found again as lost; taken up again once its last try is old.
        assert!(reconcile(&feed, &w.record, &pool, false, NOW + 60_000).await.is_empty());
        assert_eq!(reconcile(&feed, &w.record, &pool, false, NOW + RETRY_OPEN_AFTER_MS + 1).await.len(), 1);
        // The token is there now: sent, a 503, sent again, done.
        w.keys.put_secret(&account.credential, &held("tok"), 2).unwrap();
        claim(feed.clone(), w.record.clone(), w.clock(), account.clone(), descriptor.clone(), reset_id.clone(), spend.clone(), left).await;
        let kept = w.keys.claim(&open[0].request_id).unwrap();
        assert_eq!((kept.state, kept.tries), (ClaimState::Done, 2));
        let claims: Vec<_> = seen.lock().unwrap().iter().filter(|s| s.path.contains("reset_rate_limits")).cloned().collect();
        assert_eq!(claims.len(), 2);
        assert!(claims.iter().all(|s| serde_json::from_str::<Value>(&s.body).unwrap()["request_id"] == json!(kept.request_id)));
        // Read again at once: the record says what the provider has.
        let row = w.row(&name).await;
        assert_eq!(row.saved_resets.iter().find(|r| r.id == "g-all").map(|r| r.left), Some(1));
        assert!(w.keys.claims_open(0).is_empty());
        assert!(reconcile(&feed, &w.record, &pool, true, NOW + 2 * RETRY_OPEN_AFTER_MS).await.is_empty());
    }

    /// A claim sent with no answer that said is settled by a reading that
    /// shows the reset spent.
    #[tokio::test]
    async fn a_reading_that_shows_the_reset_spent_settles_an_unconfirmed_claim() {
        let w = World::new("settle").await;
        let (base, _) = crate::cloudcode::tests::fake(|_| (200, "{}".into())).await;
        let name = format!("cl-settle-{}", std::process::id());
        w.account(&name, "claude", &base).await;
        let account = view(&name, "claude", &base);
        let descriptor = crate::providers::registry().find("claude").unwrap();
        let feed = w.feed(vec![account.clone()]);
        let claim = w.keys.claim_for(&name, "g-all", "event:1", || "req-1".into(), Some(1), NOW).unwrap();
        w.keys.claim_set(&claim.request_id, ClaimState::Unconfirmed, "no answer", true, NOW).unwrap();
        // The provider still holds two: open.
        write(&feed, &w.record, &*w.clock(), &account, &descriptor, Reading { windows: vec![week(0.5, 5 * DAY)], resets: Some(vec![grant("g-all", 2)]) }, false).await;
        assert_eq!(w.keys.claim("req-1").unwrap().state, ClaimState::Unconfirmed);
        // One: it went through.
        write(&feed, &w.record, &*w.clock(), &account, &descriptor, Reading { windows: vec![week(0.0, 5 * DAY)], resets: Some(vec![grant("g-all", 1)]) }, false).await;
        assert_eq!(w.keys.claim("req-1").unwrap().state, ClaimState::Done);
        // A new spend is a new claim, not joined to that one.
        assert_ne!(w.keys.claim_for(&name, "g-all", "event:2", || "req-2".into(), Some(0), NOW + 1).unwrap().request_id, "req-1");
    }

    /// The hub spends an armed reset by itself only on what the provider
    /// said in this reading.
    #[tokio::test]
    async fn an_armed_reset_is_spent_only_on_a_reading_that_holds_the_providers_resets() {
        let w = World::new("fresh").await;
        let (base, _) = crate::cloudcode::tests::fake(|_| (200, "{}".into())).await;
        let name = format!("cl-fresh-{}", std::process::id());
        w.account(&name, "claude", &base).await;
        w.read(&name, vec![week(1.0, 5 * DAY)], vec![grant("g-all", 1)]).await;
        w.member("account.spend_when_best", json!({ "account": name, "reset_id": "g-all", "on": true })).await;
        let account = view(&name, "claude", &base);
        let descriptor = crate::providers::registry().find("claude").unwrap();
        let feed = w.feed(vec![account.clone()]);
        // The provider said nothing of its resets: what the record carries is not spent.
        write(&feed, &w.record, &*w.clock(), &account, &descriptor, Reading { windows: vec![week(1.0, 5 * DAY)], resets: None }, false).await;
        assert_eq!(w.row(&name).await.saved_resets[0].left, 1, "not spent on resets carried over");
        // It said them: spent, as the plan says now.
        write(&feed, &w.record, &*w.clock(), &account, &descriptor, Reading { windows: vec![week(1.0, 5 * DAY)], resets: Some(vec![grant("g-all", 1)]) }, false).await;
        assert_eq!(w.row(&name).await.saved_resets[0].left, 0, "spent on the provider's own word");
    }

    /// `anthropic` and `claude` accounts are one pool.
    #[tokio::test]
    async fn an_alias_of_a_provider_is_planned_in_its_pool() {
        let w = World::new("alias").await;
        w.account("a", "anthropic", "https://api.anthropic.com").await;
        w.account("b", "claude", "https://api.anthropic.com").await;
        w.account("c", "codex", "https://chatgpt.com").await;
        let rows = w.record.read(|store| store.all::<pill_proto::Account>()).await.unwrap();
        let descriptor = crate::providers::registry().find("claude").unwrap();
        let pool = pool_of(&rows, &plan::Sealed::default(), &descriptor, "a", &[week(1.0, DAY)], &[grant("g", 1)]);
        assert_eq!(pool.iter().map(|p| (p.name.as_str(), p.provider.as_str())).collect::<Vec<_>>(), [("a", "claude"), ("b", "claude")]);
        assert_eq!(pool[0].resets.len(), 1);
    }

    /// A sign-in that chats but may not read its limits (a setup token with
    /// no usage scope, nothing to renew it with) is not signed out.
    #[tokio::test]
    async fn a_usage_read_refused_to_a_token_that_chats_does_not_sign_the_account_out() {
        let w = World::new("scope").await;
        let (base, _) = crate::cloudcode::tests::fake(|_| (401, r#"{"error":{"type":"permission_error"}}"#.into())).await;
        let account = view("cl-scope", "claude", &base);
        w.keys.put_secret(&account.credential, &held("setup-token"), 1).unwrap();
        let feed = w.feed(vec![account.clone()]);
        let descriptor = crate::providers::registry().find("claude").unwrap();
        let got = gather(&feed, &*w.clock(), &account, &descriptor).await;
        assert!(matches!(&got, Some(Got::Failed(why)) if why.contains("may not read")), "the limits say what went wrong");
        let after = feed.accounts_now().iter().find(|a| a.name == "cl-scope").cloned().unwrap();
        assert_eq!(after.state, AccountState::Ok, "{:?}", after.cause);
    }

    /// `hub.reset_plan` for a thread sees only the accounts that reach it,
    /// each reach planned on its own, with resets banked in both.
    #[tokio::test]
    async fn the_reset_plan_a_thread_reads_holds_only_the_resets_that_reach_it() {
        let w = World::new("reach").await;
        let compartment = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F01";
        let project = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01";
        w.member("compartment.create", json!({ "id": compartment, "name": "Client", "sealed": true })).await;
        w.member("project.create", json!({ "id": project, "name": "Client work" })).await;
        w.member("project.set_compartment", json!({ "project": project, "compartment": compartment })).await;
        let inside = w.member("thread.create", json!({ "project": project, "title": "Inside" })).await;
        let outside = w.member("thread.create", json!({ "title": "Outside" })).await;
        let thread_of = |a: &Applied| a.events.iter().find(|e| e.row.kind == pill_proto::RowKind::Thread).map(|e| e.row.id.clone()).unwrap();
        let (inside, outside) = (thread_of(&inside), thread_of(&outside));
        for name in ["open", "kept"] {
            w.account(name, "claude", "https://api.anthropic.com").await;
            w.read(name, vec![week(1.0, 5 * DAY)], vec![grant(&format!("g-{name}"), 1)]).await;
        }
        w.member("reach.set", json!({ "target": { "kind": "account", "account": "kept" }, "reach": { "projects": { "kind": "compartments", "compartments": [compartment] }, "threads": { "kind": "none" } } })).await;
        let as_thread = |id: &str| pill_proto::Actor::Thread { thread: id.parse().unwrap() };
        let owner = pill_proto::Actor::Member { member: w.owner.clone() };
        let ids = |plan: &Value| {
            let mut ids: Vec<String> = plan["steps"].as_array().unwrap().iter().map(|s| s["reset_id"].as_str().unwrap().to_owned()).collect();
            ids.sort();
            ids
        };
        let all = reset_plan(&w.record, &owner, json!({}), NOW).await.unwrap();
        assert_eq!(all["banked"], 2, "{all}");
        // Each reach its own pool: each spends its own reset.
        assert_eq!(ids(&all), ["g-kept", "g-open"], "{all}");
        let out = reset_plan(&w.record, &as_thread(&outside), json!({}), NOW).await.unwrap();
        assert_eq!((out["banked"].clone(), ids(&out)), (json!(1), vec!["g-open".to_string()]), "{out}");
        let ins = reset_plan(&w.record, &as_thread(&inside), json!({}), NOW).await.unwrap();
        assert_eq!((ins["banked"].clone(), ids(&ins)), (json!(1), vec!["g-kept".to_string()]), "a sealed compartment sees only what names it: {ins}");
    }

    /// An account kept to a compartment that is not sealed is planned with
    /// the room of the accounts that serve everywhere, which serve its work
    /// too: its reset waits. Kept to a sealed one, it has only its own room
    /// and spends now. Its reach's order never splits the pool.
    #[tokio::test]
    async fn an_everywhere_account_lends_room_only_outside_sealed_compartments() {
        let w = World::new("lend").await;
        let (open_c, sealed_c, other_c) = ("cmp_01ARZ3NDEKTSV4RRFFQ69G5F11", "cmp_01ARZ3NDEKTSV4RRFFQ69G5F12", "cmp_01ARZ3NDEKTSV4RRFFQ69G5F13");
        let (open_p, sealed_p) = ("prj_01ARZ3NDEKTSV4RRFFQ69G5F11", "prj_01ARZ3NDEKTSV4RRFFQ69G5F12");
        w.member("compartment.create", json!({ "id": open_c, "name": "Open client", "sealed": false })).await;
        w.member("compartment.create", json!({ "id": sealed_c, "name": "Sealed client", "sealed": true })).await;
        w.member("compartment.create", json!({ "id": other_c, "name": "Other client", "sealed": false })).await;
        for (project, compartment) in [(open_p, open_c), (sealed_p, sealed_c)] {
            w.member("project.create", json!({ "id": project, "name": project })).await;
            w.member("project.set_compartment", json!({ "project": project, "compartment": compartment })).await;
        }
        let thread_of = |a: &Applied| a.events.iter().find(|e| e.row.kind == pill_proto::RowKind::Thread).map(|e| e.row.id.clone()).unwrap();
        let in_open = thread_of(&w.member("thread.create", json!({ "project": open_p, "title": "Open" })).await);
        let in_sealed = thread_of(&w.member("thread.create", json!({ "project": sealed_p, "title": "Sealed" })).await);
        // One that serves everywhere, a tenth used and nothing banked; one
        // kept to each compartment, used up, a weekly reset banked.
        w.account("lend-open", "claude", "https://api.anthropic.com").await;
        w.read("lend-open", vec![week(0.1, 5 * DAY)], vec![]).await;
        for (name, compartments) in [("lend-ab", json!([open_c, other_c])), ("lend-ba", json!([other_c, open_c])), ("lend-sealed", json!([sealed_c]))] {
            w.account(name, "claude", "https://api.anthropic.com").await;
            w.read(name, vec![week(1.0, 5 * DAY)], vec![grant(&format!("g-{name}"), 1)]).await;
            w.member("reach.set", json!({ "target": { "kind": "account", "account": name }, "reach": { "projects": { "kind": "compartments", "compartments": compartments }, "threads": { "kind": "none" } } })).await;
        }
        let as_thread = |id: &str| pill_proto::Actor::Thread { thread: id.parse().unwrap() };
        let owner = pill_proto::Actor::Member { member: w.owner.clone() };
        let now_ids = |plan: &Value| {
            let mut ids: Vec<String> = plan["steps"].as_array().unwrap().iter().filter(|s| s["now"] == json!(true)).map(|s| s["reset_id"].as_str().unwrap().to_owned()).collect();
            ids.sort();
            ids
        };
        // The order a reach's compartments were set in is not another pool.
        let rows = w.record.read(|store| store.all::<pill_proto::Account>()).await.unwrap();
        let key = |name: &str| plan::reach_key(&rows.iter().find(|r| r.name == name).unwrap().reach);
        assert_eq!(key("lend-ab"), key("lend-ba"));
        let all = reset_plan(&w.record, &owner, json!({}), NOW).await.unwrap();
        assert_eq!(all["banked"], 3, "{all}");
        assert_eq!(now_ids(&all), ["g-lend-sealed"], "only the sealed compartment's account is dry now: {all}");
        let open = reset_plan(&w.record, &as_thread(&in_open), json!({}), NOW).await.unwrap();
        assert!(now_ids(&open).is_empty(), "the open compartment's work has room everywhere: {open}");
        assert!(!open["line"].as_str().unwrap().starts_with("Spend "), "{open}");
        let sealed = reset_plan(&w.record, &as_thread(&in_sealed), json!({}), NOW).await.unwrap();
        assert_eq!(now_ids(&sealed), ["g-lend-sealed"], "{sealed}");
        assert!(sealed["line"].as_str().unwrap().starts_with("Spend lend-sealed"), "{sealed}");
    }
}

#[cfg(test)]
mod muse_tests {
    use super::claim_tests::{view, World};
    use super::*;

    const NOW: Millis = 1_800_000_000_000;

    /// A Muse Code sign-in held at the hub: the Meta token, and the key
    /// minted with it (reached at `base`).
    fn held(base: &str) -> Held {
        let mut held = Held::from_secret("meta-oidc-secret");
        held.provider = Some("muse".into());
        held.expires_at = Some(NOW + 3_600_000);
        held.api_key = Some("mk-live".into());
        held.api_base_url = Some(format!("{base}/v1"));
        held.key_minted_at_ms = Some(NOW - 1_000);
        held.key_expires_at = Some(NOW + 3_600_000);
        held
    }

    /// Muse Code's quota lists its models and reads no limits: the hub asks
    /// for its models, and never reads (or fails to read) its limits.
    #[test]
    fn muse_codes_quota_lists_its_models_and_reads_no_limits() {
        let providers = crate::providers::registry();
        let muse = providers.find("muse").unwrap();
        let quota = muse.quota.clone().expect("Muse Code's quota");
        assert_eq!((quota.kind.as_str(), quota.summary.as_str(), quota.models.as_deref(), quota.every_ms), ("muse", "", Some("/muse-code/models"), 300_000));
        assert!(discover::lists_models(&muse) && !reads_limits(&muse));
        for other in ["claude", "codex", "google-antigravity", "opencode"] {
            let d = providers.find(other).unwrap();
            assert!(discover::lists_models(&d) && reads_limits(&d), "{other}");
        }
        // Its descriptor, read as a provider's whole list, says its models
        // are discovered.
        assert_eq!(muse.public()["model_source"], "discovered");
    }

    /// End to end at the hub: a signed-in Muse Code account's models are
    /// asked of Meta with the minted key, written to the record
    /// (`hub.models_discovered`) as its catalog and its models, hidden ones
    /// apart; its limits are never read.
    #[tokio::test]
    async fn a_muse_sign_ins_models_are_found_at_the_hub_and_its_limits_never_read() {
        let w = World::new("muse-discover").await;
        let list = json!({ "data": [
            { "id": "muse-wonder-1.0", "metadata": { "muse-code": { "name": "Muse Wonder 1.0", "reasoning": true, "tool_call": true, "limit": { "context": 1007997, "output": 128000 }, "background_agent_model": "muse-spark-1.3" } } },
            { "id": "muse-spark-1.3", "metadata": { "muse-code": { "name": "muse-spark-1.3", "reasoning": false, "tool_call": true } } },
            { "id": "assetgen-image-2", "metadata": { "muse-code": { "name": "AssetGen", "is_hidden": true } } }
        ] })
        .to_string();
        let (base, seen) = crate::cloudcode::tests::fake(move |seen| match (seen.path.as_str(), seen.header("authorization")) {
            ("/muse-code/models", Some("Bearer mk-live")) => (200, list.clone()),
            _ => (401, "{}".into()),
        })
        .await;
        w.member("account.add", json!({ "name": "Muse", "kind": "sign_in", "provider": "muse", "format": "responses", "address": "https://api.meta.ai", "models": {} })).await;
        let mut muse = view("Muse", "muse", "https://api.meta.ai");
        muse.format = "responses".into();
        w.keys.put_secret(&muse.credential, &held(&base).to_secret(), NOW).unwrap();
        let feed = w.feed(vec![muse.clone()]);
        let descriptor = crate::providers::registry().find("muse").unwrap();

        // Its limits: nothing read, nothing asked, nothing failed.
        assert!(matches!(read_once(&feed, &muse, &descriptor, descriptor.quota.as_ref().unwrap(), NOW).await, Got::Read(r) if r == Reading::default()));
        read(&feed, &w.record, &*w.clock(), &muse, &descriptor).await;
        assert!(seen.lock().unwrap().is_empty(), "its limits are never asked for");
        assert!(w.row("Muse").await.windows.is_empty());

        // Its models: asked with the minted key, and kept.
        discover::discover(&feed, &w.record, &*w.clock(), &muse, &descriptor).await;
        let row = w.row("Muse").await;
        let discovery = row.catalog.discovery.clone().expect("looked");
        assert!(discovery.ok && discovery.found == 2, "{discovery:?}");
        assert_eq!(discovery.hidden, ["assetgen-image-2"]);
        assert_eq!(row.catalog.models.keys().map(String::as_str).collect::<Vec<_>>(), ["muse-spark-1.3", "muse-wonder-1.0"]);
        assert!(row.catalog.models.values().all(|m| m.source == pill_proto::ModelSource::Discovered && m.enabled));
        assert_eq!(row.models.keys().map(String::as_str).collect::<Vec<_>>(), ["muse-spark-1.3", "muse-wonder-1.0"]);
        let wonder = &row.catalog.models["muse-wonder-1.0"];
        assert_eq!((wonder.display_name.as_deref(), wonder.caps.context_window), (Some("Muse Wonder 1.0"), Some(1_007_997)));
        assert!(row.catalog.models["muse-spark-1.3"].caps.is_small_fast, "the background agent's model");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].path.as_str(), seen[0].header("authorization")), ("/muse-code/models", Some("Bearer mk-live")));
        assert!(seen[0].header("user-agent").is_some_and(|ua| ua.starts_with("muse-code/")));
    }
}

#[cfg(test)]
mod routing_tests {
    use super::claim_tests::{view, World};
    use super::*;

    /// A ChatGPT sign-in as the hub works it out, with the harnesses on it.
    fn chatgpt(harnesses: &[&str]) -> AccountView {
        let mut a = view("ChatGPT", "codex", "https://chatgpt.com/backend-api/codex");
        a.format = "responses".into();
        a.only_harnesses = true;
        a.harnesses = harnesses.iter().map(|h| (*h).to_owned()).collect();
        a
    }

    fn names(accounts: &[AccountView]) -> Vec<String> {
        readable(accounts).into_iter().map(|(a, _)| a.name).collect()
    }

    /// A direct sign-in no added harness runs on is never read (limits,
    /// models, project or saved resets); one a harness runs on is, as is one
    /// whose harnesses were not worked out (a gateway run alone). One leased
    /// never is.
    #[test]
    fn only_a_sign_in_a_harness_runs_on_is_read() {
        assert_eq!(names(&[chatgpt(&["codex"])]), ["ChatGPT"]);
        assert!(names(&[chatgpt(&[])]).is_empty(), "no added harness runs on it");
        let mut alone = chatgpt(&[]);
        alone.only_harnesses = false;
        assert_eq!(names(&[alone]), ["ChatGPT"]);
        let mut leased = chatgpt(&["codex"]);
        leased.leased = true;
        assert!(names(&[leased]).is_empty());
    }

    /// End to end from the record: with Codex added and Codex Security only
    /// available, the ChatGPT sign-in is read while Codex runs on it, not
    /// once Codex is put on pill-router, and again as soon as Codex is put
    /// back on it, each on the feed's next reread, with no restart.
    #[tokio::test]
    async fn a_sign_in_is_read_again_as_soon_as_a_harness_runs_on_it_again() {
        let w = World::new("routing").await;
        w.member("harness.add", json!({ "name": "codex", "version": "1" })).await;
        w.member("harness.add", json!({ "name": "codex-security", "version": "1", "available": true })).await;
        w.member("account.add", json!({ "name": "ChatGPT", "kind": "sign_in", "provider": "codex", "format": "responses", "address": "https://chatgpt.com/backend-api/codex", "credential": "account:ChatGPT", "models": {} })).await;
        w.member("pill_router.connect", json!({ "url": "http://127.0.0.1:8317", "verify": false, "has_key": true })).await;
        let feed = w.feed(Vec::new());
        let auth = |mode: &str| json!({ "harness": "codex", "mode": mode });

        assert!(feed.reread(&w.record).await);
        assert_eq!(names(&feed.accounts_now()), ["ChatGPT"]);

        w.member("harness.set_auth", auth("pill_router")).await;
        assert!(feed.reread(&w.record).await);
        let now = feed.accounts_now();
        let row = now.iter().find(|a| a.name == "ChatGPT").expect("still shown");
        assert!(row.harnesses.is_empty() && !row.sign_in_in_use(), "{:?}", row.harnesses);
        assert!(names(&now).is_empty(), "Codex Security only available keeps nothing read");

        w.member("harness.set_auth", auth("account")).await;
        assert!(feed.reread(&w.record).await);
        assert_eq!(names(&feed.accounts_now()), ["ChatGPT"]);
    }
}
