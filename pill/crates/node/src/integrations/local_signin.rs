//! A sign-in a built-in's own CLI or app already keeps on this machine:
//! looked for as its Connect sheet opens ([`IntegrationOp::LocalSigninDetect`])
//! and, on the owner's one click, copied into a profile
//! ([`IntegrationOp::ProfileLocalSigninAdopt`]).
//!
//! - A closed list of sources ([`LocalSigninSource`]): the hub names one,
//!   never a path. Each one's files are named here.
//! - Files alone. No Keychain is ever asked, and `security` never run: a
//!   CLI that keeps its sign-in there reads as not signed in. The one
//!   program run is `tailscale status`, for Tailscale.
//! - Read strictly ([`read_plain`]): each folder under the person's home
//!   opened without following a link, the file a plain one with one name,
//!   this user's, that no one else may write, by its mode or by an access
//!   list ([`Alone`]), and no larger than its cap.
//!   (A folder the person names in `XDG_CONFIG_HOME` and the like is taken
//!   as named.) Off Tokio and bounded ([`crate::fs_probe`]), under no lock
//!   but a sign-out's, which asks who gcloud is signed in as.
//!   gcloud's database is copied from the files held open and read there
//!   ([`Database`]), never opened again by its path.
//! - Only the active account is taken, and only what signs it in: one AWS
//!   key, GitHub's `github.com` token, one gcloud account in a
//!   configuration written anew. A sign-in that acts through something
//!   narrower (an assumed role, an impersonated service account) or runs a
//!   program for its keys is not taken: a copy without that would reach
//!   further than the person's own CLI does. Read as that CLI reads it
//!   ([`ini`]), and refused where that is in doubt.
//! - Never one whose token is replaced as it is renewed (Cloudflare's,
//!   Vercel's, Railway's hour-long one): the first of two programs to renew
//!   it signs the other out, and Pill's own check would be that program.
//! - Checked before it is kept. The copy goes in a profile folder of its own
//!   ([`Staged`]), the integration's live check runs there, and only one
//!   that passes is moved into the profile, under its lock and only if it
//!   was neither removed ([`super::local_import::wipes_of`]) nor canceled
//!   ([`settle`]) meanwhile. One that does not pass leaves the profile
//!   exactly as it was, and so does a crash at any step ([`Record`]).
//! - gcloud's copy is the very token this machine's own gcloud signs in with,
//!   and its sign-out ends the account's sign-ins at Google, that one with
//!   them: a profile that has it is marked
//!   ([`SHARED`]), and signed out by removing the copy alone
//!   ([`sign_out_here`]). So is one signed in on its own as an account this
//!   machine's gcloud has too ([`HereOnly`]).
//! - What goes back is closed: found or not, whose, a fault by name. Never a
//!   value, a path or what a program printed.
//!
//! [`IntegrationOp::LocalSigninDetect`]: pill_proto::integrations_exec::IntegrationOp::LocalSigninDetect
//! [`IntegrationOp::ProfileLocalSigninAdopt`]: pill_proto::integrations_exec::IntegrationOp::ProfileLocalSigninAdopt

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

use pill_proto::integrations_exec::{local_signin_account, IntegrationResult, IntegrationRunSpec, LocalSigninDetail, LocalSigninFault, LocalSigninSource, OwnerStep, SecretMap};
use rusqlite::types::{Value as SqlValue, ValueRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

use super::local_import::{wipe, wipes_of};
use super::{refused, Runner, DIR, PROFILES, SECRETS, SET_ASIDE};

/// How long the files are waited for.
const READ_WAIT: Duration = Duration::from_secs(10);
/// How long `tailscale status` is waited for.
const STATUS_WAIT: Duration = Duration::from_secs(5);
/// The most of a credential file read.
const FILE_MOST: u64 = 256 * 1024;
/// The most of gcloud's credential database, and of each file SQLite keeps
/// beside it.
const DATABASE_MOST: u64 = 16 * 1024 * 1024;
/// How often it is copied again where gcloud wrote to it meanwhile.
const DATABASE_TRIES: usize = 3;
/// The most of `tailscale status` read.
const STATUS_MOST: u64 = 256 * 1024;
/// The longest token taken.
const TOKEN_MOST: usize = 16 * 1024;
/// What a staging profile's slug starts with, 32 hex digits after it. A
/// person may name one just so: only a [`Record`] says which is a copy.
const STAGING: &str = "adopt-";
/// Where each adoption under way keeps its [`Record`], in the secrets
/// folder, which no run is ever given. No integration's id starts so.
const ADOPTING: &str = ".adopting";
/// An adoption's record, in its own folder there.
const RECORD: &str = "record.json";
/// The profile's folder and secrets from before, while they are replaced.
const BEFORE: &str = "before";
const BEFORE_SECRETS: &str = "before.json";
/// A copy put aside as it is taken back.
const AFTER: &str = "after";
/// A mark there: `over@<integration>@<profile>`. What the adoption keeps of
/// that profile from before is never put back ([`bar`]).
const OVER: &str = "over";
/// In a profile's folder: the gcloud sign-in there was copied from this
/// machine's own, one token for both. An id of the copy's own on its first
/// line, the account on its second.
const SHARED: &str = ".pill-adopted-local-signin";
/// Said as a profile marked so is signed out.
const SHARED_REMOVED: &str = "Pill's copy of this sign-in was removed. gcloud's own sign-in on this machine was not revoked, and still works there.\n";
/// Said as one is that has a sign-in of its own, of an account this machine's
/// gcloud has too.
const SAME_ACCOUNT_REMOVED: &str = "Pill's copy of this sign-in was removed. gcloud on this machine is signed in to the same account, so nothing was revoked at Google, and it still works there.\n";
/// Said as one is that has other accounts beside it.
const SAME_ACCOUNT_AND_OTHERS_REMOVED: &str = "Pill's copies of this profile's accounts were removed. gcloud on this machine is signed in to one of them, so none was revoked at Google. It still works there, and the profile's other accounts stay valid at Google until you revoke them.\n";
/// Said where it could not be told whether that is so.
const UNSURE_REMOVED: &str = "Pill's copy of this sign-in was removed. Whether gcloud on this machine is signed in to the same account could not be read, so nothing was revoked at Google.\n";
/// What a database's copy goes in there starts with.
const READING: &str = "read-";
/// A mark there: the SHA-256 of a [`RECORD`] that a start could make nothing of
/// ([`sweep`]).
const SWEEP_FAILED: &str = ".sweep-failed";
/// What the folder of an adoption no start can put right is called in
/// [`SET_ASIDE`], its own name after it.
const ADOPTING_ASIDE: &str = "adopting-";
/// The most presses remembered as canceled or kept, past those under way.
const PRESSES_MOST: usize = 512;
/// Where `pscale` keeps its sign-in, under its home.
const PLANETSCALE_TOKEN: &str = ".config/planetscale/access-token";
/// The same in a profile's folder, whose `home` is its `HOME` on Linux.
const PLANETSCALE_IN_PROFILE: &str = "home/.config/planetscale/access-token";
/// What the way in it is adopted for asks for.
const PLANETSCALE_SERVICE_TOKEN: &str = "PLANETSCALE_SERVICE_TOKEN";

/// Said for a source this node does not look for.
const UNSUPPORTED: &str = "This machine can't look for that sign-in: update Pill on it, or sign in the usual way.";

/// Where this person's CLIs keep their files.
#[derive(Clone, Debug)]
struct Places {
    home: PathBuf,
    /// `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `CLOUDSDK_CONFIG`, where set.
    config: Option<PathBuf>,
    data: Option<PathBuf>,
    gcloud: Option<PathBuf>,
    macos: bool,
    /// Where a Mac keeps the apps every account shares.
    applications: PathBuf,
    /// The node's own folder for what is copied to be read ([`Database`]):
    /// none as a sheet only looks, when nothing is copied at all.
    scratch: Option<PathBuf>,
    /// Who else could write what is read.
    alone: Alone,
}

impl Places {
    fn here(scratch: Option<PathBuf>) -> Places {
        let named = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
        Places { home: crate::harness_tools::real_home(), config: named("XDG_CONFIG_HOME"), data: named("XDG_DATA_HOME"), gcloud: named("CLOUDSDK_CONFIG"), macos: cfg!(target_os = "macos"), applications: PathBuf::from("/Applications"), scratch, alone: Alone { own_group, no_lists } }
    }

    /// `rel` in the CLI's config folder: `XDG_CONFIG_HOME`, else
    /// `~/Library/Preferences` for a CLI that uses it on a Mac, else
    /// `~/.config`.
    fn in_config(&self, rel: &str) -> (PathBuf, String) {
        match (&self.config, self.macos) {
            (Some(config), _) => (config.clone(), rel.to_owned()),
            (None, true) => (self.home.clone(), format!("Library/Preferences/{rel}")),
            (None, false) => self.in_dot_config(rel),
        }
    }

    /// `rel` in `XDG_CONFIG_HOME`, else in `~/.config` whatever the system,
    /// walked from the home itself.
    fn in_dot_config(&self, rel: &str) -> (PathBuf, String) {
        match &self.config {
            Some(config) => (config.clone(), rel.to_owned()),
            None => (self.home.clone(), format!(".config/{rel}")),
        }
    }
}

/// A sign-in as read: the files and variables a profile keeps it as. Never
/// printed, and wiped as it is let go.
struct Found {
    /// By path in the profile's folder.
    files: Vec<(&'static str, Vec<u8>)>,
    /// gcloud's one account, for a database of its own.
    gcloud: Option<(String, SqlValue)>,
    secrets: Vec<(&'static str, String)>,
    account: Option<String>,
    temporary: bool,
}

impl Found {
    /// Kept as files alone.
    fn files(files: Vec<(&'static str, Vec<u8>)>, account: Option<String>) -> Found {
        Found { files, gcloud: None, secrets: Vec::new(), account, temporary: false }
    }

    /// Kept as sealed variables alone.
    fn secrets(secrets: Vec<(&'static str, String)>, account: Option<String>) -> Found {
        Found { files: Vec::new(), gcloud: None, secrets, account, temporary: false }
    }

    /// Every word of it long enough to be a token: what a check's own words
    /// are cleared of before they are logged ([`redacted`]).
    fn private_words(&self) -> Vec<Zeroizing<String>> {
        let value: &[u8] = match self.gcloud.as_ref().map(|(_, value)| value) {
            Some(SqlValue::Text(text)) => text.as_bytes(),
            Some(SqlValue::Blob(bytes)) => bytes.as_slice(),
            _ => &[],
        };
        let texts = self.files.iter().map(|(_, bytes)| bytes.as_slice()).chain(self.secrets.iter().map(|(_, value)| value.as_bytes())).chain([value]);
        texts
            .filter_map(|bytes| std::str::from_utf8(bytes).ok())
            .flat_map(|text| text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '{' | '}')))
            .filter(|word| word.len() >= 16)
            .map(|word| Zeroizing::new(word.to_owned()))
            .collect()
    }
}

impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Found").field("values", &"[private]").field("temporary", &self.temporary).finish()
    }
}

impl Drop for Found {
    fn drop(&mut self) {
        self.files.iter_mut().for_each(|(_, bytes)| bytes.zeroize());
        self.secrets.iter_mut().for_each(|(_, value)| wipe(value));
        match self.gcloud.as_mut() {
            Some((_, SqlValue::Text(text))) => wipe(text),
            Some((_, SqlValue::Blob(bytes))) => bytes.zeroize(),
            _ => {}
        }
    }
}

/// A JSON file as read, its every text wiped as it is let go.
struct Kept(Value);

impl std::ops::Deref for Kept {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.0
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        fn clear(value: &mut Value) {
            match value {
                Value::String(text) => wipe(text),
                Value::Array(values) => values.iter_mut().for_each(clear),
                Value::Object(values) => values.values_mut().for_each(clear),
                _ => {}
            }
        }
        clear(&mut self.0);
    }
}

/// A profile's kept secrets, wiped as they are let go.
struct Secrets(BTreeMap<String, String>);

impl Drop for Secrets {
    fn drop(&mut self) {
        self.0.values_mut().for_each(wipe);
    }
}

// ----------------------------------------------- a press, and its cancel

/// How a press ended for the profile: whichever is said first stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Cancelled,
    Kept,
}

type Press = (PathBuf, String, String, String);

/// What is known of one press.
struct Known {
    press: Press,
    fate: Option<Fate>,
    /// How many orders for it run now: never let go of while one does.
    running: usize,
}

/// Presses by the node's folder, integration, profile and the id the sheet
/// gave each. By id, never by a count: a cancel that comes before the press
/// it is for still stops that one, and never the next.
static PRESSES: std::sync::Mutex<VecDeque<Known>> = std::sync::Mutex::new(VecDeque::new());

fn presses() -> std::sync::MutexGuard<'static, VecDeque<Known>> {
    PRESSES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What is known of `press` changed by `change`, made if it was not known:
/// the oldest that has ended goes to make room, never one still running.
fn know<T>(press: &Press, change: impl FnOnce(&mut Known) -> T) -> T {
    let mut presses = presses();
    if let Some(known) = presses.iter_mut().find(|known| known.press == *press) {
        return change(known);
    }
    if presses.len() >= PRESSES_MOST
        && let Some(ended) = presses.iter().position(|known| known.running == 0)
    {
        presses.remove(ended);
    }
    let mut known = Known { press: press.clone(), fate: None, running: 0 };
    let changed = change(&mut known);
    presses.push_back(known);
    changed
}

