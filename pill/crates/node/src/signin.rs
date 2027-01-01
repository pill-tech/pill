//! A harness's own sign-in, for an account it holds on this machine.
//!
//! Some accounts are a subscription that only the harness itself may use:
//! the harness signs in its own way and keeps what that gives it, where it
//! keeps it. The node starts that sign-in through the engine (which runs
//! the harness as it ships and records the page it asks to open), and
//! passes on two things only: the address to open, with the code to check
//! when there is one, and how the sign-in ended. It never reads, copies or
//! sends what the harness keeps.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pill_proto::wire::{
    HarnessSignInAction, HarnessSignInOrder, HarnessSignInStateFrame, HarnessSignInUsage, HarnessSignInUsageWindow, NodeFrame, Settings, SignInEndedFrame, SignInLinkFrame,
    SignInOrder, HARNESS_NOT_INSTALLED, HARNESS_SIGNED_IN, HARNESS_SIGNED_OUT, HARNESS_SIGN_IN_ERROR, HARNESS_SIGN_IN_WAITING,
};
use tokio::sync::oneshot;
use serde_json::{json, Value};

use crate::engine;
use crate::harness_tools::Paths;
use crate::node::Node;

/// How often the engine is asked how a sign-in stands.
const POLL: Duration = Duration::from_millis(500);
/// A sign-in nobody finishes ends after this long, as the record's does.
const LASTS: Duration = Duration::from_secs(10 * 60);

/// The sign-ins going, by order id, with the address once it is known.
fn going() -> &'static Mutex<HashMap<String, Option<SignInLinkFrame>>> {
    static GOING: OnceLock<Mutex<HashMap<String, Option<SignInLinkFrame>>>> = OnceLock::new();
    GOING.get_or_init(Default::default)
}

/// Start a harness's sign-in. The same order again while it goes is told
/// the address again, if there is one yet.
pub fn take(node: &Arc<Node>, order: SignInOrder) {
    {
        let mut open = going().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(known) = open.get(&order.id) {
            if let Some(link) = known.clone() {
                node.link.send(NodeFrame::SignInLink(link));
            }
            return;
        }
        open.insert(order.id.clone(), None);
    }
    let node = node.clone();
    tokio::spawn(async move {
        let failed = sign_in(&node, &order).await.err().map(|err| format!("{err:#}"));
        going().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&order.id);
        match &failed {
            None => tracing::info!(account = %order.account, harness = %order.harness, "a harness's own sign-in is done"),
            Some(why) => tracing::warn!(account = %order.account, harness = %order.harness, why = %why, "a harness's own sign-in failed"),
        }
        node.link.send(NodeFrame::SignInEnded(SignInEndedFrame { id: order.id, account: order.account, failed }));
    });
}

/// Say the address the first time a reply of the engine's carries one.
fn tell(node: &Arc<Node>, order: &SignInOrder, told: &mut bool, reply: &Value) {
    let Some(link) = reply["url"].as_str().map(str::trim).filter(|url| !url.is_empty()) else {
        return;
    };
    if *told {
        return;
    }
    *told = true;
    let frame = SignInLinkFrame {
        id: order.id.clone(),
        account: order.account.clone(),
        link: link.to_owned(),
        code: reply["code"].as_str().map(str::trim).filter(|code| !code.is_empty()).map(str::to_owned),
    };
    if let Some(known) = going().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_mut(&order.id) {
        *known = Some(frame.clone());
    }
    node.link.send(NodeFrame::SignInLink(frame));
}

/// Harnesses that keep a sign-in of their own, which must never land in the
/// person's own home: one of these with no home in its settings does not
/// sign in at all.
const KEEPS_ITS_SIGN_IN: &[&str] = &["antigravity", "muse"];

/// The variables `harness`'s sign-in runs with: its home's, filled in, with
/// its folder made first. The engine runs the sign-in with them on top of
/// its own, so what the harness keeps lands in its folder inside the node's,
/// never in the person's home; nothing in the node's own process changes,
/// and a home named since the node started is used at once. A harness that
/// keeps a sign-in and names no home (or one that cannot be made) is
/// refused, rather than signed in to the person's own home.
pub fn sign_in_env(settings: &Settings, harness: &str, paths: &Paths) -> anyhow::Result<BTreeMap<String, String>> {
    let table = crate::settings::for_harness(settings, harness);
    let Some(table) = table.filter(|table| table.home.is_some()) else {
        anyhow::ensure!(
            !KEEPS_ITS_SIGN_IN.contains(&harness),
            "{harness} would keep its sign-in in your own home folder: its settings name no home inside the node's"
        );
        return Ok(BTreeMap::new());
    };
    crate::settings::prepare_home(table, paths).map_err(|why| anyhow::anyhow!("{harness}'s home could not be made: {why}"))?;
    // A sign-in is its account's: the settings it reads are its account's
    // (Antigravity signs in with the method its `settings.json` names), not
    // those of its runs through the gateway.
    crate::settings::write_account_files(settings, &table.harness, paths).map_err(|why| anyhow::anyhow!("{harness}'s settings could not be written: {why}"))?;
    let env = crate::settings::home_env(table, paths).map_err(|why| anyhow::anyhow!(why))?;
    anyhow::ensure!(
        !env.is_empty() || !KEEPS_ITS_SIGN_IN.contains(&harness),
        "{harness} would keep its sign-in in your own home folder: its home names no variables"
    );
    Ok(env)
}

async fn sign_in(node: &Arc<Node>, order: &SignInOrder) -> anyhow::Result<()> {
    // Off the runtime's own threads: it writes the harness's files, and may
    // wait for the harness to say its version.
    let (settings, harness, paths) = (node.shared.settings(), order.harness.clone(), node.shared.config.paths());
    let env = tokio::task::spawn_blocking(move || sign_in_env(&settings, &harness, &paths)).await??;
    let start = node.engine.call(engine::CALL_SIGN_IN, json!({ "harness": order.harness, "env": env })).await?;
    let login = start["loginId"].as_str().filter(|id| !id.is_empty()).ok_or_else(|| anyhow::anyhow!("the engine started no sign-in"))?.to_owned();
    let mut told = false;
    tell(node, order, &mut told, &start);
    let began = Instant::now();
    loop {
        tokio::time::sleep(POLL).await;
        let poll = node.engine.call(engine::CALL_SIGN_IN_POLL, json!({ "loginId": login })).await?;
        tell(node, order, &mut told, &poll);
        match poll["status"].as_str() {
            Some("done") => return Ok(()),
            Some("error") => anyhow::bail!("{}", poll["message"].as_str().unwrap_or("the harness's sign-in failed")),
            _ => {}
        }
        if began.elapsed() >= LASTS {
            let _ = node.engine.call(engine::CALL_SIGN_IN_CANCEL, json!({ "loginId": login })).await;
            anyhow::bail!("the sign-in was not finished in time");
        }
    }
}

// ------------------------------------------------------------ from the app

/// A device-code sign-in started from the app that waits for its approval.
/// Dropping it (its `cancel` with it) calls the sign-in off: the task that
/// waits on it drops Muse's sign-in host, which ends it.
struct ActiveLogin {
    /// Which sign-in this is: one that ends after another began never
    /// takes the newer one's place.
    generation: u64,
    verification_url: String,
    user_code: String,
    _cancel: oneshot::Sender<()>,
}

/// How a harness's own sign-in from the app stands in one home.
#[derive(Default)]
struct Login {
    active: Option<ActiveLogin>,
    /// Why the last sign-in that waited failed, said once.
    last_error: Option<String>,
}

/// How long one ask of Muse's account surface (who is signed in, usage,
/// sign-out, starting a sign-in) may take: one that hangs is ended (its
/// process with it) and said as an error, so it never holds its home's
/// orders up.
pub const ACCOUNT_CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a sign-in that waits for its approval is waited on at most:
/// Muse's own wait (15 minutes) and its cancel, then it is let go of.
pub const LOGIN_WAIT_BOUND: Duration = Duration::from_secs(15 * 60 + 30);

/// The sign-ins started from the app ([`harness_sign_in`]), by the
/// harness's home inside the node's folder, so two nodes in one process
/// never share one. Each home's orders are taken one at a time, so two
/// starts never run two sign-ins; the lock of a home's state is never held
/// across an await.
pub struct Logins {
    homes: Mutex<HashMap<PathBuf, Login>>,
    gates: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    next: AtomicU64,
    /// [`ACCOUNT_CALL_TIMEOUT`], shorter in tests.
    call_timeout: Duration,
    /// [`LOGIN_WAIT_BOUND`], shorter in tests.
    login_wait: Duration,
}

impl Default for Logins {
    fn default() -> Logins {
        Logins::with_timeouts(ACCOUNT_CALL_TIMEOUT, LOGIN_WAIT_BOUND)
    }
}

impl Logins {
    /// Logins whose asks of Muse end after `call_timeout`, and whose
    /// sign-ins are waited on for at most `login_wait`.
    pub fn with_timeouts(call_timeout: Duration, login_wait: Duration) -> Logins {
        Logins { homes: Mutex::default(), gates: Mutex::default(), next: AtomicU64::new(0), call_timeout, login_wait }
    }

    fn homes(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Login>> {
        self.homes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn gate(&self, home: &Path) -> Arc<tokio::sync::Mutex<()>> {
        self.gates.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(home.to_path_buf()).or_default().clone()
    }

    /// The address and code of the sign-in that waits, if one does.
    fn waiting(&self, home: &Path) -> Option<(String, String)> {
        self.homes().get(home).and_then(|login| login.active.as_ref()).map(|active| (active.verification_url.clone(), active.user_code.clone()))
    }

    fn take_error(&self, home: &Path) -> Option<String> {
        self.homes().get_mut(home).and_then(|login| login.last_error.take())
    }

    /// Calls off the sign-in that waits, if one does, and forgets why the
    /// last one failed.
    fn cancel(&self, home: &Path) {
        let mut homes = self.homes();
        if let Some(login) = homes.get_mut(home) {
            login.active = None;
            login.last_error = None;
        }
    }

    fn begin(&self, home: &Path, verification_url: String, user_code: String, cancel: oneshot::Sender<()>) -> u64 {
        let generation = self.next.fetch_add(1, Ordering::Relaxed);
        let mut homes = self.homes();
        let login = homes.entry(home.to_path_buf()).or_default();
        login.active = Some(ActiveLogin { generation, verification_url, user_code, _cancel: cancel });
        login.last_error = None;
        generation
    }

    /// A sign-in ended by itself: approved, or failed for `failed`. Only
    /// the sign-in that waits now is let go of.
    fn ended(&self, home: &Path, generation: u64, failed: Option<String>) {
        let mut homes = self.homes();
        let Some(login) = homes.get_mut(home) else { return };
        if login.active.as_ref().is_some_and(|active| active.generation == generation) {
            login.active = None;
            login.last_error = failed;
        }
    }
}

/// The node's own sign-ins from the app.
fn logins() -> &'static Arc<Logins> {
    static LOGINS: OnceLock<Arc<Logins>> = OnceLock::new();
    LOGINS.get_or_init(Default::default)
}

/// A harness's own account, asked from the app through the hub
/// ([`pill_proto::wire::HubFrame::HarnessSignIn`]): off the line, answered
/// by its own frame under the order's id.
pub fn take_harness_sign_in(node: &Arc<Node>, order: HarnessSignInOrder) {
    let node = node.clone();
    tokio::spawn(async move {
        let (settings, paths) = (node.shared.settings(), node.shared.config.paths());
        let harness = order.harness.clone();
        let frame = harness_sign_in(logins(), &settings, &paths, order).await;
        let signed_in = frame.state == HARNESS_SIGNED_IN;
        node.link.send(NodeFrame::HarnessSignInState(frame));
        if signed_in {
            // A fresh sign-in: its models are asked at once, however recent
            // the last look ([`crate::harness_models::CLAUDE_PROBE_EVERY`]).
            crate::harness_models::harness_signed_in(&harness);
            crate::harness_models::trigger(&node, false);
        }
    });
}

/// One line of at most 300 characters, for an error said to the app.
fn one_line(why: impl std::fmt::Display) -> String {
    let text = why.to_string();
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("it failed");
    let mut cut: String = line.chars().take(300).collect();
    if cut.len() < line.len() {
        cut.push('…');
    }
    cut
}

/// One ask of Muse's account surface, ended after `limit`: dropped then,
/// which ends Muse's process. Its error, or that it did not answer, in one
/// line.
async fn bounded<T, E: std::fmt::Display>(limit: Duration, call: impl std::future::Future<Output = Result<T, E>>) -> Result<T, String> {
    match tokio::time::timeout(limit, call).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(why)) => Err(one_line(why)),
        Err(_) => Err(format!("Muse did not answer within {} s", limit.as_secs().max(1))),
    }
}

/// Whether Muse's sign-in page is one to offer: `https://` with a host, and
/// no space or control character anywhere.
fn https_address(url: &str) -> bool {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some(rest) = url.get(..8).filter(|scheme| scheme.eq_ignore_ascii_case("https://")).map(|_| &url[8..]) else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = if host.starts_with('[') { host.split(']').next().map(|h| h.trim_start_matches('[')).unwrap_or_default() } else { host.split(':').next().unwrap_or_default() };
    !host.is_empty()
}

/// The subscription's usage as Muse last saw it, when it has: best effort,
/// none on any failure or after `limit`.
async fn usage_of(limit: Duration, exe: &Path, env: &BTreeMap<String, String>) -> Option<HarnessSignInUsage> {
    let usage = bounded(limit, zeron_harness::muse::account::usage(exe, env)).await.ok()??;
    let window = |label: String, window: &zeron_harness::muse::account::MuseUsageWindow| HarnessSignInUsageWindow { label, used_percent: window.used_percent, resets_at_ms: window.resets_at_ms };
    Some(HarnessSignInUsage {
        tier: usage.tier.clone(),
        windows: vec![
            window(zeron_proto::plan_usage::codex_window_label(usage.window.duration_mins.unwrap_or(0) * 60).to_owned(), &usage.window),
            window("Week".to_owned(), &usage.weekly),
        ],
    })
}

/// The harness's MCP file already in its home given the defaults its
/// settings name and it lacks, before the harness is run for its account
/// ([`crate::harness_tools::heal_mcp_defaults`]): Muse 1.4.28 reads none of
/// a `settings.json` without `schema_version: 1`, and its host ends at once
/// (`Muse stdout closed`). Nothing is made where the file is not there, no
/// key already in it changes, and `harness-tools.json` is never touched.
///
/// Off the runtime's own threads, as it waits on the harnesses' tools' write
/// lock (B127). Given up part way, it is still done whole, or not begun, and
/// why it failed is said in the log ([`Healed`]).
pub async fn heal_before_run(settings: &Settings, harness: &str, paths: &Paths) -> Result<(), String> {
    heal(settings, harness, paths, None).await
}

/// [`heal_before_run`], for Muse run with `env` ([`cli_env`]) on its home's
/// own config root, not on a clean one ([`CleanConfig`]): the
/// `settings.json` it is about to read there names no gateway after
/// ([`crate::harness_tools::drop_muse_gateway`]). Where one may still be
/// named, or `env` names no config root ([`muse_config_root`]), an error:
/// Muse is not to be run.
async fn heal_for_account(settings: &Settings, harness: &str, paths: &Paths, env: &BTreeMap<String, String>) -> Result<(), String> {
    let file = muse_config_root(env)?.join("muse/settings.json");
    heal(settings, harness, paths, Some(file)).await
}

/// The config root `env` (a Muse home's variables, [`cli_env`]) gives Muse:
/// its `XDG_CONFIG_HOME`. An error where it names none, or one that is no
/// absolute path, which the XDG rules say to pass over: Muse would read, and
/// keep its sign-in in, a folder that is not the node's, the person's own
/// `~/.config/muse` where its `HOME` is theirs. Only a table of the
/// operator's own can leave it out; the one pill ships names it.
fn muse_config_root(env: &BTreeMap<String, String>) -> Result<PathBuf, String> {
    env.get("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or_else(|| "Muse would keep its sign-in outside the node's folder: its settings name no XDG_CONFIG_HOME for its home, or not an absolute path".to_owned())
}

/// [`heal_before_run`], and the gateway taken out of `no_gateway_in`, where
/// given ([`heal_for_account`]).
async fn heal(settings: &Settings, harness: &str, paths: &Paths, no_gateway_in: Option<PathBuf>) -> Result<(), String> {
    let Some(table) = crate::settings::for_harness(settings, harness) else { return Ok(()) };
    let (table, paths, named) = (table.clone(), paths.clone(), harness.to_owned());
    let healed = tokio::task::spawn_blocking(move || {
        let healed = crate::harness_tools::heal_mcp_defaults(&table, &paths);
        if healed == Ok(true) {
            tracing::info!(harness = %named, "its settings file was given the defaults it lacked before it ran");
        }
        let healed = healed.and_then(|_| no_gateway_in.map_or(Ok(false), |file| crate::harness_tools::drop_muse_gateway(&table.harness, &file, &paths)));
        if healed == Ok(true) {
            tracing::info!(harness = %named, "a gateway an earlier version of the node left in its settings file was taken out before it ran on its account");
        }
        Healed(healed.map(drop).map_err(|why| not_healed(&named, why)))
    });
    healed.await.map_err(|why| not_healed(harness, why))?.told()
}

fn not_healed(harness: &str, why: impl std::fmt::Display) -> String {
    format!("{harness}'s settings file could not be brought up to date: {why}")
}

/// What came of a heal done on another thread, for whoever waits on it: told
/// to them alone ([`Healed::told`]), or, where they were given up before
/// that, why it failed said in the log as it is dropped. Never both, as
/// [`Carried`].
struct Healed(Result<(), String>);

impl Healed {
    fn told(mut self) -> Result<(), String> {
        std::mem::replace(&mut self.0, Ok(()))
    }
}

impl Drop for Healed {
    fn drop(&mut self) {
        if let Err(why) = &self.0 {
            tracing::warn!("{why}");
        }
    }
}

/// What a sign-in or sign-out on this machine is told while it holds the
/// hub's grant of the harness's account.
pub const HUB_GRANTED: &str = "Muse is signed in at the hub. Manage it from the Account section in Settings.";

/// Whether this node holds the hub's grant of `harness`'s account: it runs
/// on the hub's, never a sign-in of its own, until the hub takes it back.
pub fn hub_granted(paths: &Paths, harness: &str) -> bool {
    crate::grants::account_name(paths, harness).is_some()
}

/// What was found of the lane of each home's key: a key seen read is
/// looked at once, not before every turn; one Muse did not answer about in
/// time is not asked of again for a while.
static LANE_SEEN: Mutex<Option<HashMap<PathBuf, LaneMark>>> = Mutex::new(None);

/// What is kept of a home's lane check, by the key (`digest`) it was of.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LaneMark {
    /// Muse read that key: never asked of again for it.
    Seen(String),
    /// Muse did not answer in time about that key: not asked of again
    /// until `until`, so a Muse that hangs does not hold every turn for
    /// [`LANE_WITHIN`].
    SkipUntil { digest: String, until: Instant },
}