/// Settles a press as `fate`, unless it was settled already: how it stands.
fn settle(press: &Press, fate: Fate) -> Fate {
    know(press, |known| *known.fate.get_or_insert(fate))
}

/// A press under way, until it is dropped. One the sheet gave no id is
/// canceled by none.
struct UnderWay(Option<Press>);

impl UnderWay {
    fn begin(press: Option<Press>) -> UnderWay {
        if let Some(press) = &press {
            know(press, |known| known.running += 1);
        }
        UnderWay(press)
    }

    fn canceled(&self) -> bool {
        self.0.as_ref().is_some_and(|press| know(press, |known| known.fate == Some(Fate::Cancelled)))
    }

    /// Whether it may be kept: said once, and a cancel after it is too late.
    fn kept(&self) -> bool {
        self.0.as_ref().is_none_or(|press| settle(press, Fate::Kept) == Fate::Kept)
    }

    /// Not kept after all: a cancel that comes now is told so.
    fn not_kept(&self) {
        if let Some(press) = &self.0 {
            know(press, |known| known.fate = None);
        }
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        if let Some(press) = &self.0 {
            know(press, |known| known.running = known.running.saturating_sub(1));
        }
    }
}

/// [`IntegrationOp::ProfileLocalSigninCancel`] answered: whether the press
/// was stopped. Not, where its sign-in was the profile's already.
///
/// [`IntegrationOp::ProfileLocalSigninCancel`]: pill_proto::integrations_exec::IntegrationOp::ProfileLocalSigninCancel
pub(super) fn cancel(runner: &Runner, integration: &str, profile: &str, attempt: &str) -> IntegrationResult {
    if attempt.is_empty() || runner.profile_dir(integration, profile).is_err() {
        return refused(UNSUPPORTED);
    }
    let press = (runner.data.clone(), integration.to_owned(), profile.to_owned(), attempt.to_owned());
    IntegrationResult::LocalSigninCancelled { stopped: settle(&press, Fate::Cancelled) == Fate::Cancelled }
}

/// [`IntegrationOp::LocalSigninDetect`] answered. A sign-in this node would
/// refuse to adopt reads as none: the same code reads for both, but that
/// gcloud's database is held to the rules for a file and not read, for
/// reading it takes a copy, and none is made until the owner presses.
///
/// [`IntegrationOp::LocalSigninDetect`]: pill_proto::integrations_exec::IntegrationOp::LocalSigninDetect
pub(super) async fn detect(runner: &Runner, integration: &str, source: LocalSigninSource) -> IntegrationResult {
    if source.integration_id() != Some(integration) {
        return refused(UNSUPPORTED);
    }
    let none = IntegrationResult::LocalSigninDetected { found: false, account_hint: None, detail: None };
    match source {
        LocalSigninSource::TailscaleLocalDaemon => match tailscale(runner).await {
            Ok(account_hint) => IntegrationResult::LocalSigninDetected { found: true, account_hint, detail: Some(LocalSigninDetail::Running) },
            Err(_) => none,
        },
        LocalSigninSource::DiaLocalApp => match bounded_in(source, Places::here(None), |places| Ok(dia(places))).await {
            Ok(Some(detail)) => IntegrationResult::LocalSigninDetected { found: true, account_hint: None, detail: Some(detail) },
            _ => none,
        },
        _ => match bounded_in(source, Places::here(None), move |places| read(places, source)).await {
            Ok(found) => IntegrationResult::LocalSigninDetected { found: true, account_hint: found.account.clone(), detail: found.temporary.then_some(LocalSigninDetail::Temporary) },
            Err(_) => none,
        },
    }
}

/// [`IntegrationOp::ProfileLocalSigninAdopt`] answered: read, staged,
/// checked, and only then the profile's.
///
/// [`IntegrationOp::ProfileLocalSigninAdopt`]: pill_proto::integrations_exec::IntegrationOp::ProfileLocalSigninAdopt
pub(super) async fn adopt(runner: &Runner, run: IntegrationRunSpec, source: LocalSigninSource, timeout_ms: u64, expect_json: &BTreeMap<String, Value>, attempt: &str) -> IntegrationResult {
    adopt_from(runner, run, source, timeout_ms, expect_json, attempt, Places::here(Some(adopting(&runner.data)))).await
}

async fn adopt_from(runner: &Runner, mut run: IntegrationRunSpec, source: LocalSigninSource, timeout_ms: u64, expect_json: &BTreeMap<String, Value>, attempt: &str, places: Places) -> IntegrationResult {
    let own = source.adopts() && source.integration_id() == Some(run.integration_id.as_str()) && runner.profile_dir(&run.integration_id, &run.profile).is_ok();
    // A value typed for the profile would stand against the copy.
    let typed = source.typed_envs().iter().any(|name| run.profile_env.contains_key(*name));
    if !own || typed || run.proxied || run.aws_sso.is_some() {
        return not_adopted(LocalSigninFault::Unsupported);
    }
    let press = UnderWay::begin((!attempt.is_empty()).then(|| (runner.data.clone(), run.integration_id.clone(), run.profile.clone(), attempt.to_owned())));
    if press.canceled() {
        return not_adopted(LocalSigninFault::Cancelled);
    }
    if source == LocalSigninSource::TailscaleLocalDaemon {
        return match tailscale(runner).await {
            Err(_) if press.canceled() => not_adopted(LocalSigninFault::Cancelled),
            Ok(_) if !press.kept() => not_adopted(LocalSigninFault::Cancelled),
            Ok(account_label) => IntegrationResult::LocalSigninAdopted { adopted: true, saved: Vec::new(), account_label, fault: None },
            Err(fault) => not_adopted(fault),
        };
    }
    // With nothing to check it by, no copy is ever said good.
    if run.argv.is_empty() {
        return not_adopted(LocalSigninFault::Unsupported);
    }
    let wiped = wipes_of(runner, &run.integration_id, &run.profile);
    let read = bounded_in(source, places, move |places| read(places, source)).await;
    // No program is run with it once it is canceled.
    if press.canceled() {
        return not_adopted(LocalSigninFault::Cancelled);
    }
    let mut found = match read {
        Ok(found) => found,
        Err(fault) => return not_adopted(fault),
    };
    let mut staged = match Staged::make(runner, &run.integration_id, &found) {
        Ok(staged) => staged,
        Err(()) => return not_adopted(LocalSigninFault::NotKept),
    };
    let (account_label, private) = (found.account.take(), found.private_words());
    drop(found);
    let profile = std::mem::replace(&mut run.profile, staged.slug.clone());
    let probed = runner.probe(&run, timeout_ms, &[], None, None, expect_json).await;
    // However the check ended: one canceled is said to be, never expired.
    if press.canceled() {
        return not_adopted(LocalSigninFault::Cancelled);
    }
    let failed = match probed {
        IntegrationResult::Probed { found: true, ok: true, .. } => None,
        IntegrationResult::Probed { found: false, .. } => return not_adopted(LocalSigninFault::NotInstalled),
        IntegrationResult::Probed { reason, .. } => Some(reason.unwrap_or_default()),
        IntegrationResult::Refused { reason } => Some(reason),
        _ => Some(String::new()),
    };
    if let Some(reason) = failed {
        let fault = fault_of(&reason);
        // Kept nowhere else: the hub is told the fault by name alone.
        tracing::warn!(integration = %run.integration_id, ?fault, "a sign-in on this machine did not pass its check: {}", runner.redact(&redacted(&reason, &private)));
        return not_adopted(fault);
    }
    let _turn = runner.profile_lock(&run.integration_id, &profile).lock_owned().await;
    if wipes_of(runner, &run.integration_id, &profile) != wiped {
        return not_adopted(LocalSigninFault::Removed);
    }
    // Under the lock, and before anything of the profile's is touched.
    if !press.kept() {
        return not_adopted(LocalSigninFault::Cancelled);
    }
    match staged.keep(&profile, &run.secret_envs, &|_| ()) {
        Ok(saved) => IntegrationResult::LocalSigninAdopted { adopted: true, saved, account_label, fault: None },
        Err(()) => {
            press.not_kept();
            not_adopted(LocalSigninFault::NotKept)
        }
    }
}

fn not_adopted(fault: LocalSigninFault) -> IntegrationResult {
    IntegrationResult::LocalSigninAdopted { adopted: false, saved: Vec::new(), account_label: None, fault: Some(fault) }
}

/// `reason` with every word of the sign-in's own hidden.
fn redacted(reason: &str, private: &[Zeroizing<String>]) -> String {
    private.iter().fold(reason.to_owned(), |said, word| said.replace(word.as_str(), "[private]"))
}

/// What a check that did not pass says of the copy. A service that could not
/// be reached says nothing of the sign-in, and nor does one that failed or
/// had enough of being asked, or a program that did not run: only its own
/// word that the sign-in is over is [`LocalSigninFault::Rejected`].
fn fault_of(reason: &str) -> LocalSigninFault {
    const AWAY: &[&str] = &["timed out", "timeout", "could not resolve", "could not connect", "failed to connect", "no such host", "network is unreachable", "connection refused", "connection reset", "enotfound", "econn", "eai_again", "etimedout", "temporary failure", "fetch failed", "error sending request", "service unavailable", "bad gateway"];
    const TROUBLE: &[&str] = &["too many requests", "rate limit", "internal server error", "throttl"];
    const OVER: &[&str] = &[
        "unauthorized", "unauthenticated", "not authorized", "not authenticated", "must be authenticated", "bad credentials", "invalid credentials", "invalid_grant", "invalid_token", "invalid token", "invalid access token", "token is invalid", "token is not valid", "invalidclienttokenid", "signaturedoesnotmatch", "expiredtoken", "authentication failed", "authentication required", "not logged in", "not signed in", "please log in", "please login",
        "log in again", "login again", "sign in again", "reauthenticat", "no valid credentials", "any valid credentials", "revoked",
    ];
    let said = reason.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    let status = |wanted: &dyn Fn(u16) -> bool| {
        ["http", "status", "code"].iter().any(|word| said.contains(word)) && said.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word.len() == 3 && word.parse().is_ok_and(wanted))
    };
    // A manifest's own flag for it (`expect_json`), said to be false.
    let flagged = said.contains("its test's json does not say") && said.contains("it says false");
    if has(AWAY) {
        LocalSigninFault::Unreachable
    } else if has(TROUBLE) || status(&|code| code == 429 || (500..600).contains(&code)) {
        LocalSigninFault::CheckFailed
    } else if flagged || has(OVER) || (said.contains("expired") && !said.contains("certificate")) || status(&|code| code == 401) {
        LocalSigninFault::Rejected
    } else {
        LocalSigninFault::CheckFailed
    }
}

/// `read` off Tokio, waited for at most [`READ_WAIT`]; one that comes late
/// is dropped (wiped) unkept.
async fn bounded_in<T: Send + 'static>(source: LocalSigninSource, places: Places, read: impl FnOnce(&Places) -> Result<T, LocalSigninFault> + Send + 'static) -> Result<T, LocalSigninFault> {
    if places.home.as_os_str().is_empty() || !places.home.is_absolute() {
        return Err(LocalSigninFault::NotFound);
    }
    bounded(source, places, read).await
}

/// [`bounded_in`], a home known or not.
async fn bounded<T: Send + 'static>(source: LocalSigninSource, places: Places, read: impl FnOnce(&Places) -> Result<T, LocalSigninFault> + Send + 'static) -> Result<T, LocalSigninFault> {
    let key = PathBuf::from(format!("integration-local-signin/{}", source.integration_id().unwrap_or_default()));
    crate::fs_probe::probe_bounded_async(&key, READ_WAIT, move || read(&places)).await.unwrap_or(Err(LocalSigninFault::Unreadable))
}

// ------------------------------------------------------------ the sources

fn read(places: &Places, source: LocalSigninSource) -> Result<Found, LocalSigninFault> {
    match source {
        LocalSigninSource::AwsLocalConfig => aws(places),
        LocalSigninSource::GithubLocalConfig => github(places),
        LocalSigninSource::CloudflareLocalConfig => cloudflare(places),
        LocalSigninSource::GcpLocalConfig => gcloud(places),
        LocalSigninSource::VercelLocalConfig => vercel(places),
        LocalSigninSource::FlyctlLocalConfig => flyctl(places),
        LocalSigninSource::RailwayLocalConfig => railway(places),
        LocalSigninSource::NetlifyLocalConfig => netlify(places),
        LocalSigninSource::HerokuLocalConfig => heroku(places),
        LocalSigninSource::PlanetscaleLocalConfig => planetscale(places),
        LocalSigninSource::TailscaleLocalDaemon | LocalSigninSource::DiaLocalApp | LocalSigninSource::Unknown => Err(LocalSigninFault::Unsupported),
    }
}