/// How long Muse Code has to say which credential it reads.
const LANE_WITHIN: Duration = Duration::from_secs(20);

/// How long a key Muse did not answer about in time goes unasked.
const LANE_SKIP_FOR: Duration = Duration::from_secs(5 * 60);

/// What Muse said of the credential it reads: the state `account/read`
/// gave, or that it did not answer in time, or why it gave none otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LaneRead {
    State(String),
    TimedOut(String),
    Failed(String),
}

/// After the hub's grant of a minted key is written (Muse Code's), that
/// Muse in `harness`'s home reads that key (`account/read` says `apiKey`),
/// not a sign-in of its own (a Mac's Keychain login, `accountLogin`), nor
/// none: the turn fails, saying so, rather than run on another account
/// unnoticed. Looked at once per key (`digest`) in a home. Only what Muse
/// says fails a turn: Muse not installed here, or not answering (slow to
/// start, a sandbox still cold), lets the turn go on, the key having just
/// been written for it, and is looked at again on the next.
pub async fn verify_granted_lane(settings: &Settings, paths: &Paths, harness: &str, digest: &str) -> Result<(), String> {
    let harness = pill_proto::api::harness_id(harness);
    let home = paths.harness_home(&harness)?;
    if lane_seen_at(&home, digest, Instant::now()) {
        return Ok(());
    }
    let Some(read) = read_lane(settings, paths, &harness).await else { return Ok(()) };
    lane_verdict_at(&home, digest, read, Instant::now())
}

/// Which credential Muse in `harness`'s home says it reads
/// (`account/read`'s `state`), or that it did not answer in time, or why it
/// said none; None where Muse is not installed here.
async fn read_lane(settings: &Settings, paths: &Paths, harness: &str) -> Option<LaneRead> {
    use zeron_harness::muse::account;
    let settings = cli_settings(settings.clone(), harness);
    let exe = crate::settings::for_harness(&settings, harness).and_then(|table| table.setup.as_ref()).and_then(crate::setup::find)?;
    Some(match (cli_env(&settings, harness, paths, false), heal_before_run(&settings, harness, paths).await) {
        // In a clean config root of its own ([`CleanConfig`]): the key the
        // grant just wrote is read, never a gateway an API-mode turn left
        // named in `settings.json`.
        (Ok(env), Ok(())) => match CleanLook::for_muse(env).await {
            Ok((clean, env)) => {
                let read = match tokio::time::timeout(LANE_WITHIN, account::read(&exe, &env)).await {
                    Ok(Ok(who)) => LaneRead::State(who.state),
                    Ok(Err(why)) => LaneRead::Failed(one_line(why)),
                    Err(_) => LaneRead::TimedOut(format!("Muse did not answer within {} s", LANE_WITHIN.as_secs().max(1))),
                };
                clean.end().await;
                read
            }
            Err(why) => LaneRead::Failed(one_line(why)),
        },
        (Err(why), _) => LaneRead::Failed(one_line(format!("{why:#}"))),
        (_, Err(why)) => LaneRead::Failed(why),
    })
}

/// What Muse's `account/read` says while it reads a stored key.
const MUSE_KEY_LANE: &str = "apiKey";

/// Whether the lane of `digest`'s key in `home` needs no look at `now`:
/// seen read already, or Muse did not answer about that key in time less
/// than [`LANE_SKIP_FOR`] ago. Another key is always looked at.
fn lane_seen_at(home: &Path, digest: &str, now: Instant) -> bool {
    LANE_SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().and_then(|seen| seen.get(home)).is_some_and(|mark| match mark {
        LaneMark::Seen(seen) => seen == digest,
        LaneMark::SkipUntil { digest: seen, until } => seen == digest && now < *until,
    })
}

fn lane_mark(home: &Path, mark: LaneMark) {
    LANE_SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert_with(HashMap::new).insert(home.to_path_buf(), mark);
}

/// What [`verify_granted_lane`] makes of Muse's answer at `now`: the key's
/// lane, kept as seen for good; none (`loggedOut`), or a sign-in of the
/// machine's own, failing the turn with words for each, never kept; no
/// answer in time, the turn going on and the key left unasked for
/// [`LANE_SKIP_FOR`]; no answer for another reason, the turn going on,
/// not kept.
fn lane_verdict_at(home: &Path, digest: &str, read: LaneRead, now: Instant) -> Result<(), String> {
    match read {
        LaneRead::State(state) if state == MUSE_KEY_LANE => {
            lane_mark(home, LaneMark::Seen(digest.to_owned()));
            Ok(())
        }
        LaneRead::State(state) if state == "loggedOut" => Err("Muse on this machine reads no sign-in at all, not the key the hub granted: try the turn again, and if it fails again, sign Muse in again at the hub".to_owned()),
        LaneRead::State(state) => Err(format!("Muse on this machine reads a sign-in of its own ({state}), not the key the hub granted: sign it out on this machine, then try again")),
        LaneRead::TimedOut(why) => {
            tracing::warn!(home = %home.display(), why = %why, skip_s = LANE_SKIP_FOR.as_secs(), "Muse Code did not say in time which sign-in it reads; the turn goes on, on the key the hub just granted, and that key is not asked about again for a while");
            lane_mark(home, LaneMark::SkipUntil { digest: digest.to_owned(), until: now + LANE_SKIP_FOR });
            Ok(())
        }
        LaneRead::Failed(why) => {
            tracing::warn!(home = %home.display(), why = %why, "Muse Code did not say which sign-in it reads; the turn goes on, on the key the hub just granted");
            Ok(())
        }
    }
}

/// A harness's own account on this machine, as the app asks it
/// ([`HarnessSignInAction`]): in its home inside the node's folder alone,
/// with the variables [`cli_env`] gives (the settings of `settings` where
/// they name its home, else those pill ships), never the person's own
/// (`~/.config/muse`) and never through the engine's accounts. Writes none
/// of the node's own files (`harness-tools.json`, its harnesses' skills, the
/// servers in their MCP files); an MCP file already there is only given the
/// top-level defaults it lacks ([`heal_before_run`]), as Muse needs them to
/// start at all, and rid of a gateway named there. A look at a home never made
/// says signed out without running the harness or making anything. A start
/// replies at once with the address and code; the sign-in then waits in a
/// task of its own until it is approved, fails, or is called off.
///
/// Muse runs on its home's own config root here, not on a clean one
/// ([`CleanConfig`]). A node from before Muse's mode homes may have left a
/// `settings.json` there that names a gateway (`endpoint_transport`), which
/// no run reads or writes since. Muse Code 1.5.5 with a key stored asks the
/// address named there for its models as it starts, whatever it was started
/// for, and sends the key along: so that is taken out before it is run, and
/// it is not run where it cannot be ([`heal_for_account`]).
pub async fn harness_sign_in(logins: &Arc<Logins>, settings: &Settings, paths: &crate::harness_tools::Paths, order: HarnessSignInOrder) -> HarnessSignInStateFrame {
    let harness = pill_proto::api::harness_id(&order.harness);
    let frame = |state: &str| HarnessSignInStateFrame { id: order.id.clone(), harness: harness.clone(), state: state.to_owned(), ..HarnessSignInStateFrame::default() };
    let failed = |why: String| HarnessSignInStateFrame { error: Some(why), ..frame(HARNESS_SIGN_IN_ERROR) };
    if !CLI_HARNESSES.contains(&harness.as_str()) {
        return failed(format!("{harness} does not sign in on this machine from the app"));
    }
    let home = match paths.harness_home(&harness) {
        Ok(home) => home,
        Err(why) => return failed(why),
    };
    // The hub's account runs here (a grant it holds): a sign-in or a
    // sign-out of the machine's own would only fight it.
    if matches!(order.action, HarnessSignInAction::Start | HarnessSignInAction::Logout) && hub_granted(paths, &harness) {
        return failed(HUB_GRANTED.to_owned());
    }
    // One order at a time for a home: two starts never run two sign-ins.
    let gate = logins.gate(&home);
    let _one = gate.lock().await;
    let waiting = |(verification_url, user_code): (String, String)| HarnessSignInStateFrame {
        verification_url: Some(verification_url),
        user_code: Some(user_code),
        ..frame(HARNESS_SIGN_IN_WAITING)
    };
    let settings = cli_settings(settings.clone(), &harness);
    let exe = crate::settings::for_harness(&settings, &harness).and_then(|table| table.setup.as_ref()).and_then(crate::setup::find);
    use zeron_harness::muse::account;
    let signed_in = |who: account::MuseAccount, usage: Option<HarnessSignInUsage>| HarnessSignInStateFrame { label: who.label, avatar_url: who.avatar_url, usage, ..frame(HARNESS_SIGNED_IN) };
    let limit = logins.call_timeout;
    match order.action {
        HarnessSignInAction::Status => {
            if let Some(known) = logins.waiting(&home) {
                return waiting(known);
            }
            let Some(exe) = exe else { return frame(HARNESS_NOT_INSTALLED) };
            // Never made: not signed in, said without running the harness
            // (which would make its folders) or making anything.
            if !home.exists() {
                return HarnessSignInStateFrame { error: logins.take_error(&home), ..frame(HARNESS_SIGNED_OUT) };
            }
            let env = match cli_env(&settings, &harness, paths, false) {
                Ok(env) => env,
                Err(why) => return failed(one_line(format!("{why:#}"))),
            };
            if let Err(why) = heal_for_account(&settings, &harness, paths, &env).await {
                return failed(one_line(why));
            }
            match bounded(limit, account::read(&exe, &env)).await {
                Err(why) => failed(why),
                Ok(who) if who.signed_in() => {
                    logins.take_error(&home);
                    let usage = usage_of(limit, &exe, &env).await;
                    signed_in(who, usage)
                }
                Ok(_) => HarnessSignInStateFrame { error: logins.take_error(&home), ..frame(HARNESS_SIGNED_OUT) },
            }
        }
        HarnessSignInAction::Start => {
            if let Some(known) = logins.waiting(&home) {
                return waiting(known);
            }
            logins.take_error(&home);
            let Some(exe) = exe else { return frame(HARNESS_NOT_INSTALLED) };
            let env = match cli_env(&settings, &harness, paths, true) {
                Ok(env) => env,
                Err(why) => return failed(one_line(format!("{why:#}"))),
            };
            if let Err(why) = heal_for_account(&settings, &harness, paths, &env).await {
                return failed(one_line(why));
            }
            match bounded(limit, account::read(&exe, &env)).await {
                Err(why) => return failed(why),
                Ok(who) if who.signed_in() => {
                    let usage = usage_of(limit, &exe, &env).await;
                    return signed_in(who, usage);
                }
                Ok(_) => {}
            }
            let login = match bounded(limit, account::start_device_login(&exe, &env)).await {
                Ok(login) => login,
                Err(why) => return failed(why),
            };
            // Only a page that is one to open is offered: anything else is
            // dropped with its sign-in (and Muse's process with it).
            if !https_address(&login.verification_url) {
                drop(login);
                return failed("Muse returned an invalid sign-in address".to_owned());
            }
            let known = (login.verification_url.clone(), login.user_code.clone());
            let (cancel, called_off) = oneshot::channel::<()>();
            let generation = logins.begin(&home, known.0.clone(), known.1.clone(), cancel);
            let (logins, at) = (logins.clone(), home.clone());
            let wait = logins.login_wait;
            tokio::spawn(async move {
                tokio::select! {
                    // Bounded: a cancel Muse never answers ends here too.
                    done = tokio::time::timeout(wait, login.finish()) => {
                        let failed = done.unwrap_or_else(|_| Err("The sign-in timed out.".to_owned())).err();
                        match &failed {
                            None => { tracing::info!(home = %at.display(), "Muse Code signed in from the app"); crate::harness_models::signed_in(); }
                            Some(why) => tracing::warn!(home = %at.display(), why = %why, "Muse Code's sign-in from the app failed"),
                        }
                        logins.ended(&at, generation, failed.map(one_line));
                    }
                    // Called off: the sign-in's host is dropped with it.
                    _ = called_off => {}
                }
            });
            waiting(known)
        }
        HarnessSignInAction::Cancel => {
            logins.cancel(&home);
            // How it stands now: the approval may have won, or the command
            // signed it in meanwhile.
            let (Some(exe), true) = (exe, home.exists()) else { return frame(HARNESS_SIGNED_OUT) };
            let Ok(env) = cli_env(&settings, &harness, paths, false) else { return frame(HARNESS_SIGNED_OUT) };
            if let Err(why) = heal_for_account(&settings, &harness, paths, &env).await {
                tracing::warn!(harness = %harness, "{why}");
                return frame(HARNESS_SIGNED_OUT);
            }
            match bounded(limit, account::read(&exe, &env)).await {
                Ok(who) if who.signed_in() => {
                    let usage = usage_of(limit, &exe, &env).await;
                    signed_in(who, usage)
                }
                _ => frame(HARNESS_SIGNED_OUT),
            }
        }
        HarnessSignInAction::Logout => {
            logins.cancel(&home);
            let Some(exe) = exe else { return frame(HARNESS_NOT_INSTALLED) };
            if !home.exists() {
                return frame(HARNESS_SIGNED_OUT);
            }
            let env = match cli_env(&settings, &harness, paths, false) {
                Ok(env) => env,
                Err(why) => return failed(one_line(format!("{why:#}"))),
            };
            if let Err(why) = heal_for_account(&settings, &harness, paths, &env).await {
                return failed(one_line(why));
            }
            match bounded(limit, account::logout(&exe, &env)).await {
                Err(why) => failed(why),
                Ok(who) if who.signed_in() => failed(match &who.label {
                    Some(label) => format!("Muse is still signed in as {label}"),
                    None => "Muse is still signed in".to_owned(),
                }),
                Ok(_) => frame(HARNESS_SIGNED_OUT),
            }
        }
    }
}

// ------------------------------------------------------------ the command

/// What `pill-node sign-in <harness> [--status | --logout]` asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cli {
    /// The harness, by its id (`muse`).
    pub harness: String,
    pub action: CliAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliAction {
    /// Sign in (the default): the harness's own device-code sign-in.
    SignIn,
    /// Who it is signed in as.
    Status,
    /// Sign it out.
    Logout,
}

/// The harnesses `pill-node sign-in` signs in: those that keep a sign-in of
/// their own on the node that no hub account stands for (Muse Code).
pub const CLI_HARNESSES: &[&str] = &["muse"];

/// The usage line.
pub const CLI_USAGE: &str = "usage: pill-node sign-in muse [--status | --logout]\n  \
Muse keeps its sign-in in its own home inside the node's folder: $PILL_NODE_DATA, else ~/.pill/node.";

/// Whether `sign-in`'s arguments ask for its usage (`-h`, `--help`): said on
/// standard output, and not an error.
pub fn wants_help(args: &[String]) -> bool {
    args.iter().any(|a| a == "-h" || a == "--help")
}

/// `sign-in`'s arguments (after `sign-in` itself).
pub fn cli_args(args: impl IntoIterator<Item = String>) -> anyhow::Result<Cli> {
    let mut harness: Option<String> = None;
    let mut action = CliAction::SignIn;
    for arg in args {
        match arg.as_str() {
            "--status" if action == CliAction::SignIn => action = CliAction::Status,
            "--logout" if action == CliAction::SignIn => action = CliAction::Logout,
            "--status" | "--logout" => anyhow::bail!("give one of --status or --logout\n{CLI_USAGE}"),
            "-h" | "--help" => anyhow::bail!("{CLI_USAGE}"),
            flag if flag.starts_with('-') => anyhow::bail!("unknown option {flag}\n{CLI_USAGE}"),
            name if harness.is_none() => harness = Some(pill_proto::api::harness_id(name)),
            name => anyhow::bail!("one harness at a time ({name} too)\n{CLI_USAGE}"),
        }
    }
    let harness = harness.ok_or_else(|| anyhow::anyhow!("name the harness\n{CLI_USAGE}"))?;
    anyhow::ensure!(
        CLI_HARNESSES.contains(&harness.as_str()),
        "{harness} is not signed in here: Claude, ChatGPT and Antigravity sign in from Settings, Harnesses\n{CLI_USAGE}"
    );
    Ok(Cli { harness, action })
}

/// The node's folder: `PILL_NODE_DATA`, else `~/.pill/node`, as `join` has it.
pub fn cli_data() -> anyhow::Result<std::path::PathBuf> {
    if let Some(data) = std::env::var_os("PILL_NODE_DATA").filter(|d| !d.is_empty()) {
        return Ok(data.into());
    }
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).ok_or_else(|| anyhow::anyhow!("PILL_NODE_DATA is not set: the node's folder"))?;
    Ok(std::path::Path::new(&home).join(".pill").join("node"))
}

/// The settings the node last had from its hub, read without taking its
/// folder (a node running on it keeps it): none where there is no store yet
/// or it cannot be read.
pub fn stored_settings(data: &std::path::Path) -> Settings {
    let path = data.join("node.sqlite3");
    if !path.is_file() {
        return Settings::default();
    }
    let read = || -> anyhow::Result<Option<String>> {
        let db = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        db.busy_timeout(Duration::from_secs(5))?;
        Ok(rusqlite::OptionalExtension::optional(db.query_row("SELECT value FROM meta WHERE key = 'settings'", [], |row| row.get::<_, String>(0)))?)
    };
    match read() {
        Ok(Some(text)) => serde_json::from_str(&text).unwrap_or_default(),
        _ => Settings::default(),
    }
}

/// The settings pill ships for a harness the CLI signs in.
fn shipped(harness: &str) -> Option<pill_proto::wire::HarnessSettings> {
    let text = match harness {
        "muse" => include_str!("../../../harnesses/muse.json"),
        _ => return None,
    };
    serde_json::from_str(text).ok()
}

/// The settings `harness` signs in with: the hub's, where they name its
/// home; else those pill ships, so it signs in before the node has ever
/// heard from its hub.
pub fn cli_settings(stored: Settings, harness: &str) -> Settings {
    let has_home = crate::settings::for_harness(&stored, harness).is_some_and(|table| table.home.is_some());
    if has_home {
        return stored;
    }
    let mut settings = stored;
    settings.harnesses.retain(|table| table.harness != harness);
    settings.harnesses.extend(shipped(harness));
    settings
}

/// The variables `pill-node sign-in` runs `harness` with: its home's, filled
/// in, as [`sign_in_env`] gives them, but writing none of the files a node
/// keeps (its harnesses' MCP files and skills, `harness-tools.json`,
/// `.skills-partial`), which only the node running on the folder writes. The
/// home's folders are made only where `make` asks (to sign in or out); a
/// look (`--status`) makes nothing. A harness that keeps a sign-in and names
/// no home, or a home with no variables, is refused, as by [`sign_in_env`].
pub fn cli_env(settings: &Settings, harness: &str, paths: &Paths, make: bool) -> anyhow::Result<BTreeMap<String, String>> {
    let table = crate::settings::for_harness(settings, harness).filter(|table| table.home.is_some());
    let Some(table) = table else {
        anyhow::bail!("{harness} would keep its sign-in in your own home folder: its settings name no home inside the node's");
    };
    if make {
        crate::settings::prepare_home(table, paths).map_err(|why| anyhow::anyhow!("{harness}'s home could not be made: {why}"))?;
    }
    let env = crate::settings::home_env(table, paths).map_err(|why| anyhow::anyhow!(why))?;
    anyhow::ensure!(!env.is_empty(), "{harness} would keep its sign-in in your own home folder: its home names no variables");
    Ok(env)
}

/// What Muse's `settings.json` holds in a clean config root: no
/// `endpoint_transport`, so Muse talks to Meta with its own sign-in.
pub const MUSE_CLEAN_SETTINGS: &str = "{\n  \"schema_version\": 1\n}\n";

/// The files of Muse's config root ([`CleanConfig`]) carried into a clean
/// one and back: its login, and the folders it trusts.
const MUSE_CARRIED: &[&str] = &["auth.json", "trust.json"];

/// What a clean config root's name starts with, beside the home's own.
/// Its login is a copy a take-back and a sandbox's sleep look for too
/// ([`crate::grants`]).
pub(crate) const CLEAN_PREFIX: &str = ".config-clean-";

/// Left in a clean config root whose login the node took away as a copy
/// ([`note_swept`]): one gone from it since is no sign-out.
const SWEPT: &str = ".pill-swept";

/// Says in `root`, where it is a clean config root, that the node takes its
/// login away: before it does, as [`CleanConfig::carry_back`] may look at
/// once, in another process (`pill-node sign-in`). Best effort.
pub(crate) fn note_swept(root: &Path) {
    if !root.file_name().is_some_and(|name| name.to_string_lossy().starts_with(CLEAN_PREFIX)) {
        return;
    }
    match write_private(&root.join(SWEPT), b"") {
        Err(why) if why.kind() != std::io::ErrorKind::AlreadyExists => tracing::warn!(root = %root.display(), "a login taken away from Muse Code's clean settings could not be noted there: {why}"),
        _ => {}
    }
}

/// How long a clean config root may be left before it is swept: one a look
/// or sign-in never ended (the node killed, `pill-node sign-in` stopped with
/// Ctrl-C) would keep a copy of a login past its sign-out or revoke. Longer
/// than a device sign-in may wait for its approval (Muse's 15 minutes), so
/// one still waiting is never swept from under it.
pub const CLEAN_CONFIG_MAX_AGE: Duration = Duration::from_secs(30 * 60);

/// How the files Muse changed in a clean config root were carried back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CarryOutcome {
    /// Every change carried back (or none to carry).
    Applied,
    /// These changed in the home's own root meanwhile (a grant, another
    /// Muse), or are the hub's to give (a login while its grant is held, or
    /// one it took back): left as they are there, Muse's change of them
    /// dropped.
    SkippedConcurrent(Vec<&'static str>),
}

/// Removes the clean config roots in `xdg` (a Muse home's `xdg` folder)
/// older than `max_age`: folders named [`CLEAN_PREFIX`]`…` alone, never a
/// link or anything else. How many were removed.
pub fn sweep_stale_clean_configs(xdg: &Path, max_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(xdg) else { return 0 };
    let now = std::time::SystemTime::now();
    let mut swept = 0;
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(CLEAN_PREFIX) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            continue;
        }
        let old = meta.modified().ok().and_then(|at| now.duration_since(at).ok()).is_some_and(|age| age > max_age);
        if old && std::fs::remove_dir_all(entry.path()).is_ok() {
            swept += 1;
        }
    }
    swept
}

/// Sweeps Muse's stale clean config roots in the node's folder
/// ([`sweep_stale_clean_configs`]), as the node starts.
pub fn sweep_muse_clean_configs(paths: &Paths) -> usize {
    paths.harness_home("muse").map_or(0, |home| sweep_stale_clean_configs(&home.join("xdg"), CLEAN_CONFIG_MAX_AGE))
}

/// A config root of Muse's own for an account look or sign-in outside a
/// turn (`pill-node sign-in muse`, its model list): `XDG_CONFIG_HOME` given
/// a short-lived folder beside the home's own (`{home}/xdg/.config-clean-*`)
/// whose `settings.json` names no `endpoint_transport`, so a look never
/// goes through a gateway an API-mode turn left named there, and never
/// writes the `settings.json` a turn running meanwhile reads. Muse's login
/// (`auth.json`, kept in the same root as its settings) and the folders it
/// trusts are carried in, and what Muse changed of them carried back to the
/// home's root as it ends ([`CleanConfig::finish`], else on drop): a login
/// made or renewed is kept, one signed out goes. One the home's root
/// changed meanwhile (a grant, another Muse) is left as that made it. Its
/// data, state and cache stay the home's own; an API key is never given.
/// Nothing leaves the node's folder.
pub struct CleanConfig {
    /// The home's own config root.
    real: PathBuf,
    /// The clean one: removed as it ends.
    clean: PathBuf,
    /// Each carried file as it was carried in (none: not there).
    carried: Vec<(&'static str, Option<Vec<u8>>)>,
    done: bool,
}

impl CleanConfig {
    /// Gives `env` (a Muse home's variables, [`cli_env`]) a clean config
    /// root, and takes any `META_API_KEY` out of it. An error where it names
    /// none to stand in for ([`muse_config_root`]): Muse is not to be run.
    /// Never under [`crate::grants::with_write_lock`], which it takes itself
    /// (as its end does): blocking, so never on the runtime's own threads
    /// ([`CleanLook`]).
    pub fn for_muse(env: &mut BTreeMap<String, String>) -> Result<CleanConfig, String> {
        env.remove("META_API_KEY");
        env.remove("MUSE_WEB_SEARCH_MODE");
        let real = muse_config_root(env)?;
        let parent = real.parent().ok_or_else(|| format!("{} has no folder above it", real.display()))?;
        sweep_stale_clean_configs(parent, CLEAN_CONFIG_MAX_AGE);
        let clean = parent.join(format!("{CLEAN_PREFIX}{}", uuid::Uuid::new_v4().simple()));
        // Made first: a root half made is removed again as it drops.
        let mut made = CleanConfig { real: real.clone(), clean: clean.clone(), carried: Vec::new(), done: false };
        let fail = |why: std::io::Error| format!("Muse's clean settings could not be made at {}: {why}", clean.display());
        make_private_dir(&clean).and_then(|()| make_private_dir(&clean.join("muse"))).map_err(fail)?;
        write_private(&clean.join("muse/settings.json"), MUSE_CLEAN_SETTINGS.as_bytes()).map_err(fail)?;
        // Read and written as one of the grants' writes: a login taken back
        // is either gone before it is read, or its copy here is there for the
        // take-back (or the sandbox's sleep) to find. In this process alone:
        // `pill-node sign-in muse` runs beside the node with a lock of its
        // own, so a copy it makes as the node takes the login back may be
        // left till it ends. `made` is dropped, which takes the lock too,
        // only once it is let go.
        crate::grants::with_write_lock(|| -> std::io::Result<()> {
            for name in MUSE_CARRIED {
                let had = read_if_there(&real.join("muse").join(name))?;
                if let Some(body) = &had {
                    write_private(&clean.join("muse").join(name), body)?;
                }
                made.carried.push((name, had));
            }
            Ok(())
        })
        .map_err(fail)?;
        env.insert("XDG_CONFIG_HOME".into(), clean.to_string_lossy().into_owned());
        Ok(made)
    }

    /// The clean config root given in its stead.
    pub fn path(&self) -> &Path {
        &self.clean
    }

    /// Carries back what Muse changed of the carried files, where the home's
    /// root still holds them as they were carried in, and removes the clean
    /// root: whether each change was carried back, or one was dropped as the
    /// home's own changed meanwhile ([`CarryOutcome`]). An error where
    /// something could not be carried back.
    pub fn finish(mut self) -> Result<CarryOutcome, String> {
        self.end()
    }

    fn end(&mut self) -> Result<CarryOutcome, String> {
        if std::mem::replace(&mut self.done, true) {
            return Ok(CarryOutcome::Applied);
        }
        // Compared and replaced as one of the grants' writes: a grant never
        // lands between the look at the home's file and its replacing.
        let (failed, skipped) = crate::grants::with_write_lock(|| self.carry_back());
        let _ = std::fs::remove_dir_all(&self.clean);
        if !failed.is_empty() {
            return Err(format!("Muse's sign-in could not be kept in {}: {}", self.real.join("muse").display(), failed.join("; ")));
        }
        Ok(if skipped.is_empty() { CarryOutcome::Applied } else { CarryOutcome::SkippedConcurrent(skipped) })
    }

    /// Each carried file Muse changed, put in the home's root unless that
    /// changed meanwhile: why each one failed, and those left as the home's.
    /// Never a login the hub took back, one over a grant of the hub's still
    /// held, or one that cannot be read; nor is one the node took away from
    /// the clean root ([`note_swept`]) taken for a sign-out. Under
    /// [`crate::grants::with_write_lock`].
    fn carry_back(&self) -> (Vec<String>, Vec<&'static str>) {
        let mut failed = Vec::new();
        let mut skipped = Vec::new();
        for (name, before) in &self.carried {
            let now = match read_if_there(&self.clean.join("muse").join(name)) {
                Ok(now) => now,
                Err(why) => {
                    failed.push(format!("{name}: {why}"));
                    continue;
                }
            };
            if now == *before {
                continue;
            }
            let home = self.real.join("muse").join(name);
            // Changed in the home's root meanwhile: that stands.
            if read_if_there(&home).ok().as_ref() != Some(before) {
                tracing::warn!(file = %name, "Muse Code's file changed in its home meanwhile: left as it is there");
                skipped.push(*name);
                continue;
            }
            // `<data>/homes/<muse>/xdg/config`: on Windows the threads' own
            // configuration folders link the login by hard links, which
            // are pointed at the new one, or go with it.
            let muse = self.real.ancestors().nth(2).unwrap_or(&self.real);
            let paths = Paths::new(muse.ancestors().nth(2).unwrap_or(muse));
            if *name == "auth.json" {
                let harness = muse.file_name().and_then(|name| name.to_str()).unwrap_or("muse");
                let hubs = match &now {
                    Some(body) => std::str::from_utf8(body).map_or(true, |text| crate::grants::is_taken_back(&paths, harness, text)) || crate::grants::holds_non_renewable_grant(&paths, harness),
                    None => std::fs::symlink_metadata(self.clean.join(SWEPT)).is_ok(),
                };
                if hubs {
                    tracing::warn!("Muse Code's login in its clean settings is the hub's, or was taken away there: its home's is left as it is");
                    skipped.push(*name);
                    continue;
                }
            }
            let said = |why: std::io::Error| why.to_string();
            let carried = match now {
                Some(body) => make_private_dir(&self.real.join("muse")).map_err(said).and_then(|()| crate::settings::replace_shared(&paths, muse, &home, || replace_private(&home, &body).map_err(said))),
                None => {
                    // The login itself goes whatever comes of its links.
                    let _ = crate::settings::unlink_shared(&paths, muse, &home);
                    let gone = std::fs::remove_file(&home).or_else(|why| if why.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(why) }).map_err(said);
                    // Again now it is gone: `pill-node sign-in` runs beside
                    // the node, whose lock is its own, and a run it began in
                    // between may have linked the login once more.
                    gone.and(crate::settings::unlink_shared(&paths, muse, &home))
                }
            };
            if let Err(why) = carried {
                failed.push(format!("{name}: {why}"));
            }
        }
        (failed, skipped)
    }
}

impl Drop for CleanConfig {
    fn drop(&mut self) {
        log_carried(self.end());
    }
}

/// What came of a carry-back nobody is told of, said in the log.
fn log_carried(came: Result<CarryOutcome, String>) {
    match came {
        Ok(CarryOutcome::Applied) => {}
        Ok(CarryOutcome::SkippedConcurrent(files)) => tracing::warn!(?files, "Muse Code's files changed in its home meanwhile: left as they are there"),
        Err(why) => tracing::warn!("{why}"),
    }
}

/// What came of a carry-back done on another thread, for whoever waits on
/// it: told to them alone ([`Carried::told`]), or, where they were given up
/// before that, said in the log as it is dropped. Never both.
struct Carried(Option<Result<CarryOutcome, String>>);

impl Carried {
    fn told(mut self) -> Result<CarryOutcome, String> {
        self.0.take().unwrap_or(Ok(CarryOutcome::Applied))
    }
}

impl Drop for Carried {
    fn drop(&mut self) {
        if let Some(came) = self.0.take() {
            log_carried(came);
        }
    }
}

/// A [`CleanConfig`] held by a task: made and ended off the runtime's own
/// threads, as each waits on the grants' write lock (B127), however the task
/// ends. One dropped part way (its turn stopped, its look given up) still
/// has its files carried back and its folder removed, by a thread that may
/// block; at once, here, where no runtime is left to give it one.
pub(crate) struct CleanLook(Option<CleanConfig>);

impl CleanLook {
    /// [`CleanConfig::for_muse`]: `env` given back with it, as changed.
    pub(crate) async fn for_muse(mut env: BTreeMap<String, String>) -> Result<(CleanLook, BTreeMap<String, String>), String> {
        // Held as a look from the start: one made after its task was given
        // up is dropped wherever that leaves it.
        tokio::task::spawn_blocking(move || CleanConfig::for_muse(&mut env).map(|clean| (CleanLook(Some(clean)), env)))
            .await
            .map_err(|why| format!("Muse's clean settings could not be made: {why}"))?
    }

    /// [`CleanConfig::finish`]. Given up part way, it is carried back all
    /// the same, and what came of it is said in the log ([`Carried`]).
    async fn finish(mut self) -> Result<CarryOutcome, String> {
        let Some(clean) = self.0.take() else { return Ok(CarryOutcome::Applied) };
        tokio::task::spawn_blocking(move || Carried(Some(clean.finish()))).await.map_err(|why| format!("Muse's sign-in could not be kept: {why}"))?.told()
    }