/// The `default` profile's key, from `~/.aws/credentials`, else
/// `~/.aws/config`. None where that profile signs in some other way (a
/// role, a program, IAM Identity Center): its key alone is not who it is.
/// Sealed, never copied as files: the profile's own runs point
/// `AWS_CONFIG_FILE` and `AWS_SHARED_CREDENTIALS_FILE` at empty folders.
fn aws(places: &Places) -> Result<Found, LocalSigninFault> {
    const OTHER_WAYS: &[&str] = &["role_arn", "source_profile", "credential_source", "credential_process", "web_identity_token_file", "login_session"];
    // The files first, whole: what narrows the key may be in either.
    let mut files = Vec::new();
    for file in [".aws/credentials", ".aws/config"] {
        match read_text(places, &places.home, file) {
            Ok(text) => files.push(ini(&text)?),
            Err(LocalSigninFault::NotFound) => {}
            Err(fault) => return Err(fault),
        }
    }
    let mut kept: Option<&Section> = None;
    // `[DEFAULT]` stands in every section the AWS CLI reads: whatever it sets
    // is the default profile's too, and may narrow it.
    if files.iter().flatten().any(|section| section.name == "DEFAULT" && section.settings.iter().any(|(_, value)| !value.is_empty())) {
        return Err(LocalSigninFault::NotFound);
    }
    for sections in &files {
        let mut own = sections.iter().filter(|section| aws_default(&section.name));
        let Some(default) = own.next() else { continue };
        // Named both ways in one file: which of the two is meant is in doubt.
        if own.next().is_some() {
            return Err(LocalSigninFault::Unreadable);
        }
        if default.settings.iter().any(|(key, _)| OTHER_WAYS.contains(&key.as_str()) || key.starts_with("sso_")) {
            return Err(LocalSigninFault::NotFound);
        }
        // A key is one file's whole: never an ID from one and a secret
        // from the other.
        if kept.is_none_or(|kept| kept.get("aws_access_key_id").is_none()) {
            kept = Some(default);
        }
    }
    let take = |key: &str| kept.and_then(|kept| kept.get(key)).map(|value| Zeroizing::new(value.to_owned()));
    let (id, secret, session) = (take("aws_access_key_id"), take("aws_secret_access_key"), take("aws_session_token"));
    let (Some(mut id), Some(mut secret)) = (id, secret) else { return Err(LocalSigninFault::NotFound) };
    let id_ok = (16..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    // A short-lived key (`ASIA…`) signs nothing without its token.
    if !id_ok || !token_ok(&secret) || session.as_deref().is_some_and(|token| !token_ok(token)) || (id.starts_with("ASIA") && session.is_none()) {
        return Err(LocalSigninFault::NotFound);
    }
    let temporary = session.is_some();
    let mut secrets = vec![("AWS_ACCESS_KEY_ID", std::mem::take(&mut *id)), ("AWS_SECRET_ACCESS_KEY", std::mem::take(&mut *secret))];
    secrets.extend(session.map(|mut token| ("AWS_SESSION_TOKEN", std::mem::take(&mut *token))));
    let mut found = Found::secrets(secrets, None);
    found.temporary = temporary;
    Ok(found)
}

/// Whether a section is the default profile's: `[default]`, or `[profile
/// default]` as `~/.aws/config` may name it, quoted or not.
fn aws_default(section: &str) -> bool {
    let plain: String = section.chars().filter(|c| !matches!(c, '"' | '\'' | '\\')).collect();
    section == "default" || plain.split_whitespace().eq(["profile", "default"])
}

/// `github.com`'s sign-in from `gh`'s `hosts.yml`, written as a file of its
/// own: no other host's token comes with it.
fn github(places: &Places) -> Result<Found, LocalSigninFault> {
    let (base, rel) = places.in_dot_config("gh/hosts.yml");
    let text = read_text(places, &base, &rel)?;
    let (user, token) = super::gh_hosts_signin(&text).ok_or(LocalSigninFault::NotFound)?;
    let token = Zeroizing::new(token);
    let user = user.filter(|user| !user.is_empty() && user.len() <= 64 && user.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')));
    // Made whole at once: a text that grows leaves its earlier selves behind.
    let hosts = match &user {
        Some(user) => format!("github.com:\n    git_protocol: https\n    oauth_token: \"{0}\"\n    user: \"{user}\"\n    users:\n        \"{user}\":\n            oauth_token: \"{0}\"\n", *token),
        None => format!("github.com:\n    git_protocol: https\n    oauth_token: \"{}\"\n", *token),
    };
    Ok(Found::files(vec![("hosts.yml", hosts.into_bytes())], user.as_deref().and_then(local_signin_account)))
}

/// Only a sign-in with no refresh token. Cloudflare replaces that token each
/// time it is used and ends the sign-in of whoever uses the old one again
/// (`plugins/integrations/cloudflare/AUDIT.md`): Pill's own check of a copy
/// would sign the person's `cf` out.
fn cloudflare(places: &Places) -> Result<Found, LocalSigninFault> {
    let (base, rel) = places.in_config("cloudflare/config/default.json");
    let mut bytes = read_plain(places, &base, &rel)?;
    lasting_token(&bytes, "oauth_token")?;
    Ok(Found::files(vec![("config/cloudflare/config/default.json", std::mem::take(&mut *bytes))], None))
}

/// The first of the folders `vercel` looks in that holds a sign-in, where it
/// has no refresh token: Vercel replaces that one as it is used too, and its
/// CLI empties its own file when a renewal is refused.
fn vercel(places: &Places) -> Result<Found, LocalSigninFault> {
    let mut at: Vec<(PathBuf, &str)> = places.data.iter().map(|data| (data.clone(), "com.vercel.cli/auth.json")).collect();
    at.push((places.home.clone(), if places.macos { "Library/Application Support/com.vercel.cli/auth.json" } else { ".local/share/com.vercel.cli/auth.json" }));
    at.push((places.home.clone(), ".config/com.vercel.cli/auth.json"));
    for (base, rel) in at {
        match read_plain(places, &base, rel) {
            Ok(mut bytes) => {
                lasting_token(&bytes, "token")?;
                return Ok(Found::files(vec![("auth.json", std::mem::take(&mut *bytes))], None));
            }
            Err(LocalSigninFault::NotFound) => {}
            Err(fault) => return Err(fault),
        }
    }
    Err(LocalSigninFault::NotFound)
}

/// gcloud's active account alone, and a configuration written anew from
/// four of its settings. None where the person's own acts as someone else
/// or reads its credentials from elsewhere.
fn gcloud(places: &Places) -> Result<Found, LocalSigninFault> {
    // From the home itself, so a link at either folder is seen.
    let (base, at) = match &places.gcloud {
        Some(named) => (named.clone(), ""),
        None => (places.home.clone(), ".config/gcloud/"),
    };
    // gcloud makes its two settings files by the person's umask: `0664` where
    // each user has a group of their own. They hold no secret, and say which
    // account is taken and what narrows it: never one another person may
    // change.
    let settings_file = |rel: &str| text_of(read_as(&base, &format!("{at}{rel}"), Others::OwnGroupMayWrite, places.alone)?);
    let active = match settings_file("active_config") {
        Ok(name) => name.trim().to_owned(),
        Err(LocalSigninFault::NotFound) => "default".to_owned(),
        Err(fault) => return Err(fault),
    };
    if active.is_empty() || active.len() > 64 || !active.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Err(LocalSigninFault::NotFound);
    }
    let settings = ini(&settings_file(&format!("configurations/config_{active}"))?)?;
    let setting = |section: &str, key: &str| settings.iter().find(|kept| kept.name == section).and_then(|kept| kept.get(key)).map(str::to_owned);
    // `[DEFAULT]` stands in every section, whichever it was meant for.
    let elsewhere = settings.iter().any(|section| {
        section.settings.iter().any(|(key, value)| {
            !value.is_empty()
                && match section.name.as_str() {
                    "auth" => key != "disable_ssl_validation",
                    "api_endpoint_overrides" | "DEFAULT" => true,
                    "core" => key == "universe_domain" && value.as_str() != "googleapis.com",
                    _ => false,
                }
        })
    });
    let account = setting("core", "account").filter(|account| account.len() <= 256 && account.contains('@') && account.bytes().all(|b| b.is_ascii_alphanumeric() || b"@.+_-".contains(&b)));
    let (false, Some(account)) = (elsewhere, account) else { return Err(LocalSigninFault::NotFound) };
    let database = format!("{at}credentials.db");
    let mut found = Found::files(Vec::new(), local_signin_account(&account));
    let Some(scratch) = &places.scratch else {
        return Database::open(&base, &database, places.alone).map(|_| found);
    };
    let value = gcloud_credential(&base, &database, places.alone, scratch, &account)?;
    found.gcloud = Some((account.clone(), value));
    // A credential that names a file or a program to run is not one a copy
    // may carry.
    let kind = match found.gcloud.as_ref().map(|(_, value)| value) {
        Some(SqlValue::Text(text)) => serde_json::from_str::<Value>(text).ok().map(Kept),
        Some(SqlValue::Blob(bytes)) => serde_json::from_slice::<Value>(bytes).ok().map(Kept),
        _ => None,
    };
    if !matches!(kind.as_ref().and_then(|kept| kept.get("type")).and_then(Value::as_str), Some("authorized_user" | "service_account")) {
        return Err(LocalSigninFault::Unsupported);
    }
    let plain = |value: &String| !value.is_empty() && value.len() <= 128 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b));
    let mut config = format!("[core]\naccount = {account}\n");
    if let Some(project) = setting("core", "project").filter(plain) {
        config.push_str(&format!("project = {project}\n"));
    }
    let compute: Vec<String> = ["region", "zone"].iter().filter_map(|key| setting("compute", key).filter(plain).map(|value| format!("{key} = {value}\n"))).collect();
    if !compute.is_empty() {
        config.push_str(&format!("\n[compute]\n{}", compute.concat()));
    }
    found.files = vec![("active_config", b"default".to_vec()), ("configurations/config_default", config.into_bytes())];
    Ok(found)
}

fn flyctl(places: &Places) -> Result<Found, LocalSigninFault> {
    let text = read_text(places, &places.home, ".fly/config.yml")?;
    let mut lines = text.lines().skip_while(|line| !line.starts_with("access_token:"));
    let mut said = Zeroizing::new(String::with_capacity(text.len() + 1));
    said.push_str(lines.next().ok_or(LocalSigninFault::NotFound)?);
    // A long one is folded onto indented lines, each break a space.
    for more in lines.take_while(|line| line.starts_with(' ')) {
        said.push(' ');
        said.push_str(more.trim());
    }
    let token = match super::yaml_key_value(said.trim_end()) {
        Some((_, super::YamlValue::Scalar(token))) => Zeroizing::new(token),
        _ => return Err(LocalSigninFault::NotFound),
    };
    sealed("FLY_API_TOKEN", token.strip_prefix("FlyV1 ").unwrap_or(&token), &token, None)
}

/// An account's own token alone. One `railway login` gives now lasts an
/// hour, and the token that renews it ends the person's own sign-in once
/// two programs use it: neither is taken.
fn railway(places: &Places) -> Result<Found, LocalSigninFault> {
    let kept = json(&read_plain(places, &places.home, ".railway/config.json")?)?;
    let token = kept.pointer("/user/token").and_then(Value::as_str).unwrap_or_default();
    sealed("RAILWAY_API_TOKEN", token, token, None)
}

fn netlify(places: &Places) -> Result<Found, LocalSigninFault> {
    let (base, rel) = places.in_config("netlify/config.json");
    let kept = json(&read_plain(places, &base, &rel)?)?;
    let user = kept.get("userId").and_then(Value::as_str).and_then(|id| kept.get("users")?.get(id)).ok_or(LocalSigninFault::NotFound)?;
    let token = user.pointer("/auth/token").and_then(Value::as_str).unwrap_or_default();
    let account = ["email", "name"].iter().find_map(|key| user.get(*key).and_then(Value::as_str).and_then(local_signin_account));
    sealed("NETLIFY_AUTH_TOKEN", token, token, account)
}

fn heroku(places: &Places) -> Result<Found, LocalSigninFault> {
    let text = read_text(places, &places.home, ".netrc")?;
    let (login, token) = netrc(&text, "api.heroku.com").ok_or(LocalSigninFault::NotFound)?;
    let token = Zeroizing::new(token);
    sealed("HEROKU_API_KEY", &token, &token, login.as_deref().and_then(local_signin_account))
}

/// `pscale`'s own sign-in: a file on Linux; a Mac's is in the Keychain. It
/// looks under `HOME` alone, whatever `XDG_CONFIG_HOME` says.
fn planetscale(places: &Places) -> Result<Found, LocalSigninFault> {
    if places.macos {
        return Err(LocalSigninFault::NotFound);
    }
    let mut bytes = read_plain(places, &places.home, PLANETSCALE_TOKEN)?;
    planetscale_secrets(&bytes).ok_or(LocalSigninFault::NotFound)?.zeroize();
    Ok(Found::files(vec![(PLANETSCALE_IN_PROFILE, std::mem::take(&mut *bytes))], None))
}