    /// Ends one for a look that goes on whatever it is told (a model list, a
    /// lane check): said in the log alone, as a [`CleanConfig`] dropped is.
    pub(crate) async fn end(self) {
        log_carried(self.finish().await);
    }
}

impl Drop for CleanLook {
    fn drop(&mut self) {
        let Some(clean) = self.0.take() else { return };
        // A runtime shutting down drops the closure instead, and the root
        // with it: ended all the same.
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(move || drop(clean))),
            Err(_) => drop(clean),
        }
    }
}

fn read_if_there(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(body) => Ok(Some(body)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    }
}

fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a new file only its owner reads.
fn write_private(path: &Path, body: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(body)
}

/// Puts `body` at `path` whole (never seen half written), only its owner
/// reading it.
fn replace_private(path: &Path, body: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let part = path.with_file_name(format!(".{name}.pill-{}", uuid::Uuid::new_v4().simple()));
    write_private(&part, body)?;
    std::fs::rename(&part, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// `pill-node sign-in`: signs a harness in (or says who it is signed in as,
/// or signs it out) in its own home inside the node's folder, as its turns
/// run with it. Never the person's own sign-in: nothing is copied or linked
/// from their home, and the harness keeps what it is given where it keeps
/// it. Runs beside a node running on the same folder, writing none of its
/// files ([`cli_env`]) but the defaults Muse's `settings.json`, already
/// there, lacks to start ([`heal_before_run`]). Every outcome names the home it was in, as the node
/// a turn runs on may keep its folder elsewhere (`PILL_NODE_DATA`).
pub async fn cli(cli: Cli, data: &std::path::Path) -> anyhow::Result<()> {
    let paths = Paths::new(data);
    if !data.join("node.sqlite3").is_file() {
        eprintln!(
            "pill-node: no node has run from {} yet (no node.sqlite3 there). If your node keeps its folder elsewhere, set PILL_NODE_DATA to it. Until then, the settings pill ships are used.",
            data.display()
        );
    }
    let home = paths.harness_home(&cli.harness).map_err(|why| anyhow::anyhow!(why))?;
    let at = home.display();
    // A look at a home never made: not signed in, said without running the
    // harness (which would make its folders) or anything else.
    if cli.action == CliAction::Status && !home.exists() {
        println!("Muse is not signed in (home: {at}). Run `pill-node sign-in muse`.");
        return Ok(());
    }
    let settings = cli_settings(stored_settings(data), &cli.harness);
    let table = crate::settings::for_harness(&settings, &cli.harness).ok_or_else(|| anyhow::anyhow!("{} has no settings", cli.harness))?;
    let setup = table.setup.as_ref().ok_or_else(|| anyhow::anyhow!("{}'s settings name no command", cli.harness))?;
    // Found before anything is made in the node's folder.
    let exe = crate::setup::find(setup).ok_or_else(|| anyhow::anyhow!("{} is not installed on this machine: add it in Settings, Harnesses, then sign in again", cli.harness))?;
    let env = cli_env(&settings, &cli.harness, &paths, cli.action != CliAction::Status)?;
    // Muse's `settings.json` already there, given what it lacks to start
    // (never made where it is not there).
    heal_before_run(&settings, &cli.harness, &paths).await.map_err(anyhow::Error::msg)?;
    if cli.action != CliAction::Status && hub_granted(&paths, &cli.harness) {
        anyhow::bail!("{HUB_GRANTED} (home: {at})");
    }
    // Its own config root for the look or sign-in: never the gateway an
    // API-mode turn left in `settings.json`, never that file rewritten
    // under a turn running now. Its login carried back as it ends.
    // A sign-in or sign-out is said done only once it is kept in the home:
    // never where the home's login changed meanwhile and Muse's was dropped.
    let (clean, env) = CleanLook::for_muse(env).await.map_err(anyhow::Error::msg)?;
    let done = cli_account(&cli, &exe, &env, &at.to_string()).await;
    let kept = clean.finish().await.map_err(anyhow::Error::msg);
    let said = done?;
    match kept? {
        CarryOutcome::SkippedConcurrent(files) if cli.action != CliAction::Status && files.contains(&"auth.json") => {
            let what = if cli.action == CliAction::Logout { "signed out" } else { "signed in" };
            anyhow::bail!("Muse was {what}, but this was not kept: its login in its home changed meanwhile, or is the hub's to give (a grant held, or one taken back). Run `pill-node sign-in muse --status` to see how it stands (home: {at})");
        }
        _ => {}
    }
    println!("{said}");
    Ok(())
}

/// What `pill-node sign-in` asked of Muse, run with `env`: the line that
/// says how it ended, said once it is kept ([`cli`]).
async fn cli_account(cli: &Cli, exe: &Path, env: &BTreeMap<String, String>, at: &str) -> anyhow::Result<String> {
    use zeron_harness::muse::account;
    let said = |who: &account::MuseAccount| match &who.label {
        Some(label) => format!("signed in as {label}"),
        None => "signed in".to_owned(),
    };
    Ok(match cli.action {
        CliAction::Status => {
            let who = account::read(exe, env).await?;
            if who.signed_in() {
                format!("Muse is {} (home: {at}).", said(&who))
            } else {
                format!("Muse is not signed in (home: {at}). Run `pill-node sign-in muse`.")
            }
        }
        CliAction::Logout => {
            let who = account::logout(exe, env).await?;
            anyhow::ensure!(!who.signed_in(), "Muse is still {} (home: {at})", said(&who));
            format!("Muse is signed out (home: {at}).")
        }
        CliAction::SignIn => {
            let who = account::read(exe, env).await?;
            if who.signed_in() {
                return Ok(format!("Muse is already {} (home: {at}). Sign out first with `pill-node sign-in muse --logout`.", said(&who)));
            }
            let login = account::start_device_login(exe, env).await?;
            println!("Open {} and enter the code {}", login.verification_url, login.user_code);
            println!("Waiting for you to approve it...");
            let who = login.finish().await.map_err(|why| anyhow::anyhow!(why))?;
            format!("Muse is {} (home: {at}).", said(&who))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::HarnessSettings;
    use std::path::Path;

    fn antigravity() -> HarnessSettings {
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/antigravity.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn antigravity_signs_in_at_its_home_inside_the_node_without_a_restart_and_never_at_the_persons() {
        let dir = std::env::temp_dir().join(format!("pill-signin-{}", uuid::Uuid::new_v4()));
        let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let names = ["GEMINI_HOME", "SSH_CONNECTION", "AGY_ACP_FORCE_FILE_STORAGE", "AGY_CLI_DISABLE_AUTO_UPDATE"];
        let before: Vec<Option<std::ffi::OsString>> = names.iter().map(std::env::var_os).collect();
        // Settings that name its home, arrived just now: no restart needed.
        let settings = Settings { harnesses: vec![antigravity()], ..Settings::default() };
        let env = sign_in_env(&settings, "antigravity", &paths).unwrap();
        let home = dir.join("node/homes/antigravity");
        assert_eq!(Path::new(&env["GEMINI_HOME"]), home.join(".gemini"));
        assert_eq!(env["SSH_CONNECTION"], "127.0.0.1 0 127.0.0.1 0", "agy keeps each home's sign-in apart");
        assert_eq!(env["AGY_ACP_FORCE_FILE_STORAGE"], "1");
        assert!(home.join(".gemini").is_dir(), "its folder is made first");
        assert!(!dir.join("realhome").exists());
        // It signs in with its account's method, even where a run through
        // the gateway left the settings of its gateway sign-in.
        let saved = home.join(".gemini/antigravity-acp/settings.json");
        let method = || serde_json::from_str::<Value>(&std::fs::read_to_string(&saved).unwrap()).unwrap()["auth"]["type"].as_str().unwrap().to_owned();
        assert_eq!(method(), "oauth-personal");
        std::fs::write(&saved, "{\"auth\":{\"type\":\"gateway\"}}\n").unwrap();
        sign_in_env(&settings, "antigravity", &paths).unwrap();
        assert_eq!(method(), "oauth-personal");
        // The node's own process is as it was.
        let after: Vec<Option<std::ffi::OsString>> = names.iter().map(std::env::var_os).collect();
        assert_eq!(before, after);
        // No home named: refused, never signed in to ~/.gemini.
        let mut bare = antigravity();
        bare.home = None;
        let err = sign_in_env(&Settings { harnesses: vec![bare], ..Settings::default() }, "antigravity", &paths).unwrap_err();
        assert!(err.to_string().contains("own home folder"), "{err}");
        let err = sign_in_env(&Settings::default(), "antigravity", &paths).unwrap_err();
        assert!(err.to_string().contains("own home folder"), "{err}");
        // A harness that keeps no sign-in of its own: nothing to add.
        assert!(sign_in_env(&Settings::default(), "another", &paths).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_sign_in_command_takes_muse_and_one_action() {
        let args = |list: &[&str]| cli_args(list.iter().map(|a| (*a).to_owned()));
        assert_eq!(args(&["muse"]).unwrap(), Cli { harness: "muse".into(), action: CliAction::SignIn });
        assert_eq!(args(&["Muse Code"]).unwrap().harness, "muse");
        assert_eq!(args(&["muse", "--status"]).unwrap().action, CliAction::Status);
        assert_eq!(args(&["--logout", "muse"]).unwrap().action, CliAction::Logout);
        for wrong in [&[][..], &["muse", "--status", "--logout"], &["muse", "codex"], &["muse", "--force"], &["codex"], &["claude-code"]] {
            let err = args(wrong).unwrap_err().to_string();
            assert!(err.contains(CLI_USAGE), "{wrong:?}: {err}");
        }
    }

    #[test]
    fn the_sign_in_command_says_its_usage_when_asked_and_names_the_nodes_folder() {
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        assert!(wants_help(&args(&["-h"])) && wants_help(&args(&["muse", "--help"])));
        assert!(!wants_help(&args(&["muse", "--status"])));
        assert!(CLI_USAGE.contains("PILL_NODE_DATA"));
    }

    /// The command beside a running node writes none of the node's own
    /// files: `harness-tools.json` is left as it is (and never made), and a
    /// look makes not even the harness's home.
    #[test]
    fn the_sign_in_commands_env_writes_none_of_the_nodes_files() {
        let dir = std::env::temp_dir().join(format!("pill-signin-cli-env-{}", uuid::Uuid::new_v4()));
        let data = dir.join("node");
        let paths = Paths::with_home(&data, dir.join("realhome"));
        let settings = cli_settings(Settings::default(), "muse");
        // A look: the variables, and nothing made.
        let env = cli_env(&settings, "muse", &paths, false).unwrap();
        assert_eq!(Path::new(&env["XDG_CONFIG_HOME"]), data.join("homes/muse/xdg/config"));
        assert_eq!(env["TBH_CREDENTIAL_BACKEND"], "file");
        assert!(!data.exists(), "a look makes nothing in the node's folder");
        // Signing in: its home's folders, and none of the node's files.
        let env_made = cli_env(&settings, "muse", &paths, true).unwrap();
        assert_eq!(env_made, env);
        assert!(data.join("homes/muse/xdg/config/muse/skills").is_dir());
        assert!(!data.join("harness-tools.json").exists(), "never made");
        assert!(!data.join(".skills-partial").exists());
        // One the node keeps is left exactly as it is.
        let record = data.join("harness-tools.json");
        std::fs::write(&record, "{\"kept\":true}").unwrap();
        let before = std::fs::metadata(&record).unwrap().modified().unwrap();
        cli_env(&settings, "muse", &paths, true).unwrap();
        cli_env(&settings, "muse", &paths, false).unwrap();
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "{\"kept\":true}");
        assert_eq!(std::fs::metadata(&record).unwrap().modified().unwrap(), before);
        assert!(!dir.join("realhome/.config/muse").exists());
        // No home named: refused, as by `sign_in_env`.
        let mut bare = muse();
        bare.home = None;
        let err = cli_env(&Settings { harnesses: vec![bare], ..Settings::default() }, "muse", &paths, true).unwrap_err();
        assert!(err.to_string().contains("own home folder"), "{err}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A look at a home never made says not signed in and runs nothing: no
    /// harness (Muse is not even looked for) and no folder made.
    #[tokio::test]
    async fn a_look_at_a_home_never_made_makes_nothing() {
        let dir = std::env::temp_dir().join(format!("pill-signin-cli-look-{}", uuid::Uuid::new_v4()));
        let data = dir.join("node");
        cli(Cli { harness: "muse".into(), action: CliAction::Status }, &data).await.unwrap();
        assert!(!data.exists(), "nothing made in the node's folder");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_sign_in_command_uses_the_hubs_settings_else_those_pill_ships() {
        let dir = std::env::temp_dir().join(format!("pill-signin-cli-{}", uuid::Uuid::new_v4()));
        // No store yet: what pill ships, which names its home inside the node.
        assert_eq!(stored_settings(&dir), Settings::default());
        let settings = cli_settings(stored_settings(&dir), "muse");
        let table = crate::settings::for_harness(&settings, "muse").expect("shipped");
        assert_eq!(table, &muse());
        let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let env = sign_in_env(&settings, "muse", &paths).unwrap();
        assert_eq!(Path::new(&env["XDG_CONFIG_HOME"]), dir.join("node/homes/muse/xdg/config"));
        assert!(!dir.join("realhome").exists(), "never the person's ~/.config/muse");
        // The hub's, kept in the node's store, read while a node holds it.
        let mut theirs = muse();
        theirs.env.insert("FROM_THE_HUB".into(), "1".into());
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        store.set_meta("settings", &serde_json::to_string(&Settings { harnesses: vec![theirs.clone()], ..Settings::default() }).unwrap()).unwrap();
        let read = cli_settings(stored_settings(&dir), "muse");
        assert_eq!(crate::settings::for_harness(&read, "muse"), Some(&theirs));
        drop(store);
        // The hub's with no home: what pill ships instead.
        let mut bare = muse();
        bare.home = None;
        let fixed = cli_settings(Settings { harnesses: vec![bare], ..Settings::default() }, "muse");
        assert_eq!(fixed.harnesses, vec![muse()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn muse() -> HarnessSettings {
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/muse.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// The lane check fails a turn only on what Muse says: no sign-in at
    /// all, or one of the machine's own, each in its own words; the key's
    /// lane is kept as seen; no answer lets the turn go on, kept as nothing.
    #[test]
    fn the_lane_check_fails_only_on_what_muse_says() {
        let home = std::env::temp_dir().join(format!("pill-lane-{}", uuid::Uuid::new_v4()));
        let now = Instant::now();
        assert!(lane_verdict_at(&home, "d1", LaneRead::Failed("spawn failed".into()), now).is_ok());
        assert!(!lane_seen_at(&home, "d1", now), "no answer is not kept");
        let none = lane_verdict_at(&home, "d1", LaneRead::State("loggedOut".into()), now).unwrap_err();
        assert!(none.contains("no sign-in at all"), "{none}");
        let own = lane_verdict_at(&home, "d1", LaneRead::State("accountLogin".into()), now).unwrap_err();
        assert!(own.contains("a sign-in of its own (accountLogin)") && own.contains("sign it out"), "{own}");
        assert!(!lane_seen_at(&home, "d1", now));
        assert!(lane_verdict_at(&home, "d1", LaneRead::State("apiKey".into()), now).is_ok());
        assert!(lane_seen_at(&home, "d1", now) && !lane_seen_at(&home, "d2", now), "kept for that key alone");
        assert!(lane_seen_at(&home, "d1", now + LANE_SKIP_FOR * 100), "seen read is kept for good");
    }

    /// A Muse that does not answer in time is not asked about that key
    /// again for [`LANE_SKIP_FOR`], so a hang does not hold every turn;
    /// another key, or the window over, is asked about again; a key seen
    /// read after is kept for good.
    #[test]
    fn a_lane_check_that_timed_out_skips_that_key_for_a_while() {
        let home = std::env::temp_dir().join(format!("pill-lane-skip-{}", uuid::Uuid::new_v4()));
        let now = Instant::now();
        let hung = || LaneRead::TimedOut("Muse did not answer within 20 s".into());
        assert!(lane_verdict_at(&home, "d1", hung(), now).is_ok());
        assert!(lane_seen_at(&home, "d1", now));
        assert!(lane_seen_at(&home, "d1", now + LANE_SKIP_FOR - Duration::from_millis(1)));
        assert!(!lane_seen_at(&home, "d1", now + LANE_SKIP_FOR), "the window ends");
        assert!(!lane_seen_at(&home, "d2", now), "another key is asked about at once");
        // A failure that is not a hang is never kept, and leaves no window.
        let other = std::env::temp_dir().join(format!("pill-lane-fail-{}", uuid::Uuid::new_v4()));
        assert!(lane_verdict_at(&other, "d1", LaneRead::Failed("spawn failed".into()), now).is_ok());
        assert!(!lane_seen_at(&other, "d1", now));
        // Seen read later: kept for good.
        assert!(lane_verdict_at(&home, "d1", LaneRead::State("apiKey".into()), now).is_ok());
        assert!(lane_seen_at(&home, "d1", now + LANE_SKIP_FOR * 100));
        // A new key timing out replaces the mark, for that key alone.
        assert!(lane_verdict_at(&home, "d2", hung(), now).is_ok());
        assert!(lane_seen_at(&home, "d2", now) && !lane_seen_at(&home, "d1", now));
    }

    /// How long the grants' write lock is held against what is not to wait
    /// for it on the runtime's one thread, and how soon that must go on.
    const LOCK_HELD: Duration = Duration::from_secs(20);
    const GOES_ON_WITHIN: Duration = Duration::from_secs(10);

    /// A clean config root is made, ended and dropped off the runtime's
    /// threads: a grant being written holds none of them back, and its files
    /// are carried back all the same once it is.
    #[tokio::test]
    async fn a_clean_config_waits_on_a_grants_write_off_the_runtime() {
        let (dir, _) = api_mode_home("off-runtime");
        let auth = dir.join("xdg/config/muse/auth.json");
        std::fs::write(&auth, r#"{"label":"a"}"#).unwrap();
        let goes_on = |began: Instant| assert!(began.elapsed() < GOES_ON_WITHIN, "the runtime waited on the lock");

        let (began, lock) = (Instant::now(), crate::grants::write_lock_held_elsewhere(LOCK_HELD));
        let made = tokio::spawn(CleanLook::for_muse(env_of(&dir)));
        tokio::time::sleep(Duration::from_millis(100)).await;
        goes_on(began);
        assert!(!made.is_finished(), "made once the lock is let go");
        drop(lock);
        let (look, env) = made.await.unwrap().unwrap();
        let root = look.0.as_ref().unwrap().path().to_path_buf();
        assert_eq!(env["XDG_CONFIG_HOME"], root.to_string_lossy());

        std::fs::write(root.join("muse/auth.json"), r#"{"label":"b"}"#).unwrap();
        let (began, lock) = (Instant::now(), crate::grants::write_lock_held_elsewhere(LOCK_HELD));
        let ended = tokio::spawn(look.finish());
        tokio::time::sleep(Duration::from_millis(100)).await;
        goes_on(began);
        assert!(!ended.is_finished() && std::fs::read_to_string(&auth).unwrap().contains("\"a\""));
        drop(lock);
        assert_eq!(ended.await.unwrap(), Ok(CarryOutcome::Applied));
        assert!(std::fs::read_to_string(&auth).unwrap().contains("\"b\"") && !root.exists());

        // Its task given up part way.
        let (look, _) = CleanLook::for_muse(env_of(&dir)).await.unwrap();
        let root = look.0.as_ref().unwrap().path().to_path_buf();
        std::fs::write(root.join("muse/auth.json"), r#"{"label":"c"}"#).unwrap();
        let given_up = tokio::spawn(async move {
            let _look = look;
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        let (began, lock) = (Instant::now(), crate::grants::write_lock_held_elsewhere(LOCK_HELD));
        given_up.abort();
        assert!(given_up.await.unwrap_err().is_cancelled());
        goes_on(began);
        drop(lock);
        while root.exists() {
            goes_on(began);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(std::fs::read_to_string(&auth).unwrap().contains("\"c\""), "carried back all the same");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The warnings logged on this thread, and on those of a runtime
    /// [`Heard::runtime`] makes.
    #[derive(Clone, Default)]
    struct Heard(Arc<Mutex<Vec<String>>>);

    impl Heard {
        fn said(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }

        /// One thread, and those that may block, each heard.
        fn runtime(&self) -> tokio::runtime::Runtime {
            let heard = self.clone();
            let hear = move || std::mem::forget(crate::test_log::listen(heard.clone()));
            tokio::runtime::Builder::new_current_thread().enable_all().on_thread_start(hear).build().unwrap()
        }
    }

    impl tracing::Subscriber for Heard {
        fn enabled(&self, of: &tracing::Metadata<'_>) -> bool {
            *of.level() <= tracing::Level::WARN
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Line(String);
            impl tracing::field::Visit for Line {
                fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                    self.0.push_str(&format!("{field}={value:?} "));
                }
            }
            let mut line = Line(String::new());
            event.record(&mut line);
            self.0.lock().unwrap().push(line.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// A carry-back that fails is said once: to whoever waits on it, or in
    /// the log where they were given up while it ran, or once it had ended
    /// and before they were told.
    #[test]
    fn a_carry_back_that_fails_is_told_or_logged_and_never_both() {
        const WHY: &str = "Muse's sign-in could not be kept";
        let heard = Heard::default();
        let _here = crate::test_log::listen(heard.clone());
        let runtime = heard.runtime();
        // A folder where the clean root's login is: nothing to read back.
        let failing = |tag: &str| {
            let (dir, _) = api_mode_home(tag);
            let (look, _) = runtime.block_on(CleanLook::for_muse(env_of(&dir))).unwrap();
            let root = look.0.as_ref().unwrap().path().to_path_buf();
            let _ = std::fs::remove_file(root.join("muse/auth.json"));
            std::fs::create_dir(root.join("muse/auth.json")).unwrap();
            (dir, root, look)
        };
        let until = |done: &dyn Fn() -> bool| {
            let began = Instant::now();
            while !done() {
                assert!(began.elapsed() < GOES_ON_WITHIN, "never done: {:?}", heard.said());
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        let (dir, root, look) = failing("told");
        let why = runtime.block_on(look.finish()).unwrap_err();
        assert!(why.starts_with(WHY) && !root.exists(), "{why}");
        assert_eq!(heard.said(), Vec::<String>::new(), "told, so not logged");
        let _ = std::fs::remove_dir_all(dir);

        for ended_first in [false, true] {
            let (dir, root, look) = failing("given-up");
            let lock = crate::grants::write_lock_held_elsewhere(LOCK_HELD);
            let mut waiting = Box::pin(look.finish());
            // Begun, and waiting on the lock.
            runtime.block_on(async { assert!(futures::poll!(waiting.as_mut()).is_pending()) });
            if ended_first {
                drop(lock);
                until(&|| !root.exists());
                // Its thread's last step, once the root is gone.
                std::thread::sleep(Duration::from_millis(100));
                assert_eq!(heard.said(), Vec::<String>::new(), "someone still waits on it");
                drop(waiting);
            } else {
                drop(waiting);
                drop(lock);
            }
            until(&|| !heard.said().is_empty());
            runtime.block_on(async { tokio::time::sleep(Duration::from_millis(50)).await });
            let said = std::mem::take(&mut *heard.0.lock().unwrap());
            assert!(said.len() == 1 && said[0].contains(WHY), "ended first {ended_first}: {said:?}");
            assert!(!root.exists());
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// With no runtime left to end it on, one ends as it is dropped.
    #[test]
    fn a_clean_config_dropped_with_no_runtime_ends_at_once() {
        let (dir, _) = api_mode_home("no-runtime");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (look, _) = runtime.block_on(CleanLook::for_muse(env_of(&dir))).unwrap();
        let root = look.0.as_ref().unwrap().path().to_path_buf();
        drop(runtime);
        assert!(root.is_dir());
        drop(look);
        assert!(!root.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A turn's lane check waits on a grant's write the same way.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_lane_check_waits_on_a_grants_write_off_the_runtime() {
        let app = App::new("lane-lock");
        std::fs::create_dir_all(app.config()).unwrap();
        let (settings, paths) = (app.settings.clone(), app.paths.clone());
        let (began, lock) = (Instant::now(), crate::grants::write_lock_held_elsewhere(LOCK_HELD));
        let read = tokio::spawn(async move { read_lane(&settings, &paths, "muse").await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(began.elapsed() < GOES_ON_WITHIN, "the runtime waited on the lock");
        assert!(!read.is_finished());
        drop(lock);
        assert_eq!(read.await.unwrap(), Some(LaneRead::State("loggedOut".to_owned())));
    }

    /// A settings file is healed off the runtime's threads: whatever is asked
    /// of Muse waits on another write of the harnesses' tools without holding
    /// the runtime back, and Muse runs once it is healed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_heal_waits_on_the_tools_write_off_the_runtime() {
        for asked in ["status", "start", "cancel", "logout", "lane", "command"] {
            let app = App::new(&format!("heal-lock-{asked}"));
            std::fs::create_dir_all(app.config()).unwrap();
            let file = app.config().join("settings.json");
            std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
            let store = crate::store::Store::open(&app.data.join("node.sqlite3")).unwrap();
            store.set_meta("settings", &serde_json::to_string(&app.settings).unwrap()).unwrap();
            drop(store);
            let (settings, paths, data, logins) = (app.settings.clone(), app.paths.clone(), app.data.clone(), app.logins.clone());
            let order = |action| HarnessSignInOrder { id: String::new(), harness: "muse".into(), action };
            let (began, lock) = (Instant::now(), crate::harness_tools::write_lock_held_elsewhere(LOCK_HELD));
            let ran = tokio::spawn(async move {
                let action = match asked {
                    "lane" => return drop(read_lane(&settings, &paths, "muse").await),
                    "command" => return cli(Cli { harness: "muse".into(), action: CliAction::Status }, &data).await.unwrap(),
                    "status" => HarnessSignInAction::Status,
                    "start" => HarnessSignInAction::Start,
                    "cancel" => HarnessSignInAction::Cancel,
                    _ => HarnessSignInAction::Logout,
                };
                let frame = harness_sign_in(&logins, &settings, &paths, order(action)).await;
                assert_eq!(frame.error, None, "{asked}");
            });
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(began.elapsed() < GOES_ON_WITHIN, "{asked}: the runtime waited on the lock");
            assert!(!ran.is_finished() && app.runs().is_empty(), "{asked}: Muse waits for its heal");
            drop(lock);
            ran.await.unwrap();
            assert_eq!(read_json(&file)["schema_version"], json!(1), "{asked}");
            assert!(!app.runs().is_empty(), "{asked}: Muse ran");
        }
    }

    /// One given up while it waits still heals the file whole.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_heal_given_up_part_way_is_still_done() {
        let app = App::new("heal-given-up");
        std::fs::create_dir_all(app.config()).unwrap();
        let file = app.config().join("settings.json");
        std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
        let (settings, paths) = (app.settings.clone(), app.paths.clone());
        let (began, lock) = (Instant::now(), crate::harness_tools::write_lock_held_elsewhere(LOCK_HELD));
        let healing = tokio::spawn(async move { heal_before_run(&settings, "muse", &paths).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        healing.abort();
        assert!(healing.await.unwrap_err().is_cancelled());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SETTINGS_WITHOUT_SCHEMA);
        drop(lock);
        while read_json(&file)["schema_version"] != json!(1) {
            assert!(began.elapsed() < GOES_ON_WITHIN);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(read_json(&file)["mcpServers"]["mine"]["command"], json!("my-own-mcp"));
    }

    /// A heal that fails is said once: to whoever waits on it, or in the log
    /// where they were given up while it ran, or once it had ended and before
    /// they were told.
    #[cfg(unix)]
    #[test]
    fn a_heal_that_fails_is_told_or_logged_and_never_both() {
        const WHY: &str = "muse's settings file could not be brought up to date";
        let heard = Heard::default();
        let _here = crate::test_log::listen(heard.clone());
        let runtime = heard.runtime();
        // A folder where the settings file is: nothing to read.
        let app = App::new("heal-fails");
        std::fs::create_dir_all(app.config().join("settings.json")).unwrap();

        let why = runtime.block_on(heal_before_run(&app.settings, "muse", &app.paths)).unwrap_err();
        assert!(why.starts_with(WHY), "{why}");
        assert_eq!(heard.said(), Vec::<String>::new(), "told, so not logged");

        for ended_first in [false, true] {
            let lock = crate::harness_tools::write_lock_held_elsewhere(LOCK_HELD);
            let mut waiting = Box::pin(heal_before_run(&app.settings, "muse", &app.paths));
            // Begun, and waiting on the lock.
            runtime.block_on(async { assert!(futures::poll!(waiting.as_mut()).is_pending()) });
            if ended_first {
                drop(lock);
                std::thread::sleep(Duration::from_millis(200));
                assert_eq!(heard.said(), Vec::<String>::new(), "someone still waits on it");
                drop(waiting);
            } else {
                drop(waiting);
                drop(lock);
            }
            let began = Instant::now();
            while heard.said().is_empty() {
                assert!(began.elapsed() < GOES_ON_WITHIN, "ended first {ended_first}: never said");
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(50));
            let said = std::mem::take(&mut *heard.0.lock().unwrap());
            assert!(said.len() == 1 && said[0].contains(WHY), "ended first {ended_first}: {said:?}");
        }
    }

    /// Through Muse itself (the stand-in): a home with no key reads no
    /// sign-in, one with a login of its own reads that; each fails the turn.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_lane_check_asks_muse_in_the_harness_home() {
        let app = App::new("lane");
        std::fs::create_dir_all(app.config()).unwrap();
        assert_eq!(read_lane(&app.settings, &app.paths, "muse").await, Some(LaneRead::State("loggedOut".to_owned())), "runs: {:?}", app.runs());
        let none = verify_granted_lane(&app.settings, &app.paths, "Muse Code", "d1").await.unwrap_err();
        assert!(none.contains("no sign-in at all"), "{none}");
        // A login of the machine's own, as the stand-in keeps one.
        std::fs::write(app.config().join("auth.json"), "{\"label\":\"a@example.com\"}").unwrap();
        assert_eq!(read_lane(&app.settings, &app.paths, "muse").await, Some(LaneRead::State("accountLogin".to_owned())));
        let own = verify_granted_lane(&app.settings, &app.paths, "muse", "d1").await.unwrap_err();
        assert!(own.contains("of its own"), "{own}");
    }

    /// The lane check after a grant runs Muse in a clean config root of its
    /// own: the granted login read there, never the gateway an API-mode turn
    /// left named in `settings.json` (which it leaves as it was), and the
    /// clean root gone after.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_lane_check_reads_the_grant_whatever_an_api_mode_turn_left() {
        let app = App::new("lane-api-mode");
        std::fs::create_dir_all(app.config()).unwrap();
        let api_mode = "{\n  \"schema_version\": 1,\n  \"endpoint_transport\": {\n    \"base_url\": \"http://127.0.0.1:9/gw/v1\",\n    \"auth\": \"bearer\"\n  }\n}\n";
        std::fs::write(app.config().join("settings.json"), api_mode).unwrap();
        std::fs::write(app.config().join("auth.json"), "{\"label\":\"a@example.com\"}").unwrap();
        assert_eq!(read_lane(&app.settings, &app.paths, "muse").await, Some(LaneRead::State("accountLogin".to_owned())), "runs: {:?}", app.runs());
        let runs = app.runs();
        assert_eq!(runs.len(), 1);
        let ran_in = Path::new(&runs[0]);
        assert!(ran_in.starts_with(app.data.join("homes/muse/xdg")) && ran_in != app.config().parent().unwrap(), "{runs:?}");
        assert!(!ran_in.exists(), "the clean root is gone after");
        assert_eq!(std::fs::read_to_string(app.config().join("settings.json")).unwrap(), api_mode, "the turn's file as it was");
        assert_eq!(std::fs::read_to_string(app.dir.join("bin/api_key.log")).unwrap().trim(), "none", "never an API key");
    }

    /// While this machine holds the hub's grant of Muse Code's account, a
    /// sign-in or a sign-out of its own is refused, from the app; a look is
    /// not.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_machine_on_the_hubs_muse_account_refuses_its_own_sign_in() {
        use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant};
        let app = App::new("hub-granted");
        assert!(!hub_granted(&app.paths, "muse"));
        let body = "{\"providers\":{\"meta\":{\"api_key\":\"mk\"}},\"schema_version\":1}\n".to_owned();
        let grant = HarnessGrant { harness: "muse".into(), account: "Muse".into(), version: 1, expires_at: None, files: vec![GrantFile { path: "{home}/xdg/config/muse/auth.json".into(), write: GrantWrite::Whole { body } }], revoked: false };
        crate::grants::apply(&app.paths, &app.settings, &grant).unwrap();
        assert!(hub_granted(&app.paths, "muse"));
        for action in [HarnessSignInAction::Start, HarnessSignInAction::Logout] {
            let refused = app.ask(action).await;
            assert_eq!((refused.state.as_str(), refused.error.as_deref()), (HARNESS_SIGN_IN_ERROR, Some(HUB_GRANTED)), "{action:?}");
        }
        assert_eq!(app.started(), 0, "no sign-in was started");
        let look = app.ask(HarnessSignInAction::Status).await;
        assert_ne!(look.error.as_deref(), Some(HUB_GRANTED), "a look is not refused: {look:?}");
        assert!(!HUB_GRANTED.contains('—'));
        // Taken back: its own again.
        crate::grants::apply(&app.paths, &app.settings, &HarnessGrant { revoked: true, files: Vec::new(), version: 2, ..grant }).unwrap();
        assert!(!hub_granted(&app.paths, "muse"));
    }

    /// A stand-in for Muse Code's host (`tests/fixtures/stand-in-muse.py`)
    /// in a folder of its own, a node's folder that holds nothing yet, and
    /// the settings that run the stand-in as Muse.
    #[cfg(unix)]
    struct App {
        dir: std::path::PathBuf,
        data: std::path::PathBuf,
        paths: Paths,
        settings: Settings,
        logins: Arc<Logins>,
    }

    #[cfg(unix)]
    impl App {
        fn new(name: &str) -> App {
            App::with_logins(name, Arc::default())
        }

        fn with_logins(name: &str, logins: Arc<Logins>) -> App {
            let dir = std::env::temp_dir().join(format!("pill-signin-app-{name}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("bin")).unwrap();
            let exe = dir.join("bin/muse");
            crate::test_files::write_executable(&exe, std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stand-in-muse.py")).unwrap());
            let mut table = muse();
            table.setup.as_mut().unwrap().command = exe.to_string_lossy().into_owned();
            let data = dir.join("node");
            App { paths: Paths::with_home(&data, dir.join("realhome")), settings: Settings { harnesses: vec![table], ..Settings::default() }, data, dir, logins }
        }

        /// As [`App::new`], its asks of Muse and its sign-ins bounded as given.
        fn with_timeouts(name: &str, call: Duration, wait: Duration) -> App {
            App::with_logins(name, Arc::new(Logins::with_timeouts(call, wait)))
        }

        /// Writes `file` beside the stand-in at once (never seen half written).
        fn say(&self, path: &Path, text: &str) {
            let part = path.with_extension("part");
            std::fs::write(&part, text).unwrap();
            std::fs::rename(&part, path).unwrap();
        }

        /// Looks until the sign-in no longer waits.
        async fn until_settled(&self) -> HarnessSignInStateFrame {
            let began = Instant::now();
            loop {
                let look = self.ask(HarnessSignInAction::Status).await;
                if look.state != HARNESS_SIGN_IN_WAITING {
                    return look;
                }
                assert!(began.elapsed() < Duration::from_secs(30), "the sign-in never ended");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }

        async fn ask(&self, action: HarnessSignInAction) -> HarnessSignInStateFrame {
            let order = HarnessSignInOrder { id: format!("{action:?}"), harness: "Muse Code".into(), action };
            let frame = harness_sign_in(&self.logins, &self.settings, &self.paths, order).await;
            assert_eq!(frame.id, format!("{action:?}"));
            assert_eq!(frame.harness, "muse");
            frame
        }

        /// Each run of the stand-in, by the `XDG_CONFIG_HOME` it was given.
        fn runs(&self) -> Vec<String> {
            std::fs::read_to_string(self.dir.join("bin/spawns.log")).unwrap_or_default().lines().map(str::to_owned).collect()
        }

        /// How many sign-ins the stand-in started.
        fn started(&self) -> usize {
            std::fs::read_to_string(self.dir.join("bin/logins.log")).unwrap_or_default().lines().count()
        }

        /// The gateway each run of the stand-in found named in its settings.
        fn gateways(&self) -> Vec<Value> {
            std::fs::read_to_string(self.dir.join("bin/gateway.log")).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
        }

        fn config(&self) -> std::path::PathBuf {
            self.data.join("homes/muse/xdg/config/muse")
        }
    }

    #[cfg(unix)]
    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The person's own Muse login, as it stood: whether it is there, and when it last changed.
    #[cfg(unix)]
    fn persons_muse() -> Option<std::time::SystemTime> {
        let home = std::env::var_os("HOME")?;
        std::fs::metadata(Path::new(&home).join(".config/muse")).and_then(|meta| meta.modified()).ok()
    }

    /// A look on a node that never signed Muse in says signed out without
    /// running Muse and without making its home, or anything else in the
    /// node's folder; the person's own `~/.config/muse` is never looked at.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_look_from_the_app_at_a_home_never_made_runs_nothing_and_makes_nothing() {
        let before = persons_muse();
        let app = App::new("look");
        let frame = app.ask(HarnessSignInAction::Status).await;
        assert_eq!(frame.state, HARNESS_SIGNED_OUT, "{frame:?}");
        assert_eq!(frame.error, None);
        assert!(!app.data.join("homes/muse").exists(), "its home is not made");
        assert!(!app.data.exists(), "nothing made in the node's folder");
        assert!(app.runs().is_empty(), "Muse was not run");
        assert!(!app.dir.join("realhome").exists());
        // Not installed: said so, and nothing made either.
        let mut gone = app.settings.clone();
        gone.harnesses[0].setup.as_mut().unwrap().command = app.dir.join("bin/not-muse").to_string_lossy().into_owned();
        let order = HarnessSignInOrder { id: "s".into(), harness: "muse".into(), action: HarnessSignInAction::Status };
        assert_eq!(harness_sign_in(&app.logins, &gone, &app.paths, order.clone()).await.state, HARNESS_NOT_INSTALLED);
        assert_eq!(harness_sign_in(&app.logins, &gone, &app.paths, HarnessSignInOrder { action: HarnessSignInAction::Start, ..order.clone() }).await.state, HARNESS_NOT_INSTALLED);
        assert!(!app.data.exists());
        // A harness that is not signed in from the app: an error, nothing run.
        let other = harness_sign_in(&app.logins, &app.settings, &app.paths, HarnessSignInOrder { harness: "codex".into(), ..order }).await;
        assert_eq!(other.state, HARNESS_SIGN_IN_ERROR);
        assert!(other.error.is_some_and(|why| why.contains("codex")));
        assert!(app.runs().is_empty());
        assert_eq!(persons_muse(), before, "the person's own ~/.config/muse is as it was");
    }

    /// A sign-in started from the app says its address and code at once;
    /// the same start again, or a look, says the same and starts nothing
    /// new; a cancel calls it off and it is signed out.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_in_from_the_app_waits_once_and_a_cancel_calls_it_off() {
        let before = persons_muse();
        let app = App::new("cancel");
        let waiting = app.ask(HarnessSignInAction::Start).await;
        assert_eq!(waiting.state, HARNESS_SIGN_IN_WAITING, "{waiting:?}");
        assert_eq!(waiting.verification_url.as_deref(), Some("https://muse.invalid/device"));
        assert_eq!(waiting.user_code.as_deref(), Some("ABCD-1234"));
        assert!(app.config().join("skills").is_dir(), "its home is made to sign in");
        assert_eq!(app.started(), 1);
        for action in [HarnessSignInAction::Start, HarnessSignInAction::Status, HarnessSignInAction::Start] {
            let again = app.ask(action).await;
            assert_eq!((again.state.as_str(), again.verification_url.as_deref(), again.user_code.as_deref()), (HARNESS_SIGN_IN_WAITING, Some("https://muse.invalid/device"), Some("ABCD-1234")), "{action:?}");
        }
        assert_eq!(app.started(), 1, "one sign-in, however often it is asked");
        // Two starts at once: still one sign-in.
        let (one, two) = tokio::join!(app.ask(HarnessSignInAction::Start), app.ask(HarnessSignInAction::Start));
        assert_eq!((one.state.as_str(), two.state.as_str()), (HARNESS_SIGN_IN_WAITING, HARNESS_SIGN_IN_WAITING));
        assert_eq!(app.started(), 1);
        let cancelled = app.ask(HarnessSignInAction::Cancel).await;
        assert_eq!(cancelled.state, HARNESS_SIGNED_OUT);
        assert!(app.logins.waiting(&app.data.join("homes/muse")).is_none(), "the sign-in is let go of");
        let look = app.ask(HarnessSignInAction::Status).await;
        assert_eq!(look.state, HARNESS_SIGNED_OUT, "{look:?}");
        assert_eq!(look.error, None, "a sign-in called off is no failure");
        assert!(!app.config().join("auth.json").exists());
        // Started again after: a new sign-in.
        assert_eq!(app.ask(HarnessSignInAction::Start).await.state, HARNESS_SIGN_IN_WAITING);
        assert_eq!(app.started(), 2);
        assert_eq!(app.ask(HarnessSignInAction::Cancel).await.state, HARNESS_SIGNED_OUT);
        for run in app.runs() {
            assert!(Path::new(&run).starts_with(app.data.join("homes/muse")), "{run}");
        }
        assert!(!app.data.join("harness-tools.json").exists(), "never written");
        assert!(!app.dir.join("realhome").exists());
        assert_eq!(persons_muse(), before);
    }

    #[test]
    fn only_an_https_page_with_a_host_is_offered_to_sign_in_at() {
        for good in ["https://muse.invalid/device", "HTTPS://muse.invalid", "https://muse.invalid:8443/d?x=1#y", "https://[::1]/d"] {
            assert!(https_address(good), "{good}");
        }
        for bad in ["", "javascript:alert(1)", "file:///etc/passwd", "http://muse.invalid/device", "https://", "https:///path", "https://:443/", "muse.invalid/device", "https://muse.invalid/a b", "https://muse.invalid/\n", "data:text/html,hi", "vscode://x"] {
            assert!(!https_address(bad), "{bad}");
        }
        assert!(!https_address("https://muse.invalid/\u{7}"));
    }

    /// A sign-in page that is not `https://` is never offered: the start is
    /// an error, and nothing waits.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_in_whose_page_is_not_https_is_refused() {
        let app = App::new("bad-page");
        for page in ["javascript:alert(document.cookie)", "http://muse.invalid/device", "file:///etc/passwd"] {
            app.say(&app.dir.join("bin/verification_url"), page);
            let refused = app.ask(HarnessSignInAction::Start).await;
            assert_eq!(refused.state, HARNESS_SIGN_IN_ERROR, "{page}: {refused:?}");
            assert_eq!(refused.error.as_deref(), Some("Muse returned an invalid sign-in address"));
            assert_eq!((refused.verification_url, refused.user_code), (None, None));
            assert!(app.logins.waiting(&app.data.join("homes/muse")).is_none(), "{page}: nothing waits");
            assert_eq!(app.ask(HarnessSignInAction::Status).await.state, HARNESS_SIGNED_OUT);
        }
    }

    /// A Muse that never answers is ended in time, said as an error, and
    /// holds none of the home's later orders up.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_muse_that_hangs_is_ended_in_time_and_lets_the_next_order_in() {
        // Every order of this home is bound by it, not only the hung ones:
        // room for the stand-in (a Python program) to start and answer on a
        // machine running every test at once.
        let app = App::with_timeouts("hang", Duration::from_secs(2), LOGIN_WAIT_BOUND);
        std::fs::write(app.dir.join("bin/hang"), "").unwrap();
        let began = Instant::now();
        let start = app.ask(HarnessSignInAction::Start).await;
        assert_eq!(start.state, HARNESS_SIGN_IN_ERROR, "{start:?}");
        assert!(start.error.as_deref().is_some_and(|why| why.contains("did not answer")), "{start:?}");
        let look = app.ask(HarnessSignInAction::Status).await;
        assert_eq!(look.state, HARNESS_SIGN_IN_ERROR, "{look:?}");
        assert!(began.elapsed() < Duration::from_secs(10), "bounded: {:?}", began.elapsed());
        std::fs::remove_file(app.dir.join("bin/hang")).unwrap();
        let next = app.ask(HarnessSignInAction::Status).await;
        assert_eq!(next.state, HARNESS_SIGNED_OUT, "the next order gets in: {next:?}");
        let again = app.ask(HarnessSignInAction::Start).await;
        assert_eq!(again.state, HARNESS_SIGN_IN_WAITING, "{again:?}");
        let cancel = app.ask(HarnessSignInAction::Cancel).await;
        assert_eq!(cancel.state, HARNESS_SIGNED_OUT, "{cancel:?}");
    }

    /// A cancel says how it stands after: signed in when it was signed in
    /// meanwhile (the approval won, or the command signed it in).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_cancel_says_signed_in_when_it_was_signed_in_meanwhile() {
        let app = App::new("cancel-won");
        assert_eq!(app.ask(HarnessSignInAction::Start).await.state, HARNESS_SIGN_IN_WAITING);
        app.say(&app.config().join("auth.json"), r#"{"label":"cli@example.com"}"#);
        let after = app.ask(HarnessSignInAction::Cancel).await;
        assert_eq!(after.state, HARNESS_SIGNED_IN, "{after:?}");
        assert_eq!(after.label.as_deref(), Some("cli@example.com"));
        assert!(after.usage.is_some());
        assert!(app.logins.waiting(&app.data.join("homes/muse")).is_none());
    }

    /// A sign-in that fails says why on the next look, once.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_sign_in_says_why_once() {
        let app = App::new("denied");
        assert_eq!(app.ask(HarnessSignInAction::Start).await.state, HARNESS_SIGN_IN_WAITING);
        app.say(&app.config().join("approve"), "deny");
        let failed = app.until_settled().await;
        assert_eq!(failed.state, HARNESS_SIGNED_OUT, "{failed:?}");
        assert_eq!(failed.error.as_deref(), Some("The sign-in was denied."));
        let later = app.ask(HarnessSignInAction::Status).await;
        assert_eq!((later.state.as_str(), later.error), (HARNESS_SIGNED_OUT, None));
    }

    /// A sign-in nobody approves is let go of once its wait is over.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_in_nobody_approves_is_let_go_of_in_time() {
        let app = App::with_timeouts("wait", ACCOUNT_CALL_TIMEOUT, Duration::from_millis(400));
        assert_eq!(app.ask(HarnessSignInAction::Start).await.state, HARNESS_SIGN_IN_WAITING);
        let ended = app.until_settled().await;
        assert_eq!(ended.state, HARNESS_SIGNED_OUT, "{ended:?}");
        assert_eq!(ended.error.as_deref(), Some("The sign-in timed out."));
    }

    /// A sign-in approved in the browser: signed in, with who and the
    /// subscription's usage; then signed out from the app.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_in_from_the_app_finishes_and_says_who_and_its_usage_then_signs_out() {
        let before = persons_muse();
        let app = App::new("finish");
        assert_eq!(app.ask(HarnessSignInAction::Start).await.state, HARNESS_SIGN_IN_WAITING);
        std::fs::write(app.config().join("approve"), "").unwrap();
        let began = Instant::now();
        let signed = loop {
            let look = app.ask(HarnessSignInAction::Status).await;
            if look.state != HARNESS_SIGN_IN_WAITING {
                break look;
            }
            assert!(began.elapsed() < Duration::from_secs(30), "the sign-in never ended");
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        assert_eq!(signed.state, HARNESS_SIGNED_IN, "{signed:?}");
        assert_eq!(signed.label.as_deref(), Some("a@example.com"));
        assert_eq!(signed.avatar_url.as_deref(), Some("https://muse.invalid/a.png"));
        assert_eq!((signed.verification_url, signed.user_code), (None, None));
        let usage = signed.usage.expect("its usage");
        assert_eq!(usage.tier, "pro");
        assert_eq!(
            usage.windows,
            vec![
                HarnessSignInUsageWindow { label: "Session".into(), used_percent: 42.5, resets_at_ms: Some(1000) },
                HarnessSignInUsageWindow { label: "Week".into(), used_percent: 104.5, resets_at_ms: Some(2000) },
            ]
        );
        assert!(app.config().join("auth.json").is_file(), "kept in its home inside the node's folder");
        // Signed in already: a start says so and starts nothing.
        assert_eq!(app.ask(HarnessSignInAction::Start).await.state, HARNESS_SIGNED_IN);
        assert_eq!(app.started(), 1);
        let out = app.ask(HarnessSignInAction::Logout).await;
        assert_eq!(out.state, HARNESS_SIGNED_OUT, "{out:?}");
        assert!(!app.config().join("auth.json").exists());
        assert_eq!(app.ask(HarnessSignInAction::Status).await.state, HARNESS_SIGNED_OUT);
        for run in app.runs() {
            assert!(Path::new(&run).starts_with(app.data.join("homes/muse")), "{run}");
        }
        assert!(!app.data.join("harness-tools.json").exists());
        assert!(!app.dir.join("realhome").exists());
        assert_eq!(persons_muse(), before);
    }

    /// A `settings.json` that a node from before Muse's mode homes left
    /// naming a gateway: a sign-in from the app starts, finishes and is kept
    /// in the home, then signed out, no run of Muse finding the gateway.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_in_from_the_app_finishes_past_an_older_nodes_gateway_settings() {
        let app = App::new("older-gateway");
        std::fs::create_dir_all(app.config()).unwrap();
        let file = app.config().join("settings.json");
        std::fs::write(&file, API_MODE).unwrap();
        let waiting = app.ask(HarnessSignInAction::Start).await;
        assert_eq!(waiting.state, HARNESS_SIGN_IN_WAITING, "{waiting:?}");
        app.say(&app.config().join("approve"), "");
        let signed = app.until_settled().await;
        assert_eq!(signed.state, HARNESS_SIGNED_IN, "{signed:?}");
        assert!(app.config().join("auth.json").is_file());
        assert_eq!(app.ask(HarnessSignInAction::Logout).await.state, HARNESS_SIGNED_OUT);
        assert!(!app.config().join("auth.json").exists());
        assert_eq!(read_json(&file), json!({ "schema_version": 1 }));
        assert!(app.gateways().len() == app.runs().len() && app.gateways().iter().all(|named| named == "none"), "{:?}", app.gateways());
        assert!(std::fs::read_to_string(app.dir.join("bin/api_key.log")).unwrap().lines().all(|key| key == "none"), "never an API key");
    }

    /// Whatever the app asks of Muse, with a key stored or none, and whether
    /// or not its settings say where its servers go: Muse never starts on
    /// settings that name a gateway, which it would send the key to. That
    /// alone is taken out of the file; the member's own keys stay.
    #[cfg(unix)]
    #[tokio::test]
    async fn no_ask_from_the_app_runs_muse_on_settings_that_name_a_gateway() {
        use HarnessSignInAction::{Cancel, Logout, Start, Status};
        for (action, stored, tools) in [(Status, true, true), (Status, true, false), (Start, true, true), (Start, false, true), (Cancel, true, true), (Logout, true, true), (Logout, true, false)] {
            let case = format!("{action:?}, key stored {stored}, tools {tools}");
            let mut app = App::new("no-gateway");
            if !tools {
                app.settings.harnesses[0].tools = None;
            }
            std::fs::create_dir_all(app.config()).unwrap();
            let file = app.config().join("settings.json");
            let mut legacy: Value = serde_json::from_str(API_MODE).unwrap();
            legacy["mcpServers"] = json!({ "mine": { "command": "my-own-mcp" } });
            legacy["theme"] = json!("dark");
            std::fs::write(&file, legacy.to_string()).unwrap();
            if stored {
                std::fs::write(app.config().join("auth.json"), r#"{"label":"a@example.com"}"#).unwrap();
            }
            let said = app.ask(action).await;
            let expected = match action {
                Logout => HARNESS_SIGNED_OUT,
                Start if !stored => HARNESS_SIGN_IN_WAITING,
                _ => HARNESS_SIGNED_IN,
            };
            assert_eq!((said.state.as_str(), said.error), (expected, None), "{case}");
            let (runs, gateways) = (app.runs(), app.gateways());
            assert!(!runs.is_empty() && runs.iter().all(|at| Path::new(at) == app.config().parent().unwrap()), "{case}: {runs:?}");
            assert!(gateways.len() == runs.len() && gateways.iter().all(|named| named == "none"), "{case}: {gateways:?}");
            assert_eq!(read_json(&file), json!({ "schema_version": 1, "mcpServers": { "mine": { "command": "my-own-mcp" } }, "theme": "dark" }), "{case}");
        }
    }

    /// As above, of a real Muse Code (`pill-node install-harness muse`), with
    /// a made-up key stored and a gateway on this machine: run as it is on
    /// such settings, it asks the gateway with that key, now and then (as it
    /// starts, so it may be ended first); asked by the app, never. Best run
    /// with no network but this machine's, as Muse asks Meta with the key:
    ///
    /// ```text
    /// PATH="<folder of muse>:$PATH" cargo test -p pill-node --lib a_real_muse_asked_by_the_app -- --ignored --nocapture
    /// ```
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a real Muse Code on PATH"]
    async fn a_real_muse_asked_by_the_app_never_asks_an_older_nodes_gateway() {
        use std::io::{BufRead, BufReader, Write};
        const KEY: &str = "a-made-up-key";
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let noted = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let head: Vec<String> = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|line| !line.is_empty()).collect();
                let key = if head.iter().any(|line| line.contains(KEY)) { "with the key" } else { "without the key" };
                noted.lock().unwrap().push(format!("{} {key}", head.first().map_or("nothing", String::as_str)));
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
            }
        });
        let app = || {
            let mut app = App::new("real-muse");
            app.settings.harnesses[0].setup.as_mut().unwrap().command = "muse".into();
            std::fs::create_dir_all(app.config()).unwrap();
            let legacy = json!({ "schema_version": 1, "endpoint_transport": { "base_url": address, "auth": "bearer" } });
            std::fs::write(app.config().join("settings.json"), legacy.to_string()).unwrap();
            write_private(&app.config().join("auth.json"), json!({ "providers": { "meta": { "api_key": KEY } }, "schema_version": 1 }).to_string().as_bytes()).unwrap();
            app
        };
        let exe = crate::setup::find(app().settings.harnesses[0].setup.as_ref().unwrap()).expect("a real Muse Code on PATH");
        let mut tries = 0;
        while asked.lock().unwrap().is_empty() {
            tries += 1;
            assert!(tries <= 40, "Muse never asked the gateway: nothing is shown by its not asking below");
            let app = app();
            let env = cli_env(&app.settings, "muse", &app.paths, false).unwrap();
            let who = zeron_harness::muse::account::read(&exe, &env).await.unwrap();
            assert_eq!(who.state, MUSE_KEY_LANE);
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let control = std::mem::take(&mut *asked.lock().unwrap());
        println!("run as it is, try {tries}: {control:?}");
        assert!(control.iter().any(|request| request.ends_with("with the key")), "{control:?}");
        for action in [HarnessSignInAction::Status, HarnessSignInAction::Start, HarnessSignInAction::Cancel, HarnessSignInAction::Logout] {
            let mut states = Vec::new();
            for _ in 0..20 {
                let app = app();
                let said = app.ask(action).await;
                states.push(said.error.unwrap_or(said.state));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            let requests = std::mem::take(&mut *asked.lock().unwrap());
            println!("{action:?}, 20 times: {} requests to the gateway, {states:?}", requests.len());
            assert!(requests.is_empty(), "{action:?}: {requests:?}");
            let expected = if action == HarnessSignInAction::Logout { HARNESS_SIGNED_OUT } else { HARNESS_SIGNED_IN };
            assert!(states.iter().all(|state| state == expected), "{action:?}: {states:?}");
        }
    }

    /// Settings that speak of a gateway and cannot be read as JSON: it cannot
    /// be taken out, so Muse is not run, and the file is left as it is.
    #[cfg(unix)]
    #[tokio::test]
    async fn no_ask_from_the_app_runs_muse_where_a_gateway_cannot_be_taken_out() {
        use HarnessSignInAction::{Cancel, Logout, Start, Status};
        let app = App::new("gateway-stays");
        std::fs::create_dir_all(app.config()).unwrap();
        let file = app.config().join("settings.json");
        let text = format!("// mine\n{API_MODE}");
        std::fs::write(&file, &text).unwrap();
        std::fs::write(app.config().join("auth.json"), r#"{"label":"a@example.com"}"#).unwrap();
        for action in [Status, Start, Cancel, Logout] {
            let said = app.ask(action).await;
            // A cancel says no more than how it stands, as for any failure.
            let expected = if action == Cancel { HARNESS_SIGNED_OUT } else { HARNESS_SIGN_IN_ERROR };
            assert_eq!(said.state, expected, "{action:?}: {said:?}");
            assert!(action == Cancel || said.error.as_deref().is_some_and(|why| why.contains("names a gateway")), "{action:?}: {said:?}");
        }
        assert!(app.runs().is_empty(), "{:?}", app.runs());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        assert!(app.config().join("auth.json").is_file());
    }

    /// A home whose `settings.json` an API-mode turn left naming the
    /// gateway, as the clean config root sees it: its own `settings.json`
    /// with no `endpoint_transport`, its login carried in, the home's data,
    /// state and cache as they were, and no API key.
    fn api_mode_home(tag: &str) -> (std::path::PathBuf, BTreeMap<String, String>) {
        let dir = std::env::temp_dir().join(format!("pill-clean-config-{tag}-{}", uuid::Uuid::new_v4()));
        let config = dir.join("xdg/config");
        std::fs::create_dir_all(config.join("muse")).unwrap();
        std::fs::write(config.join("muse/settings.json"), API_MODE).unwrap();
        let env = BTreeMap::from([
            ("XDG_CONFIG_HOME".to_owned(), config.to_string_lossy().into_owned()),
            ("XDG_DATA_HOME".to_owned(), dir.join("xdg/data").to_string_lossy().into_owned()),
            ("XDG_STATE_HOME".to_owned(), dir.join("xdg/state").to_string_lossy().into_owned()),
            ("XDG_CACHE_HOME".to_owned(), dir.join("xdg/cache").to_string_lossy().into_owned()),
            ("TBH_CREDENTIAL_BACKEND".to_owned(), "file".to_owned()),
            ("META_API_KEY".to_owned(), "a-thread-token".to_owned()),
        ]);
        (dir, env)
    }

    const API_MODE: &str = "{\n  \"schema_version\": 1,\n  \"endpoint_transport\": {\n    \"base_url\": \"http://127.0.0.1:9/gw/v1\",\n    \"auth\": \"bearer\"\n  }\n}\n";

    #[test]
    fn a_clean_config_root_names_no_gateway_and_leaves_a_turns_settings_alone() {
        let (dir, mut env) = api_mode_home("clean");
        let config = dir.join("xdg/config");
        std::fs::write(config.join("muse/auth.json"), r#"{"label":"a@example.com"}"#).unwrap();
        let before = env.clone();
        let clean = CleanConfig::for_muse(&mut env).unwrap();
        let at = clean.path().to_path_buf();
        assert_eq!(env["XDG_CONFIG_HOME"], at.to_string_lossy());
        assert!(at.starts_with(dir.join("xdg")) && at != config, "{at:?}");
        for kept in ["XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME", "TBH_CREDENTIAL_BACKEND"] {
            assert_eq!(env[kept], before[kept], "{kept}");
        }
        assert!(!env.contains_key("META_API_KEY"), "never an API key");
        let settings: Value = serde_json::from_str(&std::fs::read_to_string(at.join("muse/settings.json")).unwrap()).unwrap();
        assert_eq!(settings, json!({"schema_version": 1}), "no endpoint_transport");
        assert_eq!(std::fs::read_to_string(at.join("muse/auth.json")).unwrap(), r#"{"label":"a@example.com"}"#, "its login carried in");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(at.join("muse/auth.json")).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o700);
        }
        // Muse writes its own settings in the clean root: never the turn's.
        std::fs::write(at.join("muse/settings.json"), "{\"schema_version\":1,\"theme\":\"x\"}").unwrap();
        clean.finish().unwrap();
        assert!(!at.exists(), "gone after");
        assert_eq!(std::fs::read_to_string(config.join("muse/settings.json")).unwrap(), API_MODE, "the turn's file as it was");
        assert_eq!(std::fs::read_to_string(config.join("muse/auth.json")).unwrap(), r#"{"label":"a@example.com"}"#, "unchanged: left");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A sign-in made in the clean root is kept in the home's; a sign-out
    /// there takes the home's login away; a login the home's root changed
    /// meanwhile (a grant) is left as that made it. Dropped unfinished, the
    /// same, and nothing is left behind.
    #[test]
    fn a_login_made_or_ended_in_a_clean_root_is_carried_back_to_the_home() {
        // Signed in: carried back, only its owner reading it.
        let (dir, mut env) = api_mode_home("sign-in");
        let auth = dir.join("xdg/config/muse/auth.json");
        let clean = CleanConfig::for_muse(&mut env).unwrap();
        assert!(!clean.path().join("muse/auth.json").exists(), "no login to carry in");
        std::fs::write(clean.path().join("muse/auth.json"), r#"{"label":"new@example.com"}"#).unwrap();
        assert_eq!(clean.finish().unwrap(), CarryOutcome::Applied);
        assert_eq!(std::fs::read_to_string(&auth).unwrap(), r#"{"label":"new@example.com"}"#);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&auth).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(std::fs::read_to_string(dir.join("xdg/config/muse/settings.json")).unwrap(), API_MODE);

        // Signed out: the home's login goes.
        let mut env = env_of(&dir);
        let clean = CleanConfig::for_muse(&mut env).unwrap();
        std::fs::remove_file(clean.path().join("muse/auth.json")).unwrap();
        assert_eq!(clean.finish().unwrap(), CarryOutcome::Applied);
        assert!(!auth.exists());

        // Renewed in the clean root while a grant wrote the home's: the grant's stands.
        std::fs::write(&auth, r#"{"label":"old"}"#).unwrap();
        let mut env = env_of(&dir);
        let clean = CleanConfig::for_muse(&mut env).unwrap();
        std::fs::write(clean.path().join("muse/auth.json"), r#"{"label":"renewed"}"#).unwrap();
        std::fs::write(&auth, r#"{"label":"granted"}"#).unwrap();
        assert_eq!(clean.finish().unwrap(), CarryOutcome::SkippedConcurrent(vec!["auth.json"]), "said, for the command to report");
        assert_eq!(std::fs::read_to_string(&auth).unwrap(), r#"{"label":"granted"}"#);

        // Dropped without finishing: carried back all the same, and gone.
        let mut env = env_of(&dir);
        let clean = CleanConfig::for_muse(&mut env).unwrap();
        let at = clean.path().to_path_buf();
        std::fs::write(at.join("muse/auth.json"), r#"{"label":"dropped"}"#).unwrap();
        drop(clean);
        assert_eq!(std::fs::read_to_string(&auth).unwrap(), r#"{"label":"dropped"}"#);
        assert!(!at.exists());
        let left: Vec<_> = std::fs::read_dir(dir.join("xdg")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["config"], "nothing left beside the home's own");
        let left: Vec<_> = std::fs::read_dir(dir.join("xdg/config/muse")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect();
        assert!(left.is_empty(), "no part file left: {left:?}");

        let _ = std::fs::remove_dir_all(dir);
    }

    /// No config root named, or one Muse would pass over (empty, or not
    /// absolute): an error, never Muse left to the person's own. No key is
    /// given all the same.
    #[test]
    fn a_clean_config_root_is_refused_where_the_home_names_none_to_stand_in_for() {
        for named in [None, Some(""), Some("xdg/config")] {
            let mut env = BTreeMap::from([("META_API_KEY".to_owned(), "k".to_owned())]);
            env.extend(named.map(|root| ("XDG_CONFIG_HOME".to_owned(), root.to_owned())));
            let why = CleanConfig::for_muse(&mut env).err().unwrap_or_else(|| panic!("refused: {named:?}"));
            assert!(why.contains("XDG_CONFIG_HOME") && why.contains("outside the node's folder"), "{why}");
            assert!(!env.contains_key("META_API_KEY"), "never an API key");
            assert_eq!(env.get("XDG_CONFIG_HOME").map(String::as_str), named, "left as it was");
        }
    }

    /// A table of the operator's own (`PILL_HUB_HARNESSES`) whose Muse home
    /// leaves `XDG_CONFIG_HOME` out: every ask from the app, the command,
    /// the lane check and the model list end without running Muse, which
    /// would read and change the person's own `~/.config/muse`. Each that
    /// has somewhere to say why says so.
    #[cfg(unix)]
    #[tokio::test]
    async fn muse_is_never_run_on_its_account_where_its_home_names_no_config_root() {
        let before = persons_muse();
        let mut app = App::new("no-config-root");
        app.settings.harnesses[0].home.as_mut().unwrap().env.remove("XDG_CONFIG_HOME").expect("the shipped table names it");
        std::fs::create_dir_all(app.config()).unwrap();
        let named = |why: &str| why.contains("XDG_CONFIG_HOME");
        for action in [HarnessSignInAction::Status, HarnessSignInAction::Start, HarnessSignInAction::Logout] {
            let frame = app.ask(action).await;
            assert_eq!(frame.state, HARNESS_SIGN_IN_ERROR, "{action:?}: {frame:?}");
            assert!(frame.error.as_deref().is_some_and(named), "{action:?}: {frame:?}");
        }
        // A cancel says how it stands, as where a heal fails: why is in the log.
        assert_eq!(app.ask(HarnessSignInAction::Cancel).await.state, HARNESS_SIGNED_OUT);

        let store = crate::store::Store::open(&app.data.join("node.sqlite3")).unwrap();
        store.set_meta("settings", &serde_json::to_string(&app.settings).unwrap()).unwrap();
        drop(store);
        for action in [CliAction::Status, CliAction::SignIn, CliAction::Logout] {
            let why = cli(Cli { harness: "muse".into(), action }, &app.data).await.unwrap_err();
            assert!(named(&why.to_string()), "{action:?}: {why}");
        }

        let read = read_lane(&app.settings, &app.paths, "muse").await;
        assert!(matches!(&read, Some(LaneRead::Failed(why)) if named(why)), "the lane check");
        let listed = crate::harness_models::discover(&app.settings, &app.paths, "muse", Duration::from_secs(30)).await;
        assert!(listed.as_ref().is_err_and(|why| named(why)), "{listed:?}");

        assert!(app.runs().is_empty(), "Muse never ran: {:?}", app.runs());
        assert_eq!(persons_muse(), before, "the person's own ~/.config/muse is as it was");
    }

    /// A login in a clean root that is the hub's never comes back to the
    /// home by it: one taken back meanwhile, one while the hub's grant is
    /// held, or one that cannot be read. One the node took away from the
    /// clean root is no sign-out: the home's stays.
    #[test]
    fn a_login_the_hub_took_back_is_never_carried_back() {
        use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant};
        let dir = std::env::temp_dir().join(format!("pill-clean-hubs-{}", uuid::Uuid::new_v4()));
        let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let settings = Settings::default();
        let home = dir.join("node/homes/muse");
        let auth = home.join("xdg/config/muse/auth.json");
        std::fs::create_dir_all(auth.parent().unwrap()).unwrap();
        let key = |key: &str| json!({ "providers": { "meta": { "api_key": key } } }).to_string();
        let grant = |version: u64, revoked: bool| HarnessGrant {
            harness: "muse".into(),
            account: "Muse".into(),
            version,
            expires_at: None,
            files: if revoked { Vec::new() } else { vec![GrantFile { path: "{home}/xdg/config/muse/auth.json".into(), write: GrantWrite::Whole { body: key("mk-hub") } }] },
            revoked,
        };
        let skipped = Ok(CarryOutcome::SkippedConcurrent(vec!["auth.json"]));
        let open = || CleanConfig::for_muse(&mut env_of(&home)).unwrap();
        let login = |clean: &CleanConfig| clean.path().join("muse/auth.json");

        // Held: Muse's own key is never put over the hub's.
        crate::grants::apply(&paths, &settings, &grant(1, false)).unwrap();
        let clean = open();
        std::fs::write(login(&clean), key("mk-minted")).unwrap();
        assert_eq!(clean.finish(), skipped);
        assert_eq!(std::fs::read_to_string(&auth).unwrap(), key("mk-hub"));
        // Taken back: gone from the clean root with it, and written there
        // again by Muse, never brought back.
        let (swept, late) = (open(), open());
        crate::grants::apply(&paths, &settings, &grant(2, true)).unwrap();
        assert!(!auth.exists() && !login(&swept).exists() && !login(&late).exists());
        assert_eq!(swept.finish(), skipped);
        std::fs::write(login(&late), key("mk-hub")).unwrap();
        assert_eq!(late.finish(), Ok(CarryOutcome::Applied), "as it was carried in: nothing to carry back");
        assert!(!auth.exists());
        for body in [key("mk-hub").into_bytes(), b"\xff\xfe".to_vec()] {
            let clean = open();
            std::fs::write(login(&clean), body).unwrap();
            assert_eq!(clean.finish(), skipped);
            assert!(!auth.exists(), "never brought back");
        }
        // The person's own is.
        let clean = open();
        std::fs::write(login(&clean), key("mk-own")).unwrap();
        assert_eq!(clean.finish(), Ok(CarryOutcome::Applied));
        assert_eq!(std::fs::read_to_string(&auth).unwrap(), key("mk-own"));

        // A sandbox's sleep takes every copy, theirs too, while a look goes
        // on: the home's login is no less theirs.
        let clean = open();
        assert!(login(&clean).exists());
        crate::grants::fence_sandbox_sleep(&paths, &settings).outcome.unwrap();
        crate::grants::begin_session(&paths);
        assert!(!login(&clean).exists());
        assert_eq!(clean.finish(), skipped);
        assert_eq!(std::fs::read_to_string(&auth).unwrap(), key("mk-own"), "no sign-out");
        let left: Vec<_> = std::fs::read_dir(home.join("xdg")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["config"], "nothing left beside the home's own");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The login is read and copied into a clean root as one of the grants'
    /// writes: one taken back while the root is made is never copied into it
    /// after.
    #[test]
    fn a_login_is_carried_in_only_between_the_grants_writes() {
        let (dir, _) = api_mode_home("carry-in");
        let auth = dir.join("xdg/config/muse/auth.json");
        std::fs::write(&auth, r#"{"label":"hub"}"#).unwrap();
        // Nothing is asserted under the lock: a clean root dropped as that
        // unwinds would wait on it for ever.
        let (made, early) = crate::grants::with_write_lock(|| {
            let mut env = env_of(&dir);
            let made = std::thread::spawn(move || CleanConfig::for_muse(&mut env).unwrap());
            let clean = || std::fs::read_dir(dir.join("xdg")).ok()?.flatten().map(|entry| entry.path()).find(|at| at.join("muse/settings.json").is_file() && !at.ends_with("config"));
            let until = Instant::now() + Duration::from_secs(20);
            let mut root = clean();
            while root.is_none() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
                root = clean();
            }
            std::thread::sleep(Duration::from_millis(100));
            let early = root.map(|root| root.join("muse/auth.json").exists());
            // Taken back, its sweep passing this root by.
            let _ = std::fs::remove_file(&auth);
            (made, early)
        });
        let clean = made.join().unwrap();
        assert_eq!(early, Some(false), "a clean root was made, its login not copied while a grant is written");
        assert!(!clean.path().join("muse/auth.json").exists(), "nothing of it is left to copy");
        assert_eq!(clean.finish(), Ok(CarryOutcome::Applied));
        assert!(!auth.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A clean config root a look or sign-in never ended (the node killed,
    /// Ctrl-C) is swept once older than the bound, as a new one is made and
    /// as the node starts; a fresh one (a look running now), a link and
    /// anything else beside them are left.
    #[test]
    fn stale_clean_config_roots_are_swept_and_fresh_ones_left() {
        let dir = std::env::temp_dir().join(format!("pill-clean-sweep-{}", uuid::Uuid::new_v4()));
        let xdg = dir.join("node/homes/muse/xdg");
        let old = xdg.join(format!("{CLEAN_PREFIX}old"));
        let fresh = xdg.join(format!("{CLEAN_PREFIX}fresh"));
        for root in [&old, &fresh] {
            std::fs::create_dir_all(root.join("muse")).unwrap();
            std::fs::write(root.join("muse/auth.json"), r#"{"label":"a copy"}"#).unwrap();
        }
        std::fs::create_dir_all(xdg.join("config/muse")).unwrap();
        std::fs::write(xdg.join(format!("{CLEAN_PREFIX}a-file")), "x").unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, xdg.join(format!("{CLEAN_PREFIX}link"))).unwrap();
        let long_ago = std::time::SystemTime::now() - CLEAN_CONFIG_MAX_AGE - Duration::from_secs(60);
        crate::test_files::set_dir_modified(&old, long_ago);
        let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
        assert_eq!(sweep_muse_clean_configs(&paths), 1);
        assert!(!old.exists(), "the stale copy of a login is gone");
        assert!(fresh.join("muse/auth.json").is_file(), "a look running now is left");
        assert!(xdg.join("config/muse").is_dir() && xdg.join(format!("{CLEAN_PREFIX}a-file")).is_file());
        #[cfg(unix)]
        assert!(std::fs::symlink_metadata(xdg.join(format!("{CLEAN_PREFIX}link"))).is_ok() && outside.is_dir(), "a link is never followed or removed");
        // A new clean root sweeps them too.
        crate::test_files::set_dir_modified(&fresh, long_ago);
        let mut env = BTreeMap::from([("XDG_CONFIG_HOME".to_owned(), xdg.join("config").to_string_lossy().into_owned())]);
        let clean = CleanConfig::for_muse(&mut env).unwrap();
        assert!(!fresh.exists());
        assert_eq!(clean.finish().unwrap(), CarryOutcome::Applied);
        // No home at all: nothing to sweep.
        assert_eq!(sweep_stale_clean_configs(&dir.join("nowhere"), CLEAN_CONFIG_MAX_AGE), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn env_of(dir: &Path) -> BTreeMap<String, String> {
        BTreeMap::from([("XDG_CONFIG_HOME".to_owned(), dir.join("xdg/config").to_string_lossy().into_owned())])
    }

    #[test]
    fn muse_signs_in_at_its_config_root_inside_the_node_and_never_at_the_persons() {
        let dir = std::env::temp_dir().join(format!("pill-signin-{}", uuid::Uuid::new_v4()));
        let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let settings = Settings { harnesses: vec![muse()], ..Settings::default() };
        let env = sign_in_env(&settings, "muse", &paths).unwrap();
        let home = dir.join("node/homes/muse");
        // Its login (`$XDG_CONFIG_HOME/muse/auth.json`) lands in its own
        // root, in a file rather than the Keychain, and it never updates
        // itself under the node.
        assert_eq!(Path::new(&env["XDG_CONFIG_HOME"]), home.join("xdg/config"));
        for variable in ["XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
            assert!(Path::new(&env[variable]).starts_with(&home), "{variable}");
        }
        assert_eq!(env["TBH_CREDENTIAL_BACKEND"], "file");
        assert_eq!(env["MUSE_NO_AUTO_UPDATE"], "1");
        assert!(home.join("xdg/config/muse/skills").is_dir(), "its folders are made first");
        assert!(!dir.join("realhome").exists());
        // No home named: refused, never signed in to ~/.config/muse.
        let mut bare = muse();
        bare.home = None;
        let err = sign_in_env(&Settings { harnesses: vec![bare], ..Settings::default() }, "muse", &paths).unwrap_err();
        assert!(err.to_string().contains("own home folder"), "{err}");
        let err = sign_in_env(&Settings::default(), "muse", &paths).unwrap_err();
        assert!(err.to_string().contains("own home folder"), "{err}");
        // A home that names no variables: refused too.
        let mut empty = muse();
        empty.home.as_mut().unwrap().env.clear();
        let err = sign_in_env(&Settings { harnesses: vec![empty], ..Settings::default() }, "muse", &paths).unwrap_err();
        assert!(err.to_string().contains("names no variables"), "{err}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Muse's `settings.json`, as an earlier node left it: servers and a
    /// key of the member's own, no `schema_version`.
    const SETTINGS_WITHOUT_SCHEMA: &str = "{\n  \"mcpServers\": {\n    \"mine\": {\n      \"command\": \"my-own-mcp\"\n    }\n  },\n  \"theme\": \"dark\"\n}\n";

    fn read_json(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// The live failure (`harness protocol error: Muse stdout closed`): a
    /// `settings.json` already in Muse's home with no `schema_version` ends
    /// Muse's host at once. A look and a sign-in from the app give it the
    /// defaults first, keep the member's servers and keys, and Muse runs.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_settings_file_lacking_its_schema_version_is_healed_before_the_app_runs_muse() {
        let app = App::new("heal");
        std::fs::create_dir_all(app.config()).unwrap();
        let file = app.config().join("settings.json");
        std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
        // Unhealed, the stand-in ends as Muse 1.4.28 does.
        let exe = app.dir.join("bin/muse");
        let env = cli_env(&app.settings, "muse", &app.paths, false).unwrap();
        let unhealed = zeron_harness::muse::account::read(&exe, &env).await;
        assert!(unhealed.is_err(), "the stand-in ends as Muse does: {unhealed:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SETTINGS_WITHOUT_SCHEMA, "a run alone changes nothing");

        let look = app.ask(HarnessSignInAction::Status).await;
        assert_eq!(look.state, HARNESS_SIGNED_OUT, "{look:?}");
        assert_eq!(look.error, None);
        let healed = read_json(&file);
        assert_eq!(healed["schema_version"], json!(1));
        assert_eq!(healed["mcpServers"], json!({ "mine": { "command": "my-own-mcp" } }), "the member's servers stay");
        assert_eq!(healed["theme"], json!("dark"), "the member's keys stay");
        // Healed once: a later look leaves it byte for byte.
        let once = std::fs::read_to_string(&file).unwrap();
        assert_eq!(app.ask(HarnessSignInAction::Status).await.state, HARNESS_SIGNED_OUT);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), once);

        // A start, the file broken again meanwhile: healed, and it waits.
        std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
        let waiting = app.ask(HarnessSignInAction::Start).await;
        assert_eq!(waiting.state, HARNESS_SIGN_IN_WAITING, "{waiting:?}");
        assert_eq!(read_json(&file)["schema_version"], json!(1));
        assert_eq!(app.ask(HarnessSignInAction::Cancel).await.state, HARNESS_SIGNED_OUT);
        // A sign-out, the file broken again: healed, and signed out.
        std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
        let out = app.ask(HarnessSignInAction::Logout).await;
        assert_eq!(out.state, HARNESS_SIGNED_OUT, "{out:?}");
        assert_eq!(read_json(&file)["schema_version"], json!(1));
        assert!(!app.data.join("harness-tools.json").exists(), "never written");
        assert!(!app.dir.join("realhome").exists());
    }

    /// A look at a home that is there with no `settings.json` makes none;
    /// one whose `schema_version` is the member's own keeps it as it is,
    /// never rewritten.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_look_makes_no_settings_file_and_never_changes_one_that_has_its_defaults() {
        let app = App::new("heal-none");
        std::fs::create_dir_all(app.config()).unwrap();
        let file = app.config().join("settings.json");
        assert_eq!(app.ask(HarnessSignInAction::Status).await.state, HARNESS_SIGNED_OUT);
        assert!(!file.exists(), "a look makes no settings.json");
        let own = "{\"schema_version\":1,\"mcpServers\":{},\"mine\":true}";
        std::fs::write(&file, own).unwrap();
        assert_eq!(app.ask(HarnessSignInAction::Status).await.state, HARNESS_SIGNED_OUT);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), own, "nothing to add: left byte for byte");
        // A look at a home never made still makes nothing.
        let fresh = App::new("heal-fresh");
        assert_eq!(fresh.ask(HarnessSignInAction::Status).await.state, HARNESS_SIGNED_OUT);
        assert!(!fresh.data.exists());
    }

    /// `pill-node sign-in muse --status`, with the hub's settings kept in
    /// the node's store and a `settings.json` an earlier node left with no
    /// `schema_version`: healed before Muse runs, and it answers.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_sign_in_command_heals_a_settings_file_before_it_runs_muse() {
        let app = App::new("heal-cli");
        std::fs::create_dir_all(&app.data).unwrap();
        let store = crate::store::Store::open(&app.data.join("node.sqlite3")).unwrap();
        store.set_meta("settings", &serde_json::to_string(&app.settings).unwrap()).unwrap();
        drop(store);
        std::fs::create_dir_all(app.config()).unwrap();
        let file = app.config().join("settings.json");
        std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
        cli(Cli { harness: "muse".into(), action: CliAction::Status }, &app.data).await.unwrap();
        let healed = read_json(&file);
        assert_eq!(healed["schema_version"], json!(1));
        assert_eq!(healed["mcpServers"]["mine"]["command"], json!("my-own-mcp"));
        assert_eq!(app.runs().len(), 1, "Muse ran, and answered");
        assert!(!app.data.join("harness-tools.json").exists());
    }

    /// The live node's case: the hub sent a bare Muse table (no home, no
    /// tools), so the stored settings name no MCP file and heal nothing;
    /// the settings a sign-in runs with ([`cli_settings`]: those pill ships
    /// where the stored ones name no home) do, and heal a `settings.json`
    /// lacking its `schema_version`. Pins that the heal is given the
    /// settings the sign-in resolves, never the bare ones it was sent.
    #[tokio::test]
    async fn a_bare_table_from_the_hub_still_heals_through_the_settings_a_sign_in_runs_with() {
        let dir = std::env::temp_dir().join(format!("pill-signin-bare-{}", uuid::Uuid::new_v4()));
        let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let bare = Settings { harnesses: vec![HarnessSettings { harness: "muse".into(), ..HarnessSettings::default() }], ..Settings::default() };
        let file = dir.join("node/homes/muse/xdg/config/muse/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
        heal_before_run(&bare, "muse", &paths).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SETTINGS_WITHOUT_SCHEMA, "the bare table names no MCP file: nothing healed");
        heal_before_run(&cli_settings(bare, "muse"), "muse", &paths).await.unwrap();
        let healed = read_json(&file);
        assert_eq!(healed["schema_version"], json!(1));
        assert_eq!(healed["mcpServers"], json!({ "mine": { "command": "my-own-mcp" } }));
        assert_eq!(healed["theme"], json!("dark"));
        assert!(!dir.join("node/harness-tools.json").exists());
        assert!(!dir.join("realhome").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `pill-node sign-in muse`, then `--logout`, each with a
    /// `settings.json` left with no `schema_version`: healed before Muse
    /// runs each time (the stand-in ends at once otherwise), signed in and
    /// then out, the member's servers and keys kept. Muse runs in a clean
    /// config root of its own ([`CleanConfig`]); its login is carried back
    /// to the home's, and its sign-out takes the home's away.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_sign_in_command_heals_before_it_signs_in_and_before_it_signs_out() {
        let app = App::new("heal-cli-in-out");
        std::fs::create_dir_all(&app.data).unwrap();
        let store = crate::store::Store::open(&app.data.join("node.sqlite3")).unwrap();
        store.set_meta("settings", &serde_json::to_string(&app.settings).unwrap()).unwrap();
        drop(store);
        std::fs::create_dir_all(app.config()).unwrap();
        let file = app.config().join("settings.json");
        std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
        // Approved as soon as it is asked (beside the stand-in: the clean
        // root it runs in is made for it alone).
        std::fs::write(app.dir.join("bin/approve"), "").unwrap();
        cli(Cli { harness: "muse".into(), action: CliAction::SignIn }, &app.data).await.unwrap();
        assert!(app.config().join("auth.json").is_file(), "signed in, carried back to the home");
        let runs = app.runs();
        assert!(!runs.is_empty() && runs.iter().all(|run| Path::new(run).starts_with(app.data.join("homes/muse/xdg")) && Path::new(run) != app.config().parent().unwrap()), "{runs:?}");
        assert!(runs.iter().all(|run| !Path::new(run).exists()), "each clean root gone after");
        assert_eq!(read_json(&file)["schema_version"], json!(1));
        assert_eq!(read_json(&file)["mcpServers"]["mine"]["command"], json!("my-own-mcp"));

        std::fs::write(&file, SETTINGS_WITHOUT_SCHEMA).unwrap();
        cli(Cli { harness: "muse".into(), action: CliAction::Logout }, &app.data).await.unwrap();
        assert!(!app.config().join("auth.json").exists(), "signed out");
        let healed = read_json(&file);
        assert_eq!(healed["schema_version"], json!(1));
        assert_eq!(healed["theme"], json!("dark"));
        assert!(!app.data.join("harness-tools.json").exists());
    }

    /// `pill-node sign-in muse --status` on a home never made makes nothing:
    /// no home, no `settings.json`, and Muse is never run.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_sign_in_commands_look_at_a_home_never_made_makes_nothing() {
        let app = App::new("heal-cli-none");
        std::fs::create_dir_all(&app.data).unwrap();
        let store = crate::store::Store::open(&app.data.join("node.sqlite3")).unwrap();
        store.set_meta("settings", &serde_json::to_string(&app.settings).unwrap()).unwrap();
        drop(store);
        cli(Cli { harness: "muse".into(), action: CliAction::Status }, &app.data).await.unwrap();
        assert!(!app.data.join("homes/muse").exists());
        assert!(app.runs().is_empty(), "Muse never ran");
    }
}