/// What a `pscale` sign-in file keeps secret: its token, or a token and the
/// key it is bound to. None for a file that is neither.
fn planetscale_secrets(bytes: &[u8]) -> Option<Vec<String>> {
    // Whitespace or a byte-order mark before it is no part of either.
    let text = std::str::from_utf8(bytes).ok()?.trim_start_matches(|c: char| c == '\u{FEFF}' || c.is_whitespace()).trim_end();
    if !text.starts_with('{') {
        return token_ok(text).then(|| vec![text.to_owned()]);
    }
    let kept = Kept(serde_json::from_str(text).ok()?);
    let part = |key: &str| kept.get(key).and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_owned);
    let (token, key) = (part("access_token").filter(|token| token_ok(token))?, part("dpop_key")?);
    let mut secrets = pill_proto::integrations_exec::secret_parts(&key);
    secrets.extend([token, key]);
    Some(secrets)
}

/// The sign-in a run of `run`'s profile keeps in files of its own, in place
/// of the secrets its way in asks for: PlanetScale's, adopted, whose way in
/// asks for a service token. What to scrub from what it prints; none where
/// there is no such sign-in, a service token's ID would stand against it, or
/// another way in is asked for: its browser sign-in's own token, gone as it
/// is signed out, is never made up for by what the profile had before.
pub(super) fn in_place_of_secrets(run: &IntegrationRunSpec, dir: &Path) -> Option<Vec<String>> {
    let own = Some(run.integration_id.as_str()) == LocalSigninSource::PlanetscaleLocalConfig.integration_id() && pill_proto::integrations_exec::isolates_home();
    if !own || run.required_secret_envs != [PLANETSCALE_SERVICE_TOKEN] || LocalSigninSource::PlanetscaleLocalConfig.typed_envs().iter().any(|name| run.profile_env.contains_key(*name)) {
        return None;
    }
    planetscale_secrets(&read_as(dir, PLANETSCALE_IN_PROFILE, Others::MayNotWrite, PILLS_OWN).ok()?)
}

/// Dia on this Mac: there, and whether this person has opened it.
fn dia(places: &Places) -> Option<LocalSigninDetail> {
    let there = |path: PathBuf| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    if !places.macos || !(there(places.applications.join("Dia.app")) || there(places.home.join("Applications/Dia.app"))) {
        return None;
    }
    Some(if there(places.home.join("Library/Application Support/Dia")) { LocalSigninDetail::SetUp } else { LocalSigninDetail::Installed })
}

/// Whose tailnet this machine is on, by its own `tailscale status`: read,
/// and none of its peers with it. An error unless it is up and signed in.
async fn tailscale(runner: &Runner) -> Result<Option<String>, LocalSigninFault> {
    use tokio::io::AsyncReadExt;
    let program = match runner.find("tailscale") {
        Ok(Some(program)) => program,
        Ok(None) => return Err(LocalSigninFault::NotInstalled),
        Err(_) => return Err(LocalSigninFault::Unsupported),
    };
    let mut command = tokio::process::Command::new(program);
    command.args(["status", "--json", "--peers=false"]).env_clear().env("PATH", &runner.path).env("HOME", crate::harness_tools::real_home()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true);
    // Windows' own, as a run of it inherits: where the system is.
    if cfg!(windows) {
        command.envs(pill_proto::integrations_exec::WINDOWS_PASSTHROUGH_ENV.iter().filter_map(|name| std::env::var_os(name).map(|value| (name, value))));
    }
    if let Some(root) = runner.data.ancestors().last() {
        command.current_dir(root);
    }
    let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|_| LocalSigninFault::Unreachable)?;
    let stdout = child.stdout.take().ok_or(LocalSigninFault::Unreachable)?;
    let mut said = Vec::new();
    // Read to its end first: it exits by itself once it has printed.
    let done = tokio::time::timeout(STATUS_WAIT, async {
        stdout.take(STATUS_MOST + 1).read_to_end(&mut said).await?;
        if said.len() as u64 > STATUS_MOST {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        child.wait().await
    })
    .await;
    if !matches!(done, Ok(Ok(status)) if status.success()) {
        return Err(LocalSigninFault::Unreachable);
    }
    tailnet(&said)
}

fn tailnet(said: &[u8]) -> Result<Option<String>, LocalSigninFault> {
    let status = json(said)?;
    if status.get("BackendState").and_then(Value::as_str) != Some("Running") {
        return Err(LocalSigninFault::NotFound);
    }
    Ok(["/CurrentTailnet/Name", "/Self/HostName"].iter().find_map(|at| status.pointer(at).and_then(Value::as_str).and_then(local_signin_account)))
}

// ------------------------------------------------------- reading a format

/// One sealed token, `whole` as its CLI takes it and `token` held to a
/// token's shape.
fn sealed(env: &'static str, token: &str, whole: &str, account: Option<String>) -> Result<Found, LocalSigninFault> {
    if !token_ok(token) {
        return Err(LocalSigninFault::NotFound);
    }
    Ok(Found::secrets(vec![(env, whole.to_owned())], account))
}

fn token_ok(token: &str) -> bool {
    (16..=TOKEN_MOST).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_graphic())
}

fn json(bytes: &[u8]) -> Result<Kept, LocalSigninFault> {
    serde_json::from_slice::<Value>(bytes).ok().map(Kept).filter(|kept| kept.is_object()).ok_or(LocalSigninFault::NotFound)
}

/// A file whose `key` is a token, and which holds none that renews it: where
/// a service replaces that one as it is used, two programs with one copy
/// each sign the other out. However it is spelled, and whatever it is.
fn lasting_token(bytes: &[u8], key: &str) -> Result<(), LocalSigninFault> {
    let kept = json(bytes)?;
    let renewed = kept.as_object().is_some_and(|all| all.iter().any(|(name, value)| name.to_ascii_lowercase().replace(['_', '-'], "") == "refreshtoken" && !value.is_null() && value.as_str() != Some("")));
    (!renewed && kept.get(key).and_then(Value::as_str).is_some_and(token_ok)).then_some(()).ok_or(LocalSigninFault::NotFound)
}

/// One section of an INI file, its keys in lower case.
struct Section {
    name: String,
    settings: Vec<(String, Zeroizing<String>)>,
}

impl Section {
    /// A setting that is there and not empty.
    fn get(&self, key: &str) -> Option<&str> {
        self.settings.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str()).filter(|value| !value.is_empty())
    }
}

/// An INI file as Python's `configparser` reads it, which is what the AWS
/// CLI and gcloud read theirs with: a `[section]`'s name ends at its `]`
/// whatever follows, `=` and `:` both part a key from its value, and a line
/// indented deeper than the setting above it is more of that one's value,
/// while any other is a setting of its own, indented or not.
///
/// Refused whole where that parser refuses it (a line that is neither, one
/// before any section, a section or a key twice), or where its versions
/// differ (a name with more than one `]`): a file half understood could hide
/// what narrows a sign-in.
fn ini(text: &str) -> Result<Vec<Section>, LocalSigninFault> {
    const IN_DOUBT: LocalSigninFault = LocalSigninFault::Unreadable;
    // A return alone ends a line there, and no other control character is
    // one a person writes.
    let returns = text.matches('\r').count() != text.matches("\r\n").count();
    if returns || text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err(IN_DOUBT);
    }
    let mut sections: Vec<Section> = Vec::new();
    // How far the setting that may go on is indented.
    let mut open: Option<usize> = None;
    for line in text.lines() {
        let said = line.trim();
        if said.is_empty() || said.starts_with(['#', ';']) {
            continue;
        }
        let indent = line.chars().take_while(|c| c.is_whitespace()).count();
        if open.is_some_and(|above| indent > above) {
            let more = sections.last_mut().and_then(|section| section.settings.last_mut()).ok_or(IN_DOUBT)?;
            more.1 = Zeroizing::new(format!("{}\n{said}", *more.1));
        } else if let Some(rest) = said.strip_prefix('[') {
            let end = rest.find(']').filter(|end| *end > 0 && rest.rfind(']') == Some(*end)).ok_or(IN_DOUBT)?;
            let name = &rest[..end];
            if name.trim() != name || sections.iter().any(|section| section.name == name) {
                return Err(IN_DOUBT);
            }
            sections.push(Section { name: name.to_owned(), settings: Vec::new() });
            open = None;
        } else {
            let (key, value) = said.split_once(['=', ':']).ok_or(IN_DOUBT)?;
            let key = key.trim_end().to_lowercase();
            let section = sections.last_mut().ok_or(IN_DOUBT)?;
            if key.is_empty() || section.settings.iter().any(|(known, _)| *known == key) {
                return Err(IN_DOUBT);
            }
            section.settings.push((key, Zeroizing::new(value.trim_start().to_owned())));
            open = Some(indent);
        }
    }
    Ok(sections)
}

/// The login and password a `.netrc` keeps for `machine`, the first there.
/// A macro's lines (`macdef`, to the next blank one) are no entry.
fn netrc(text: &str, machine: &str) -> Option<(Option<String>, String)> {
    let mut words = Vec::new();
    let mut in_macro = false;
    for line in text.lines() {
        if in_macro {
            in_macro = !line.trim().is_empty();
            continue;
        }
        for word in line.split_whitespace() {
            if word.starts_with('#') {
                break;
            }
            if word == "macdef" {
                in_macro = true;
                break;
            }
            words.push(word);
        }
    }
    let mut words = words.into_iter();
    let (mut here, mut login, mut password) = (false, None, None);
    while let Some(word) = words.next() {
        match word {
            "machine" | "default" => {
                if here {
                    break;
                }
                here = word == "machine" && words.next() == Some(machine);
            }
            "login" | "password" | "account" => {
                let value = words.next()?;
                match word {
                    "login" if here => login = Some(value.to_owned()),
                    "password" if here => password = Some(value.to_owned()),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Some((login, password?))
}

// --------------------------------------------------------- reading a file

/// Whether a file that is read may be its group's to write. Nobody but this
/// user ever may change it.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(unix), allow(dead_code))]
enum Others {
    /// No: every file with a secret in it.
    MayNotWrite,
    /// Only where that is still this user alone: the group is theirs, or a
    /// folder on the way lets nobody else through.
    OwnGroupMayWrite,
}

/// How a file is known to be this user's alone to write, past what its mode
/// says: by this machine ([`own_group`], [`no_lists`]), or by a test.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(unix), allow(dead_code))]
struct Alone {
    /// Whether a group is this user's, with nobody else in it.
    own_group: fn(u32) -> bool,
    /// Whether no access list lets anyone into a file, or a folder, past its
    /// mode.
    no_lists: fn(&std::fs::File) -> bool,
}

/// For what is in a profile's own folder, which Pill made `0700` among its
/// other secrets and wrote itself: its lists are not asked after, so a
/// profile works wherever Pill's data can be kept.
const PILLS_OWN: Alone = Alone { own_group: |_| false, no_lists: |_| true };

/// Whether the group `gid` is this user's alone, as Linux makes one for each
/// user: their first group, by their own name, with nobody else in it. Any
/// doubt is a no.
#[cfg(unix)]
fn own_group(gid: u32) -> bool {
    // SAFETY: getuid takes nothing and cannot fail.
    let Some((user, first)) = user_of(unsafe { libc::getuid() }) else { return false };
    let Some((group, members)) = group_of(gid) else { return false };
    // Another account may have it as its first, which its members leave out.
    let Ok(accounts) = std::fs::read("/etc/passwd") else { return false };
    first == gid && of_one(&user, gid, &group, &members, &String::from_utf8_lossy(&accounts))
}

#[cfg(not(unix))]
fn own_group(_gid: u32) -> bool {
    false
}

/// [`own_group`] of what the system says: the group's name and members, and
/// the accounts of `/etc/passwd`.
#[cfg(unix)]
fn of_one(user: &str, gid: u32, group: &str, members: &[String], accounts: &str) -> bool {
    let another = accounts.lines().any(|line| {
        let mut fields = line.split(':');
        fields.next() != Some(user) && fields.nth(2).and_then(|first| first.parse().ok()) == Some(gid)
    });
    group == user && members.iter().all(|member| member == user) && !another
}

/// Asks the system with a buffer it may find too small: `ask` answers its
/// code, and what was found.
#[cfg(unix)]
fn system_entry<T>(mut ask: impl FnMut(&mut [libc::c_char]) -> (libc::c_int, Option<T>)) -> Option<T> {
    let mut size = 1024usize;
    while size <= 1 << 20 {
        match ask(&mut vec![0; size]) {
            (libc::ERANGE, _) => size *= 2,
            (0, found) => return found,
            _ => return None,
        }
    }
    None
}

/// A user's name and first group.
#[cfg(unix)]
fn user_of(uid: u32) -> Option<(String, u32)> {
    system_entry(|buffer| {
        // SAFETY: an all-zero passwd is valid (null pointers, zero ids).
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: every pointer is to a live local, the buffer's length its own.
        let code = unsafe { libc::getpwuid_r(uid, &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut found) };
        if code != 0 || found.is_null() || entry.pw_name.is_null() {
            return (code, None);
        }
        // SAFETY: pw_name points into `buffer`, a NUL-ended string, alive here.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.pw_name) }.to_str().ok().map(str::to_owned);
        (0, name.map(|name| (name, entry.pw_gid)))
    })
}

/// A group's name and the members it lists.
#[cfg(unix)]
fn group_of(gid: u32) -> Option<(String, Vec<String>)> {
    system_entry(|buffer| {
        // SAFETY: an all-zero group is valid (null pointers, a zero id).
        let mut entry: libc::group = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::group = std::ptr::null_mut();
        // SAFETY: every pointer is to a live local, the buffer's length its own.
        let code = unsafe { libc::getgrgid_r(gid, &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut found) };
        if code != 0 || found.is_null() || entry.gr_name.is_null() || entry.gr_mem.is_null() {
            return (code, None);
        }
        let mut members = Vec::new();
        let mut at = entry.gr_mem;
        // SAFETY: gr_mem is a list of NUL-ended strings in `buffer`, ended by
        // a null pointer; read one at a time and never past that.
        unsafe {
            loop {
                let member: *mut libc::c_char = std::ptr::read_unaligned(at);
                if member.is_null() {
                    break;
                }
                members.push(std::ffi::CStr::from_ptr(member).to_string_lossy().into_owned());
                at = at.add(1);
            }
            (0, std::ffi::CStr::from_ptr(entry.gr_name).to_str().ok().map(|name| (name.to_owned(), members)))
        }
    })
}

/// Whether the mode of a file, or of a folder, is all that says who gets in:
/// it has no access list, neither its own nor (a folder's) one for what is
/// made in it. Any doubt is a no.
///
/// Only [`libc::ENODATA`], "there is none", is a yes. `EOPNOTSUPP` is not: it
/// says these lists are not kept there, and so too says a file system that
/// keeps others, which the mode need not show (NFSv4's, SMB's, some FUSE's).
/// ext4, XFS, Btrfs and tmpfs answer `ENODATA` as they are mounted by
/// default; from a home on one that does not, no sign-in is taken.
#[cfg(target_os = "linux")]
fn no_lists(file: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;
    [c"system.posix_acl_access", c"system.posix_acl_default"].into_iter().all(|list| {
        // SAFETY: fgetxattr of a descriptor held here, with a NUL-ended name
        // and no buffer: it answers the value's length alone.
        let size = unsafe { libc::fgetxattr(file.as_raw_fd(), list.as_ptr(), std::ptr::null_mut(), 0) };
        size < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ENODATA)
    })
}

/// Whether no access list lets anyone into a file, or a folder, past its
/// mode, which shows nothing of a Mac's lists. Any doubt is a no.
///
/// Without a list only [`libc::ENOENT`], "there is none", is a yes, and only
/// on a volume that keeps them: macOS says the same of one that does not (some
/// network homes), which may hold others to rules of its own. With one, each
/// entry must deny: macOS itself puts `everyone deny delete` on a home and the
/// folders in it, and that lets nobody in.
#[cfg(target_os = "macos")]
fn no_lists(file: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;
    let errno = || std::io::Error::last_os_error().raw_os_error();
    // SAFETY: acl_get_fd_np of a descriptor held here; what it gives is this
    // function's to free, which `List` does once.
    let list = List(unsafe { mac_acl::acl_get_fd_np(file.as_raw_fd(), mac_acl::ACL_TYPE_EXTENDED) });
    if list.0.is_null() {
        // SAFETY: fpathconf of a descriptor held here takes no pointer.
        return errno() == Some(libc::ENOENT) && unsafe { libc::fpathconf(file.as_raw_fd(), libc::_PC_EXTENDED_SECURITY_NP) } > 0;
    }
    let mut which = mac_acl::ACL_FIRST_ENTRY;
    loop {
        let mut entry: mac_acl::Entry = std::ptr::null_mut();
        // SAFETY: a list held by `list`, and a live local for the entry.
        // Unlike other systems', a Mac's answers 0 for an entry, and -1 with
        // `EINVAL` past the last one.
        if unsafe { mac_acl::acl_get_entry(list.0, which, &mut entry) } != 0 {
            return errno() == Some(libc::EINVAL);
        }
        let mut tag: mac_acl::Tag = 0;
        // SAFETY: `entry` points into the list `list` holds, just given for
        // it, and `tag` is a live local.
        if unsafe { mac_acl::acl_get_tag_type(entry, &mut tag) } != 0 || tag != mac_acl::ACL_EXTENDED_DENY {
            return false;
        }
        which = mac_acl::ACL_NEXT_ENTRY;
    }
}

/// An access list macOS gave, freed as it is let go.
#[cfg(target_os = "macos")]
struct List(mac_acl::Acl);

#[cfg(target_os = "macos")]
impl Drop for List {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: given by acl_get_fd_np, and freed here alone.
            unsafe { mac_acl::acl_free(self.0) };
        }
    }
}

/// `<sys/acl.h>`, which the `libc` crate leaves out: part of libSystem, that
/// every program on a Mac is linked with.
#[cfg(target_os = "macos")]
mod mac_acl {
    use libc::{c_int, c_uint, c_void};

    /// `acl_t` and `acl_entry_t`: each a pointer to what only it knows.
    pub(super) type Acl = *mut c_void;
    pub(super) type Entry = *mut c_void;
    /// `acl_tag_t`.
    pub(super) type Tag = c_uint;

    pub(super) const ACL_TYPE_EXTENDED: c_uint = 0x100;
    pub(super) const ACL_FIRST_ENTRY: c_int = 0;
    pub(super) const ACL_NEXT_ENTRY: c_int = -1;
    pub(super) const ACL_EXTENDED_DENY: Tag = 2;

    unsafe extern "C" {
        pub(super) fn acl_get_fd_np(fd: c_int, kind: c_uint) -> Acl;
        pub(super) fn acl_get_entry(acl: Acl, which: c_int, entry: *mut Entry) -> c_int;
        pub(super) fn acl_get_tag_type(entry: Entry, tag: *mut Tag) -> c_int;
        pub(super) fn acl_free(of: *mut c_void) -> c_int;
    }
}

/// Never known elsewhere, so nothing is taken there.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn no_lists(_file: &std::fs::File) -> bool {
    false
}

fn read_text(places: &Places, base: &Path, rel: &str) -> Result<Zeroizing<String>, LocalSigninFault> {
    text_of(read_plain(places, base, rel)?)
}

fn text_of(bytes: Zeroizing<Vec<u8>>) -> Result<Zeroizing<String>, LocalSigninFault> {
    std::str::from_utf8(&bytes).map(|text| Zeroizing::new(text.to_owned())).map_err(|_| LocalSigninFault::Unreadable)
}

/// `rel` under `base`, whole ([`open_plain`]).
fn read_plain(places: &Places, base: &Path, rel: &str) -> Result<Zeroizing<Vec<u8>>, LocalSigninFault> {
    read_as(base, rel, Others::MayNotWrite, places.alone)
}

fn read_as(base: &Path, rel: &str, others: Others, alone: Alone) -> Result<Zeroizing<Vec<u8>>, LocalSigninFault> {
    whole(&open_plain(base, rel, FILE_MOST, others, alone)?, FILE_MOST)
}

/// All of an open file, wiped as it is let go.
fn whole(mut file: &std::fs::File, most: u64) -> Result<Zeroizing<Vec<u8>>, LocalSigninFault> {
    use std::io::Read;
    // Room for it all at once: a buffer that grows leaves its earlier selves
    // behind, unwiped.
    let room = file.metadata().map_err(|err| fault_of_io(&err))?.len().min(most) + 1;
    let mut bytes = Zeroizing::new(Vec::with_capacity(usize::try_from(room).map_err(|_| LocalSigninFault::Unreadable)?));
    file.by_ref().take(most + 1).read_to_end(&mut bytes).map_err(|err| fault_of_io(&err))?;
    if bytes.len() as u64 > most {
        return Err(LocalSigninFault::Unreadable);
    }
    Ok(bytes)
}

fn fault_of_io(err: &std::io::Error) -> LocalSigninFault {
    match err.kind() {
        std::io::ErrorKind::NotFound => LocalSigninFault::NotFound,
        _ => LocalSigninFault::Unreadable,
    }
}

/// Opens `rel` under `base`, each folder in it held as it is walked and
/// none followed where it is a link; never waits on a FIFO. What was opened
/// must be a plain file with one name, this user's, that nobody else may
/// write ([`Others`]), of at most `most` bytes.
///
/// Its mode says so only where no access list says more: one on the file, or
/// one that cannot be ruled out, refuses it, unless a folder on the way lets
/// nobody else through, by its own mode and with no such list either.
#[cfg(unix)]
fn open_plain(base: &Path, rel: &str, most: u64, others: Others, alone: Alone) -> Result<std::fs::File, LocalSigninFault> {
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let mut at = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC).open(base).map_err(|err| fault_of_io(&err))?;
    // SAFETY: getuid takes nothing and cannot fail.
    let me = unsafe { libc::getuid() };
    // A folder's mode shuts others out only where no list lets them in.
    let shut = |dir: &std::fs::File| dir.metadata().is_ok_and(|meta| meta.uid() == me && meta.mode() & 0o077 == 0) && (alone.no_lists)(dir);
    // Whether a folder on the way lets nobody else through.
    let mut private = shut(&at);
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        if part.is_empty() || part == "." || part == ".." {
            return Err(LocalSigninFault::Unreadable);
        }
        let name = std::ffi::CString::new(part).map_err(|_| LocalSigninFault::Unreadable)?;
        let kind = if parts.peek().is_some() { libc::O_DIRECTORY } else { libc::O_NONBLOCK };
        // SAFETY: openat relative to a descriptor `at` holds, with a
        // NUL-terminated name.
        let fd = unsafe { libc::openat(at.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | kind) };
        if fd < 0 {
            return Err(fault_of_io(&std::io::Error::last_os_error()));
        }
        // SAFETY: the descriptor was just opened here and is owned by the File.
        at = unsafe { std::fs::File::from_raw_fd(fd) };
        private |= parts.peek().is_some() && shut(&at);
    }
    let meta = at.metadata().map_err(|err| fault_of_io(&err))?;
    let unlisted = (alone.no_lists)(&at);
    let group_may = others == Others::OwnGroupMayWrite && unlisted && (private || (alone.own_group)(meta.gid()));
    let writable = if group_may { 0o002 } else { 0o022 };
    if !meta.is_file() || meta.nlink() != 1 || meta.uid() != me || meta.mode() & writable != 0 || meta.len() > most || !(private || unlisted) {
        return Err(LocalSigninFault::Unreadable);
    }
    Ok(at)
}

/// No built-in here runs on Windows: nothing is looked for there.
#[cfg(not(unix))]
fn open_plain(_base: &Path, _rel: &str, _most: u64, _others: Others, _alone: Alone) -> Result<std::fs::File, LocalSigninFault> {
    Err(LocalSigninFault::NotFound)
}

// ----------------------------------------------------- gcloud's database

/// A database and what SQLite keeps beside it, each held open as it was
/// found ([`open_plain`]): what is read is what was held to the rules above,
/// whatever is at those names by then.
struct Database {
    /// By what follows the database's own name: nothing, for itself.
    files: Vec<(&'static str, std::fs::File)>,
}

impl Database {
    fn open(base: &Path, rel: &str, alone: Alone) -> Result<Database, LocalSigninFault> {
        let mut files = Vec::new();
        for suffix in ["", "-wal", "-shm", "-journal"] {
            match open_plain(base, &format!("{rel}{suffix}"), DATABASE_MOST, Others::MayNotWrite, alone) {
                Ok(file) => files.push((suffix, file)),
                Err(LocalSigninFault::NotFound) if !suffix.is_empty() => {}
                Err(fault) => return Err(fault),
            }
        }
        Ok(Database { files })
    }

    /// Copies it into `dir`, `0600`, from the files held open. Not its
    /// shared memory, which SQLite makes anew from the log beside it.
    fn copy_into(&self, dir: &Path) -> Result<(), LocalSigninFault> {
        for (suffix, file) in self.files.iter().filter(|(suffix, _)| *suffix != "-shm") {
            super::seed_one(dir, &format!("credentials.db{suffix}"), &whole(file, DATABASE_MOST)?, true).map_err(|_| LocalSigninFault::Unreadable)?;
        }
        Ok(())
    }

    /// What tells each file from another, and from itself written to since.
    fn stamps(&self) -> Option<Vec<(&'static str, Stamp)>> {
        self.files.iter().filter(|(suffix, _)| *suffix != "-shm").map(|(suffix, file)| stamp(file).map(|stamp| (*suffix, stamp))).collect()
    }
}

/// A file's device and number, its length, and when it was last written and
/// changed.
type Stamp = (u64, u64, u64, i64, i64, i64, i64);

#[cfg(unix)]
fn stamp(file: &std::fs::File) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata().ok()?;
    Some((meta.dev(), meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec()))
}

#[cfg(not(unix))]
fn stamp(_file: &std::fs::File) -> Option<Stamp> {
    None
}

/// A folder of the node's own for one read, gone with what is in it. One a
/// crash leaves is removed at the next start ([`sweep`]).
struct Scratch(PathBuf);

impl Scratch {
    fn make(adopting: &Path) -> Result<Scratch, String> {
        private_dirs(adopting)?;
        let dir = adopting.join(format!("{READING}{}", uuid::Uuid::new_v4().simple()));
        super::private_dir_make(&dir)?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_dir_all(&self.0) {
            tracing::warn!("a sign-in's database that was read could not be removed: tried again at the next start: {err}");
        }
    }
}

/// `account`'s credential in gcloud's database at `rel` under `base`.
fn gcloud_credential(base: &Path, rel: &str, alone: Alone, adopting: &Path, account: &str) -> Result<SqlValue, LocalSigninFault> {
    from_copy(base, rel, alone, adopting, |database| credential_in(database, account))
}

/// Every account in gcloud's database at `rel` under `base`: names alone, and
/// no credential is asked for.
fn gcloud_accounts(base: &Path, rel: &str, alone: Alone, adopting: &Path) -> Result<Vec<String>, LocalSigninFault> {
    from_copy(base, rel, alone, adopting, |database| {
        let conn = read_only(database)?;
        let mut accounts = conn.prepare("SELECT account_id FROM credentials").map_err(|_| LocalSigninFault::Unreadable)?;
        let accounts = accounts.query_map([], |row| row.get(0)).and_then(Iterator::collect);
        accounts.map_err(|_| LocalSigninFault::Unreadable)
    })
}

/// What `read` makes of gcloud's database at `rel` under `base`: given a copy
/// of the very files that were checked, taken again where gcloud wrote to them
/// meanwhile.
fn from_copy<T>(base: &Path, rel: &str, alone: Alone, adopting: &Path, read: impl Fn(&Path) -> Result<T, LocalSigninFault>) -> Result<T, LocalSigninFault> {
    for _ in 0..DATABASE_TRIES {
        let source = Database::open(base, rel, alone)?;
        let before = source.stamps();
        let scratch = Scratch::make(adopting).map_err(|_| LocalSigninFault::Unreadable)?;
        source.copy_into(&scratch.0)?;
        // The same files still, under the same names, none of them written
        // to: a copy of one moment.
        if before.is_some() && before == source.stamps() && before == Database::open(base, rel, alone)?.stamps() {
            return read(&scratch.0.join("credentials.db"));
        }
    }
    Err(LocalSigninFault::Unreadable)
}

/// A copy opened to be read. A write gcloud left half done is refused, not
/// mended.
fn read_only(database: &Path) -> Result<rusqlite::Connection, LocalSigninFault> {
    use rusqlite::OpenFlags;
    let database = std::fs::canonicalize(database).map_err(|_| LocalSigninFault::Unreadable)?;
    rusqlite::Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW).map_err(|_| LocalSigninFault::Unreadable)
}

/// One account's credential, never longer than a credential file may be.
fn credential_in(database: &Path, account: &str) -> Result<SqlValue, LocalSigninFault> {
    let conn = read_only(database)?;
    let kept = conn.query_row("SELECT value FROM credentials WHERE account_id = ?1", [account], |row| {
        // Measured where SQLite holds it, before any of it is copied out.
        Ok(match row.get_ref(0)? {
            ValueRef::Text(bytes) | ValueRef::Blob(bytes) if bytes.len() as u64 > FILE_MOST => None,
            ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok().map(|text| SqlValue::Text(text.to_owned())),
            ValueRef::Blob(bytes) => Some(SqlValue::Blob(bytes.to_vec())),
            _ => Some(SqlValue::Null),
        })
    });
    match kept {
        Ok(Some(value)) => Ok(value),
        Err(rusqlite::Error::QueryReturnedNoRows) => Err(LocalSigninFault::NotFound),
        Ok(None) | Err(_) => Err(LocalSigninFault::Unreadable),
    }
}

// ------------------------------------------------------- the staged copy

/// Where adoptions under way are kept on the node at `data`.
fn adopting(data: &Path) -> PathBuf {
    data.join(DIR).join(SECRETS).join(ADOPTING)
}

/// Makes that folder and those it is in, each `0700` and never a link.
fn private_dirs(adopting: &Path) -> Result<(), String> {
    let secrets = adopting.parent().ok_or("no secrets folder")?;
    for dir in [secrets.parent().ok_or("no integrations folder")?, secrets, adopting] {
        super::private_dir(dir)?;
    }
    Ok(())
}

/// What an adoption has on this machine, written before it is there, so a
/// crash at any moment is put right at the next start ([`sweep`]): its copy
/// removed, and a profile it was half moved into put back as it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    integration: String,
    /// The slug the copy is kept and checked under. Only this says that a
    /// profile is a copy: a person may name one of their own the same way.
    copy: String,
    /// From when the profile's own files are touched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    swap: Option<Swap>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Swap {
    profile: String,
    /// Whether the profile had a folder, and secrets, before.
    had_folder: bool,
    had_secrets: bool,
    /// Nothing is left to put back: the whole of it is in place, or the
    /// profile is as it was. What was before may go.
    done: bool,
}

/// How far a swap has got, for a test to stop it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
enum Step {
    SecretsSaved,
    Recorded,
    FolderSetAside,
    CopyMovedIn,
    SecretsWritten,
    Done,
}

impl Record {
    /// Whether it is of this profile: one it was put in the place of.
    fn is_of(&self, integration: &str, profile: &str) -> bool {
        self.integration == integration && self.swap.as_ref().is_some_and(|swap| swap.profile == profile)
    }

    /// Whether the profile may be left between the two ([`put_back`]).
    fn is_open(&self) -> bool {
        self.swap.as_ref().is_some_and(|swap| !swap.done)
    }

    fn read(at: &Path) -> Result<Option<Record>, String> {
        match std::fs::read(at.join(RECORD)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| "an adoption's record does not read".to_owned()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    /// On the disk, whole, before this returns.
    fn write(&self, at: &Path) -> Result<(), String> {
        super::seed_one(at, RECORD, &serde_json::to_vec(self).map_err(|err| err.to_string())?, true)?;
        flush(at);
        Ok(())
    }
}

/// A folder's own entries (what was renamed in or out of it) put on the disk.
fn flush(dir: &Path) {
    #[cfg(unix)]
    if let Err(err) = std::fs::File::open(dir).and_then(|dir| dir.sync_all()) {
        tracing::debug!("a folder's entries were not flushed: {err}");
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// [`flush`] of the folder `path` is in.
fn flush_beside(path: &Path) {
    if let Some(dir) = path.parent() {
        flush(dir);
    }
}

/// Puts a profile back as it was before the swap `record` tells of, however
/// far that got; done again, it changes nothing more.
fn put_back(runner: &Runner, at: &Path, record: &Record) -> Result<(), String> {
    let Some(swap) = record.swap.as_ref().filter(|swap| !swap.done) else { return Ok(()) };
    let live = runner.profile_dir(&record.integration, &swap.profile)?;
    let copy = runner.profile_dir(&record.integration, &record.copy)?;
    let file = runner.secrets_file(&record.integration, &swap.profile)?;
    let (before, after) = (at.join(BEFORE), at.join(AFTER));
    let there = super::private_dir_there;
    let moved = |from: &Path, to: &Path| std::fs::rename(from, to).map_err(|err| format!("a profile's folder could not be put back: {err}"));
    // The copy is in the profile's place once what was there is set aside,
    // or, where nothing was, once it is no longer in its own.
    let copied = if swap.had_folder { there(&before)? } else { !there(&copy)? };
    if copied && there(&live)? {
        if there(&after)? {
            super::remove_opened(&after, &runner.data.join(DIR), &mut None).map_err(|err| err.to_string())?;
        }
        moved(&live, &after)?;
    }
    if swap.had_folder && there(&before)? {
        // The tool's folder may be gone with the profiles in it
        // ([`super::clear_profiles`]).
        let tools = live.parent().ok_or("no profiles folder")?;
        for dir in tools.parent().into_iter().chain([tools]) {
            super::private_dir(dir)?;
        }
        moved(&before, &live)?;
    }
    flush(at);
    flush_beside(&live);
    if swap.had_secrets {
        let kept = Secrets(super::read_secrets(&at.join(BEFORE_SECRETS))?);
        if kept.0.is_empty() {
            return Err("the profile's secrets from before are not there".into());
        }
        // Never changed, they are never written: a full disk, which may be
        // why the copy was not kept, is no reason then not to finish.
        if super::read_secrets(&file).map(Secrets).ok().is_none_or(|now| now.0 != kept.0) {
            runner.write_secrets(&file, &kept.0)?;
        }
    } else {
        runner.write_secrets(&file, &BTreeMap::new())?;
    }
    flush_beside(&file);
    Ok(())
}

/// The mark in an adoption's folder that a profile is never put back from it.
fn over_mark(integration: &str, profile: &str) -> String {
    format!("{OVER}@{integration}@{profile}")
}

/// Says on the disk that nothing an adoption keeps of `profile` is ever put
/// back, whatever becomes of its record: beside the record and not in it, so
/// it holds for one that cannot be read now and can later. Where not even
/// that can be written the record goes, without which nothing is put back.
fn bar(at: &Path, integration: &str, profile: &str) -> Result<(), String> {
    let marked = super::seed_one(at, &over_mark(integration, profile), b"", true).or_else(|_| std::fs::remove_file(at.join(RECORD)).map_err(|err| err.to_string()));
    flush(at);
    marked
}

/// Whether [`bar`] was said of it. Not known is an error, never a no.
fn is_barred(at: &Path, integration: &str, profile: &str) -> Result<bool, String> {
    match std::fs::symlink_metadata(at.join(over_mark(integration, profile))) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.to_string()),
    }
}

/// [`put_back`], unless that is barred ([`bar`]), then its record says there
/// is nothing left to put back. Only after that is anything cleared: one
/// read again later, with the cleaning cut short, would undo what the person
/// has done with the profile since.
fn restore(runner: &Runner, at: &Path, record: &mut Record) -> Result<(), String> {
    if let Some(swap) = record.swap.as_ref().filter(|swap| !swap.done) {
        if !is_barred(at, &record.integration, &swap.profile)? {
            put_back(runner, at, record)?;
        }
        let settled = Record { swap: Some(Swap { done: true, ..swap.clone() }), ..record.clone() };
        // A disk with no room for that has room for the record to go.
        settled.write(at).or_else(|_| std::fs::remove_file(at.join(RECORD)).map(|()| flush(at)).map_err(|err| err.to_string()))?;
        *record = settled;
    }
    Ok(())
}

/// Removes an adoption's copy, then its folder: the record last of all. What it
/// keeps was a live profile's, so a folder a run shut this user out of goes too
/// ([`super::remove_opened`]).
fn clear(runner: &Runner, at: &Path, record: Option<&Record>) -> Result<(), String> {
    if let Some(record) = record {
        runner.profile_wipe_whole(&record.integration, &record.copy)?;
    }
    for left in [BEFORE, AFTER] {
        let left = at.join(left);
        if super::private_dir_there(&left)? {
            super::remove_opened(&left, &runner.data.join(DIR), &mut None).map_err(|err| err.to_string())?;
        }
    }
    let gone = |path: PathBuf| match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
        _ => Ok(()),
    };
    gone(at.join(BEFORE_SECRETS))?;
    gone(at.join(RECORD))?;
    std::fs::remove_dir_all(at).map_err(|err| err.to_string())
}

/// Each adoption's folder under `data`, by name: none only where there is no
/// folder of them at all. One that cannot be listed whole is an error, for
/// what it leaves out may be a profile a later start would put back.
fn under_way(data: &Path) -> Result<Vec<PathBuf>, String> {
    let adopting = adopting(data);
    let gone = |err: &std::io::Error| err.kind() == std::io::ErrorKind::NotFound;
    let unlisted = |err: std::io::Error| format!("what earlier sign-ins left on this machine could not be listed: {err}");
    match std::fs::read_dir(&adopting) {
        Ok(entries) => entries.map(|entry| entry.map(|entry| entry.path()).map_err(unlisted)).collect(),
        // Not a link to a folder that is away, which reads the same.
        Err(err) if gone(&err) && std::fs::symlink_metadata(&adopting).is_err_and(|err| gone(&err)) => Ok(Vec::new()),
        Err(err) => Err(unlisted(err)),
    }
}

/// Those of [`under_way`] that are adoptions, not a read's scratch folder.
fn adoptions(data: &Path) -> Result<Vec<PathBuf>, String> {
    Ok(under_way(data)?.into_iter().filter(|at| !is_scratch(at)).collect())
}

/// Whether an adoption cut short may still put a profile of `integration` back as
/// it was before ([`put_back`]): one whose record is open and not barred
/// ([`bar`]). Not known is an error, never a no: where they cannot be listed, a
/// record does not read, or a profile is kept with no record of whose it is.
pub(super) fn has_open_adoption(data: &Path, integration: &str) -> Result<bool, String> {
    if !adoptable(integration) {
        return Ok(false);
    }
    let mut open = false;
    for at in adoptions(data)? {
        match Record::read(&at)? {
            Some(Record { integration: of, swap: Some(swap), .. }) if of == integration && !swap.done => open |= !is_barred(&at, integration, &swap.profile)?,
            Some(_) => {}
            None if super::private_dir_there(&at.join(BEFORE))? => return Err("an adoption's folder holds a profile and has no record".into()),
            None => {}
        }
    }
    Ok(open)
}

/// Whether a sign-in found on a machine is ever adopted for it: nothing
/// [`under_way`] is any other integration's ([`adopt_from`]).
pub(super) fn adoptable(integration: &str) -> bool {
    LocalSigninSource::of_integration(integration).is_some_and(LocalSigninSource::adopts)
}

fn is_scratch(at: &Path) -> bool {
    at.file_name().is_some_and(|name| name.to_string_lossy().starts_with(READING))
}

/// What [`sweep`] did with an adoption's folder.
enum Swept {
    Righted,
    /// Kept as it was, and so put right by no later start ([`set_aside`]).
    SetAside(PathBuf),
}

/// Puts right what adoptions a crash cut short left behind, before any run:
/// how many. One that cannot be is kept, with its record, for the next start;
/// but for one no start can ([`put_right`]), moved out of the way: while it is
/// there, no profile its integration has is known to be as its person left it
/// ([`has_open_adoption`]), and none is ever cleared.
pub(super) fn sweep(data: &Path) -> usize {
    let runner = Runner::of_data(data);
    let left = under_way(data).unwrap_or_else(|why| {
        tracing::warn!("a sign-in's copy left behind may be there still: tried again at the next start: {}", runner.redact(&why));
        Vec::new()
    });
    left.iter()
        .filter(|at| match put_right(&runner, at) {
            Ok(Swept::Righted) => true,
            Ok(Swept::SetAside(folder)) => {
                tracing::warn!(folder = %folder.display(), "a sign-in's copy cut short does not say whose it is, so nothing was put back: what it kept of a profile from before was moved here, whole, and is used by no run: take from it what you need, then delete it");
                false
            }
            Err(why) => {
                tracing::warn!("a sign-in's copy left behind could not be put right: tried again at the next start: {}", runner.redact(&why));
                false
            }
        })
        .count()
}

/// Puts right the adoption in `at`, or sets it aside where no start can: what it
/// keeps of a profile has no record of whose it is, or one that says nothing at
/// two starts, to the byte. What may pass (a folder that is not let be read, a
/// full disk) is an error, and it is left.
fn put_right(runner: &Runner, at: &Path) -> Result<Swept, String> {
    if is_scratch(at) {
        return std::fs::remove_dir_all(at).map(|()| Swept::Righted).map_err(|err| err.to_string());
    }
    let mut record = match std::fs::read(at.join(RECORD)) {
        Ok(bytes) => match serde_json::from_slice::<Record>(&bytes) {
            // Slugs of the kind made here alone are ever removed.
            Ok(record) if is_staging(&record.copy) => Some(record),
            said => {
                let why = if said.is_ok() { "an adoption's record names no copy of ours" } else { "an adoption's record does not read" };
                return if failed_before(at, &bytes)? { set_aside(runner, at) } else { Err(why.into()) };
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.to_string()),
    };
    match &mut record {
        Some(record) => restore(runner, at, record)?,
        // Stopped before its record, or after it went: nothing of a
        // profile's is ever in one without, and in doubt it is kept.
        // So is what is no folder where one would be: no start makes one of it.
        None => match std::fs::symlink_metadata(at.join(BEFORE)) {
            Ok(_) => return set_aside(runner, at),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.to_string()),
        },
    }
    clear(runner, at, record.as_ref()).map(|()| Swept::Righted)
}

/// Whether a start before this one could make nothing of this very `record`
/// either: one put back since, by the person or from a backup, gets a start of
/// its own. Marked for the next one where not.
fn failed_before(at: &Path, record: &[u8]) -> Result<bool, String> {
    use sha2::Digest as _;
    let sum = format!("{:x}", sha2::Sha256::digest(record));
    match std::fs::read(at.join(SWEEP_FAILED)) {
        Ok(marked) if marked == sum.as_bytes() => return Ok(true),
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err.to_string()),
        _ => {}
    }
    super::seed_one(at, SWEEP_FAILED, sum.as_bytes(), true)?;
    flush(at);
    Ok(false)
}

/// Moves the adoption in `at`, with all it keeps, into [`SET_ASIDE`], where no
/// run and no later start looks. Nothing of it is deleted: it may be the only
/// copy of a profile. Where its name is taken there, it gets one of its own.
fn set_aside(runner: &Runner, at: &Path) -> Result<Swept, String> {
    let aside = runner.data.join(DIR).join(SET_ASIDE);
    super::private_dir(&aside)?;
    let name = at.file_name().ok_or("an adoption's folder has no name")?;
    let mut called = std::ffi::OsString::from(ADOPTING_ASIDE);
    called.push(name);
    // A rename takes the place of an empty folder on Unix: never one there.
    if std::fs::symlink_metadata(aside.join(&called)).is_ok() {
        called.push(format!("-{}", uuid::Uuid::new_v4().simple()));
    }
    let to = aside.join(called);
    super::patiently(|| std::fs::rename(at, &to)).map_err(|err| err.to_string())?;
    flush(&aside);
    flush_beside(at);
    Ok(Swept::SetAside(to))
}

/// A profile removed, under its lock and before any of it goes: what an
/// adoption cut short still keeps of it is never put back, said on the disk
/// first ([`bar`]), and then goes too. An error where that could not be
/// said, or what there is could not be listed: the profile is then not to be
/// touched, for a later start might bring it back. Else why part of it could
/// not be removed, or may not have been, if any: the profile is gone all the
/// same, and that part is under no profile's name.
pub(super) fn forget(runner: &Runner, integration: &str, profile: &str) -> Result<Option<String>, String> {
    if !adoptable(integration) {
        return Ok(None);
    }
    let mut ours = Vec::new();
    for at in adoptions(&runner.data).map_err(|why| runner.redact(&format!("the profile was not removed, for an earlier sign-in of it might be put back later: {why}")))? {
        let record = Record::read(&at);
        // One that cannot be read may be this profile's.
        if !matches!(&record, Ok(None)) && record.as_ref().ok().and_then(Option::as_ref).is_none_or(|record| record.is_of(integration, profile)) {
            bar(&at, integration, profile).map_err(|why| runner.redact(&format!("an earlier sign-in of the profile, cut short, could not be let go, so the profile was not removed: {why}")))?;
            ours.push((at, record));
        }
    }
    let mut left = None;
    for (at, record) in ours {
        let said = match &record {
            // Slugs of the kind made here alone are ever removed.
            Ok(Some(record)) if is_staging(&record.copy) => clear(runner, &at, Some(record)).err().map(|why| format!("could not be removed: it is never used again, and is removed as the node starts: {why}")),
            Ok(_) => Some("could not be removed: it is never used again, and is removed as the node starts: its record names no copy of ours".to_owned()),
            // Another profile's, perhaps, so never cleared for this one's sake.
            Err(why) => Some(format!("may be left on this machine: it is never used again: {why}")),
        };
        if let Some(why) = said {
            left = Some(runner.redact(&format!("part of an earlier sign-in of it {why}")));
        }
    }
    Ok(left)
}

/// Closes what an adoption that could not be undone left open of a profile
/// ([`Staged::stuck`]), before it is signed in or out another way: put back
/// now if it can be, else barred, so no later start writes the old sign-in
/// over the new one. An error, and the profile is not to be changed.
///
/// Under the profile's lock, taken by the caller and held until its own
/// change is made (or its program has started, known to a removal): let go
/// of in between, a removal could end there and the change make the profile
/// again ([`Runner::sign_in_turn`]).
pub(super) fn close_open(runner: &Runner, integration: &str, profile: &str) -> Result<(), String> {
    if !adoptable(integration) {
        return Ok(());
    }
    let unclosed = |why: String| runner.redact(&format!("an earlier sign-in of the profile, cut short, could not be closed: restart Pill on this machine, then try again: {why}"));
    for at in adoptions(&runner.data).map_err(unclosed)? {
        let mut record = match Record::read(&at) {
            Ok(Some(record)) if record.is_of(integration, profile) && record.is_open() => record,
            Ok(_) => continue,
            Err(_) => {
                bar(&at, integration, profile).map_err(unclosed)?;
                continue;
            }
        };
        if let Err(why) = restore(runner, &at, &mut record) {
            tracing::warn!(integration, profile, "a profile could not be put back as it was before it is signed in another way: {}", runner.redact(&why));
            bar(&at, integration, profile).map_err(unclosed)?;
        }
        if is_staging(&record.copy)
            && let Err(why) = clear(runner, &at, Some(&record))
        {
            tracing::warn!(integration, profile, "what an earlier sign-in left could not be removed: tried again at the next start: {}", runner.redact(&why));
        }
    }
    Ok(())
}

// --------------------------------------------- a sign-in this machine shares

/// The mark in a profile's folder of a sign-in it shares with this machine's
/// own gcloud ([`SHARED`]), if there. Anything of that name is one; what
/// cannot be looked at, or read, is an error, never a no.
fn shared_mark(dir: &Path) -> Result<Option<String>, String> {
    let at = dir.join(SHARED);
    match std::fs::symlink_metadata(&at) {
        Ok(_) => std::fs::read_to_string(&at).map(Some).map_err(|err| err.to_string()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.to_string()),
    }
}

/// Whether a profile is marked so, asked before it is signed out. An error
/// where that cannot be told: nothing is to be revoked then.
///
/// Under the profile's lock, taken by the caller, and once what an adoption
/// left open is closed ([`close_open`]).
fn is_shared(runner: &Runner, integration: &str, profile: &str) -> Result<bool, String> {
    match std::fs::symlink_metadata(runner.profile_dir(integration, profile)?.join(SHARED)) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(runner.redact(&format!("the profile could not be signed out, for whose sign-in it has could not be read: {err}"))),
    }
}

/// Why a profile is signed out on this machine alone, its own CLI's sign-out
/// not run: `gcloud auth revoke` ends all the account gave gcloud at Google,
/// and the person's own gcloud with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HereOnly {
    /// It has a copy of this machine's own sign-in ([`SHARED`]).
    Adopted,
    /// It was signed in on its own, as an account this machine's gcloud is
    /// signed in to as well: with `others` in the profile, which this
    /// machine's is not known to have.
    SameAccount { others: bool },
    /// It could not be read whether that is so.
    Unsure,
}

impl HereOnly {
    /// What the owner is told once it is done.
    pub(super) fn said(self) -> &'static str {
        match self {
            HereOnly::Adopted => SHARED_REMOVED,
            HereOnly::SameAccount { others: false } => SAME_ACCOUNT_REMOVED,
            HereOnly::SameAccount { others: true } => SAME_ACCOUNT_AND_OTHERS_REMOVED,
            HereOnly::Unsure => UNSURE_REMOVED,
        }
    }
}

/// Whether a profile is to be signed out by [`sign_out_here`], and why. None
/// where its own CLI's sign-out is run: any integration's but gcloud's, and a
/// gcloud profile with no account this machine's own has. An error where its
/// mark cannot be told ([`is_shared`]): nothing is to be done then.
///
/// Under the profile's lock, as [`is_shared`].
pub(super) async fn signs_out_here(runner: &Runner, integration: &str, profile: &str) -> Result<Option<HereOnly>, String> {
    if is_shared(runner, integration, profile)? {
        return Ok(Some(HereOnly::Adopted));
    }
    if LocalSigninSource::GcpLocalConfig.integration_id() != Some(integration) {
        return Ok(None);
    }
    Ok(compared(Places::here(None), runner.profile_dir(integration, profile)?, adopting(&runner.data)).await)
}

/// [`same_account`], off Tokio. No home need be known: `CLOUDSDK_CONFIG` may
/// name gcloud's folder still.
async fn compared(places: Places, dir: PathBuf, adopting: PathBuf) -> Option<HereOnly> {
    bounded(LocalSigninSource::GcpLocalConfig, places, move |places| Ok(same_account(places, &dir, &adopting))).await.unwrap_or(Some(HereOnly::Unsure))
}

/// Whether the profile in `dir`, not marked, has an account this machine's own
/// gcloud has too, whatever its case and whichever of them is active: one is
/// enough, for `--all` ends each. In doubt it is held to, a folder of two that
/// cannot be read included.
fn same_account(places: &Places, dir: &Path, adopting: &Path) -> Option<HereOnly> {
    // Names alone are compared, and nothing of this machine's is taken, so
    // its access lists are not asked after and a linked folder is followed.
    let accounts = |dir: &Path| gcloud_accounts(dir, "credentials.db", PILLS_OWN, adopting);
    let own = accounts(dir);
    // Nobody to sign out.
    if matches!(&own, Err(LocalSigninFault::NotFound)) || own.as_ref().is_ok_and(Vec::is_empty) {
        return None;
    }
    let (mut machines, mut unread) = (Vec::new(), false);
    for folder in gcloud_folders(places) {
        match folder.and_then(|dir| accounts(&dir)) {
            Ok(more) => machines.extend(more.iter().map(|account| account.to_lowercase())),
            Err(LocalSigninFault::NotFound) => {}
            Err(_) => unread = true,
        }
    }
    if machines.is_empty() && !unread {
        return None;
    }
    let Ok(own) = own else { return Some(HereOnly::Unsure) };
    match own.iter().filter(|account| machines.contains(&account.to_lowercase())).count() {
        0 => unread.then_some(HereOnly::Unsure),
        shared => Some(HereOnly::SameAccount { others: shared < own.len() }),
    }
}

/// This machine's own gcloud folders, past any link, each once: the one its
/// `CLOUDSDK_CONFIG` names, and the home's, which a shell without that
/// variable uses. Not found only where there is none: a link to a folder that
/// is away is unreadable, for the sign-in in it may be back.
fn gcloud_folders(places: &Places) -> Vec<Result<PathBuf, LocalSigninFault>> {
    let homes = places.home.is_absolute().then(|| places.home.join(".config/gcloud"));
    let mut folders: Vec<_> = places.gcloud.iter().cloned().chain(homes).map(|at| {
        std::fs::canonicalize(&at).map_err(|err| {
            let away = at.ancestors().any(|dir| dir.is_symlink() && !dir.exists());
            if away { LocalSigninFault::Unreadable } else { fault_of_io(&err) }
        })
    }).collect();
    folders.dedup();
    folders
}

/// Signs a profile out on this machine alone ([`signs_out_here`]), by removing
/// Pill's copy with the profile's folder and secrets, every account in it. An
/// error where it could not be removed: nothing is to be revoked then either.
///
/// Under the profile's lock, as [`is_shared`].
pub(super) fn sign_out_here(runner: &Runner, integration: &str, profile: &str) -> Result<(), String> {
    let dir = runner.profile_dir(integration, profile)?;
    // Before the mark, which goes with the folder: one left behind without
    // its mark would be revoked by the next sign-out.
    for suffix in ["", "-wal", "-shm", "-journal"] {
        match std::fs::remove_file(dir.join(format!("credentials.db{suffix}"))) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(runner.redact(&format!("the profile's copy of the sign-in could not be removed: {err}"))),
            _ => {}
        }
    }
    runner.profile_wipe_whole(integration, profile)
}

/// The mark of a sign-in shared with this machine ([`SHARED`]) as one of the
/// profile's own starts: what may be let go of once that has passed
/// ([`settle_signed_in_anew`]).
pub(super) struct Shared(String);

/// What a profile shares with this machine as `step` starts, under the
/// profile's lock. None where nothing is, where the step is no sign-in, and
/// where it cannot be told: the mark then stays, and nothing shared is ever
/// revoked.
pub(super) fn shared_before(runner: &Runner, integration: &str, profile: &str, step: OwnerStep) -> Option<Shared> {
    if !matches!(step, OwnerStep::Login | OwnerStep::LoginComplete) {
        return None;
    }
    shared_mark(&runner.profile_dir(integration, profile).ok()?).ok()?.map(Shared)
}

/// A sign-in of the profile's own passed. Of the shared account again, it is
/// shared still, whatever its token: Google revokes all an account gave a
/// program at once, so ending the new one would end this machine's too. Of
/// another account, it stands beside the shared one in gcloud's database,
/// whose `auth revoke --all` would end both: the shared one is taken out, and
/// only then the mark, so its next sign-out revokes as any does. Kept marked
/// where the shared one could not be taken out.
///
/// Under the profile's lock. A profile removed, signed out or adopted for
/// again meanwhile has another mark or none, and is left alone.
///
/// Blocks, for as long as [`LOG_EMPTIED_WITHIN`]: never on an async thread
/// ([`settle_signed_in_anew`]).
fn signed_in_anew(runner: &Runner, integration: &str, profile: &str, Shared(mark): &Shared) {
    let let_go = || -> Result<(), String> {
        let dir = runner.profile_dir(integration, profile)?;
        if shared_mark(&dir)?.as_ref() != Some(mark) {
            return Ok(());
        }
        let account = mark.lines().nth(1).filter(|account| !account.is_empty()).ok_or("whose sign-in is shared is not said")?;
        let conn = credentials(&dir, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|err| err.to_string())?;
        let others: i64 = conn.query_row("SELECT count(*) FROM credentials WHERE account_id <> ?1 COLLATE NOCASE", [account], |row| row.get(0)).map_err(|err| err.to_string())?;
        if others == 0 {
            return Ok(());
        }
        // Written over, not only let go of.
        conn.pragma_update(None, "secure_delete", true).map_err(|err| err.to_string())?;
        conn.execute("DELETE FROM credentials WHERE account_id = ?1 COLLATE NOCASE", [account]).map_err(|err| err.to_string())?;
        // Where gcloud keeps a log beside it, what was there is in the log
        // too: emptied. It says it is busy in its answer, never as an error,
        // while another program reads the database: the mark then stays, and
        // the next sign-in of the profile's own tries again.
        if conn.pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0)).map_err(|err| err.to_string())?.eq_ignore_ascii_case("wal") {
            conn.busy_timeout(LOG_EMPTIED_WITHIN).map_err(|err| err.to_string())?;
            let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0)).map_err(|err| err.to_string())?;
            if busy != 0 {
                return Err("another program is reading gcloud's database, so its log could not be emptied of the shared sign-in".into());
            }
        }
        drop(conn);
        std::fs::remove_file(dir.join(SHARED)).map_err(|err| err.to_string())
    };
    if let Err(why) = let_go() {
        tracing::warn!(integration, profile, "a profile signed in anew is still held to share this machine's own sign-in, so signing it out revokes nothing: {}", runner.redact(&why));
    }
}

/// [`signed_in_anew`], off the async threads: it waits for whatever else reads
/// the database. `turn`, the profile's lock, goes with it: held until it is
/// done, though nobody waits for this any more.
pub(super) async fn settle_signed_in_anew(runner: &Runner, integration: &str, profile: &str, shared: Shared, turn: tokio::sync::OwnedMutexGuard<()>) {
    let settled = tokio::task::spawn_blocking({
        let (runner, integration, profile) = (runner.clone(), integration.to_owned(), profile.to_owned());
        move || {
            let _turn = turn;
            signed_in_anew(&runner, &integration, &profile, &shared);
        }
    });
    if let Err(err) = settled.await {
        tracing::warn!(integration, profile, "whether a profile signed in anew still shares this machine's own sign-in could not be settled: {err}");
    }
}

/// How long another program that reads gcloud's database is waited for before
/// its log is left as it is.
const LOG_EMPTIED_WITHIN: Duration = Duration::from_secs(2);

/// gcloud's credential database in a profile's folder.
fn credentials(dir: &Path, how: rusqlite::OpenFlags) -> rusqlite::Result<rusqlite::Connection> {
    let database = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()).join("credentials.db");
    rusqlite::Connection::open_with_flags(database, how | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW)
}

/// A copy not yet checked: a profile of its own under a slug nobody is
/// given, and its [`Record`]; gone from the machine when dropped, whatever
/// happened.
struct Staged<'a> {
    runner: &'a Runner,
    slug: String,
    /// Its folder in [`adopting`].
    at: PathBuf,
    record: Record,
    /// The profile could not be put back: left to the next start.
    stuck: bool,
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if !self.stuck
            && let Err(why) = clear(self.runner, &self.at, Some(&self.record))
        {
            tracing::warn!(integration = %self.record.integration, "a sign-in's copy that was not kept could not be removed: tried again at the next start: {}", self.runner.redact(&why));
        }
    }
}

impl<'a> Staged<'a> {
    fn make(runner: &'a Runner, integration: &str, found: &Found) -> Result<Staged<'a>, ()> {
        let adopting = adopting(&runner.data);
        private_dirs(&adopting).map_err(|_| ())?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let slug = format!("{STAGING}{id}");
        // Never over a profile that is there already, however unlikely.
        let taken = |path: Result<PathBuf, String>| path.map_or(true, |path| std::fs::symlink_metadata(path).is_ok());
        if taken(runner.profile_dir(integration, &slug)) || taken(runner.secrets_file(integration, &slug)) {
            return Err(());
        }
        let at = adopting.join(id);
        super::private_dir_make(&at).map_err(|_| ())?;
        let staged = Staged { runner, record: Record { integration: integration.to_owned(), copy: slug.clone(), swap: None }, slug, at, stuck: false };
        staged.record.write(&staged.at).and_then(|()| staged.write(found)).map_err(|_| ())?;
        Ok(staged)
    }

    fn write(&self, found: &Found) -> Result<(), String> {
        let (root, integration) = (self.runner.data.join(DIR), &self.record.integration);
        let dir = self.runner.profile_dir(integration, &self.slug)?;
        for folder in [root.clone(), root.join(PROFILES), root.join(PROFILES).join(integration), dir.clone()] {
            super::private_dir(&folder)?;
        }
        for (path, bytes) in &found.files {
            super::seed_one(&dir, path, bytes, true)?;
        }
        if let Some((account, value)) = &found.gcloud {
            super::seed_one(&dir, SHARED, format!("{}\n{account}\n", uuid::Uuid::new_v4().simple()).as_bytes(), true)?;
            // Made `0600` and empty first: SQLite keeps the file's mode.
            super::seed_one(&dir, "credentials.db", b"", true)?;
            let conn = rusqlite::Connection::open_with_flags(dir.join("credentials.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|err| err.to_string())?;
            conn.execute_batch("CREATE TABLE \"credentials\" (account_id TEXT PRIMARY KEY, value BLOB)").map_err(|err| err.to_string())?;
            conn.execute("INSERT INTO \"credentials\" (account_id, value) VALUES (?1, ?2)", rusqlite::params![account, value]).map_err(|err| err.to_string())?;
        }
        if !found.secrets.is_empty() {
            let mut secrets = SecretMap(found.secrets.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect());
            let kept = self.runner.secrets_set(integration, &self.slug, &secrets);
            secrets.0.values_mut().for_each(wipe);
            kept?;
        }
        Ok(())
    }

    /// Makes the copy `profile`'s, its lock held: the folder moved in whole
    /// (what the check renewed in it goes too), and the copy's variables in
    /// place of every one of `envs` kept before, so no older secret stands
    /// against it. What was there is kept, and the way back recorded, until
    /// all of it is in place; undone where any of it fails.
    fn keep(&mut self, profile: &str, envs: &[String], step: &dyn Fn(Step)) -> Result<Vec<String>, ()> {
        let kept = self.swap(profile, envs, step);
        if let Err(why) = &kept {
            tracing::warn!(integration = %self.record.integration, profile, "a sign-in that passed its check could not be kept: {}", self.runner.redact(why));
            if let Err(why) = restore(self.runner, &self.at, &mut self.record) {
                self.stuck = true;
                tracing::error!(integration = %self.record.integration, profile, "the profile could not be put back as it was: tried again at the next start: {}", self.runner.redact(&why));
            }
        }
        kept.map_err(|_| ())
    }

    fn swap(&mut self, profile: &str, envs: &[String], step: &dyn Fn(Step)) -> Result<Vec<String>, String> {
        let (runner, integration) = (self.runner, self.record.integration.clone());
        // One the last start could not put right is not built on.
        for at in adoptions(&runner.data)?.iter().filter(|at| **at != self.at) {
            match Record::read(at) {
                Ok(Some(record)) if record.is_of(&integration, profile) && record.is_open() => return Err("an earlier sign-in of the profile was cut short, and is put right as the node starts".into()),
                Ok(_) => {}
                // It may be this profile's, and read again later.
                Err(_) => bar(at, &integration, profile)?,
            }
        }
        let mut new = Secrets(super::read_secrets(&runner.secrets_file(&integration, &self.slug)?)?);
        let file = runner.secrets_file(&integration, profile)?;
        let mut kept = Secrets(super::read_secrets(&file)?);
        let (copy, live) = (runner.profile_dir(&integration, &self.slug)?, runner.profile_dir(&integration, profile)?);
        let (had_folder, had_secrets) = (super::private_dir_there(&live)?, !kept.0.is_empty());
        if had_secrets {
            let bytes = Zeroizing::new(serde_json::to_vec(&kept.0).map_err(|err| err.to_string())?);
            super::seed_one(&self.at, BEFORE_SECRETS, &bytes, true)?;
        }
        step(Step::SecretsSaved);
        let swap = Swap { profile: profile.to_owned(), had_folder, had_secrets, done: false };
        // Said here only once it is on the disk: until then nothing of the
        // profile's is touched, and there is nothing to put back.
        let begun = Record { swap: Some(swap.clone()), ..self.record.clone() };
        begun.write(&self.at)?;
        self.record = begun;
        step(Step::Recorded);
        for name in envs {
            if let Some(mut old) = kept.0.remove(name) {
                wipe(&mut old);
            }
        }
        let saved: Vec<String> = new.0.keys().cloned().collect();
        for (name, value) in std::mem::take(&mut new.0) {
            if let Some(mut old) = kept.0.insert(name, value) {
                wipe(&mut old);
            }
        }
        if had_folder {
            std::fs::rename(&live, self.at.join(BEFORE)).map_err(|err| err.to_string())?;
            flush(&self.at);
        }
        step(Step::FolderSetAside);
        std::fs::rename(&copy, &live).map_err(|err| err.to_string())?;
        flush_beside(&live);
        step(Step::CopyMovedIn);
        runner.write_secrets(&file, &kept.0)?;
        flush_beside(&file);
        step(Step::SecretsWritten);
        // From here it is the profile's, whatever comes after.
        let done = Record { swap: Some(Swap { done: true, ..swap }), ..self.record.clone() };
        done.write(&self.at)?;
        self.record = done;
        step(Step::Done);
        Ok(saved)
    }
}

fn is_staging(slug: &str) -> bool {
    slug.strip_prefix(STAGING).is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

#[cfg(all(test, unix))]
pub(super) mod tests;

/// The module above is Unix's alone.
#[cfg(all(test, windows))]
mod windows_tests;
