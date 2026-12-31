//! WhatsApp (`wacli`, `dev.pill.wacli`) on this node: its quiet background
//! sync, and its new-message trigger read from the profile's own store.
//!
//! - **One quiet sync per linked profile, the node's own.** Once a profile
//!   is linked (its store holds `session.db`) and any run of it, its
//!   host's check or a trigger of it comes here, the node keeps
//!   `wacli sync --follow --presence-mode quiet` running for it: outbound
//!   only (WhatsApp's own websocket; never a webhook, which the manifest
//!   blocks and these words never name), no presence broadcast, restarted
//!   after a backoff (2 s, doubling, at most 5 min) and parked after five
//!   failures within five minutes until the profile is next used. It is
//!   the host's own step: never a caller's words, never held to a level's
//!   read-only switch, so a read-only grant reads a store that is up to
//!   date while it still cannot sync, send or write. Kept in
//!   `<data>/integrations/background/<integration>/<profile>.json`
//!   (`0600`, no secret in it), so it starts again with the node.
//! - **Out of the way.** A writable run that needs the store's lock and
//!   is not handed to the running sync (a backfill, `history`, a group
//!   change, `store cleanup`) pauses it while it runs ([`pause`]). So does
//!   a call from elsewhere that would be handed to it where the system's
//!   sandbox cannot let it reach the sync's socket alone (Linux). A sign-in
//!   or sign-out stops it ([`disarm`]) until the host's check passes again;
//!   a sync that says the profile is signed out stops itself the same way.
//!   Removing the profile stops it.
//! - **Started again from an upgrade.** An install that turns `wacli`'s
//!   link in the node's own installs to another file ([`refresh_program`])
//!   ends each sync started from the file before and starts it again from
//!   the new one; one already running the file linked now is left alone.
//! - **New messages, from the store.** wacli prints no message stream of
//!   its own. Its `messages.new` trigger reads the store with the
//!   manifest's own `messages list --asc --after {cursor}` (oldest first,
//!   a rewound window paged by time, each message passed on once by its
//!   id, never one already there when the trigger began) and passes
//!   each one on as one event ([`message_events`]): `id`, `chat_jid`,
//!   `sender_jid`, `is_from_me`, `text`, `created_at`. A phone number's
//!   LID (`…@lid`) is put as its phone-number JID where the profile's own
//!   session knows it (`contacts resolve`, [`apply_resolutions`]), so one
//!   person's chat is one thread whichever identity a message came under.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::integrations_exec::{with_dirs, IntegrationRunSpec};
use serde_json::{Map, Value};
use tokio::io::AsyncReadExt;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{Clipboard, Runner};

/// wacli's ids: the catalog's and the manifest's.
const IDS: [&str; 2] = ["wacli", "dev.pill.wacli"];
/// The program the manifest runs.
const PROGRAM: &str = "wacli";
/// The node's own sync: quiet, following, nothing else.
pub(crate) const SYNC_ARGS: [&str; 4] = ["sync", "--follow", "--presence-mode", "quiet"];
/// wacli's own read-only switch, a level's (`runtime.tier_runtime`).
const READ_ONLY_ENV: &str = "WACLI_READONLY";
/// The flag a profile's store is named with (`profiles.config_dir_flag`).
const STORE_FLAG: &str = "--store";
/// What a linked store holds.
const SESSION_DB: &str = "session.db";
/// The socket in a store its running sync takes other calls' work on.
const SEND_SOCK: &str = ".send.sock";
/// What wacli leaves in a store WhatsApp revoked.
const SESSION_REVOKED: &str = "SESSION_REVOKED";
/// Where the node keeps what it runs in the background, under its
/// integrations folder.
pub(crate) const BACKGROUND: &str = "background";
/// wacli's trigger read from its store.
pub(crate) const MESSAGES_TRIGGER: &str = "messages.new";
/// How far before its cursor the trigger reads again: a message stored
/// late (delivered on reconnect, sent while the phone was offline) is
/// still passed on, once, by its id.
pub(crate) const TAIL_REWIND_SECS: i64 = 10 * 60;
/// How often the trigger reads the store while its reads work: a message
/// is passed on within a few seconds of the sync storing it. A read is
/// local and takes no lock, so it never waits on WhatsApp; one that fails
/// waits at the trigger's own interval, as any poll does.
pub(crate) const TAIL_EVERY: Duration = Duration::from_secs(2);
/// The most pages of new messages one read of the store takes (the
/// manifest's `--limit` each); past them, the rest is read next time.
pub(crate) const TAIL_PAGES_MOST: usize = 10;
/// The most LIDs one `contacts resolve` is asked for; more are asked for in
/// as many runs as it takes.
pub(crate) const RESOLVE_MOST: usize = 64;
/// What the sync said last, kept to tell why it ended.
const STDERR_TAIL: usize = 4096;
/// How long a run waits for the sync to make way.
const YIELD_WAIT: Duration = Duration::from_secs(20);
/// wacli's flags that take a value, before its subcommand.
const VALUE_FLAGS: [&str; 4] = ["--timeout", "--lock-wait", "--store", "--account"];

/// How the sync is timed: the product's, or a test's.
#[derive(Clone, Debug)]
pub(crate) struct Timing {
    pub(crate) backoff_first: Duration,
    pub(crate) backoff_most: Duration,
    /// A sync that ran this long before it ended starts its count afresh.
    pub(crate) stable_after: Duration,
    pub(crate) crash_failures: usize,
    pub(crate) crash_window: Duration,
    /// How long it has after `SIGTERM` before `SIGKILL`.
    pub(crate) grace: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { backoff_first: Duration::from_secs(2), backoff_most: Duration::from_secs(300), stable_after: Duration::from_secs(60), crash_failures: 5, crash_window: Duration::from_secs(300), grace: Duration::from_secs(3) }
    }
}

impl Timing {
    fn backoff(&self, attempt: u32) -> Duration {
        self.backoff_first.saturating_mul(1u32 << attempt.saturating_sub(1).min(16)).min(self.backoff_most)
    }
}

/// Whether a run is wacli's.
pub(crate) fn is_wacli(run: &IntegrationRunSpec) -> bool {
    IDS.contains(&run.integration_id.as_str()) && run.program == PROGRAM
}

fn truthy(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

/// Whether a run is held to wacli's own read-only mode.
pub(crate) fn read_only(run: &IntegrationRunSpec) -> bool {
    run.env_defaults.get(READ_ONLY_ENV).is_some_and(|value| truthy(value))
        || run.prefix_args.iter().chain(&run.fixed_args).any(|word| word == "--read-only" || word.strip_prefix("--read-only=").is_some_and(truthy))
}

/// What a run of wacli needs of the background sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// Nothing: a read, or a write the running sync is handed.
    Nothing,
    /// Its store's lock, for as long as it runs.
    Pause,
    /// A sign-in or sign-out: the sync stops until the host's check
    /// passes again.
    Stop,
}

/// The words of a call that are no flags: its subcommands and arguments.
fn words(argv: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut skip = false;
    let mut rest = false;
    for word in argv {
        if rest {
            out.push(word.as_str());
        } else if skip {
            skip = false;
        } else if word == "--" {
            rest = true;
        } else if word.starts_with('-') && word.len() > 1 {
            skip = VALUE_FLAGS.contains(&word.as_str());
        } else {
            out.push(word.as_str());
        }
    }
    out
}

/// Whether a boolean flag is on among a call's words (`--dry-run`,
/// `--dry-run=true`).
fn flag_on(argv: &[String], flag: &str) -> bool {
    argv.iter().take_while(|word| *word != "--").any(|word| word == flag || word.strip_prefix(flag).and_then(|rest| rest.strip_prefix('=')).is_some_and(truthy))
}

/// How a call of wacli v0.31.0 uses the running sync's socket
/// ([`SEND_SOCK`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Delegate {
    /// It never dials it: a lock-free read, or a call that needs the sync
    /// paused or stopped.
    None,
    /// Handed to the sync over it while one runs, else it takes the store's
    /// lock itself.
    OrLock,
    /// It asks the running sync over it alone.
    Only,
}

/// How a call uses the running sync's socket. A read-only one only asks after
/// the sync: wacli refuses its writes itself, and downloads media with
/// neither the socket nor the store's lock.
pub(crate) fn delegate_of(run: &IntegrationRunSpec, argv: &[String]) -> Delegate {
    let said = words(argv);
    match (said.first().copied(), said.get(1).copied()) {
        (Some("sync"), Some("health")) => Delegate::Only,
        _ if read_only(run) => Delegate::None,
        (Some("send" | "presence"), _)
        | (Some("poll"), Some("vote"))
        | (Some("profile"), Some("picture-info"))
        | (Some("media"), Some("download"))
        | (Some("messages"), Some("edit" | "pin"))
        | (Some("chats"), Some("archive" | "unarchive" | "pin" | "unpin" | "mute" | "unmute" | "mark-read" | "mark-unread"))
        | (Some("contacts"), Some("save" | "check")) => Delegate::OrLock,
        _ => Delegate::None,
    }
}

/// The one local socket a proxied call may connect to: its own store's
/// [`SEND_SOCK`], for a call that dials it ([`delegate_of`]) where the
/// system's sandbox can name it alone. `profile_dir` is the run's own.
///
/// What is asked over it is done by the sync, which is in no sandbox: it
/// opens the file a `send file` names itself, so Pill's check of the call's
/// words is all that holds that path, and the socket takes any send, edit or delete.
/// So a read-only run is never given it for a call that could do without:
/// `sync health` alone, which has no other way.
pub(crate) fn delegate_socket(runner: &Runner, run: &IntegrationRunSpec, argv: &[String], profile_dir: &Path) -> Option<PathBuf> {
    delegate_socket_for(runner, run, argv, profile_dir, crate::integration_egress::supports_unix_socket_allowlist())
}

/// [`delegate_socket`], told whether the sandbox can. None unless the store
/// is a real folder in the profile's own, links followed, and the socket is
/// its own, no link of either kind
/// ([`crate::integration_egress::socket_is_its_own`]); one not there yet (the
/// sync is just starting) is still named.
fn delegate_socket_for(runner: &Runner, run: &IntegrationRunSpec, argv: &[String], profile_dir: &Path, allow_unix_socket: bool) -> Option<PathBuf> {
    if !allow_unix_socket || !is_wacli(run) || delegate_of(run, argv) == Delegate::None {
        return None;
    }
    let store = store_dir(runner, run).filter(|store| store.is_absolute())?;
    let store = std::fs::canonicalize(store).ok()?;
    if !store.starts_with(std::fs::canonicalize(profile_dir).ok()?) {
        return None;
    }
    Some(store.join(SEND_SOCK)).filter(|socket| crate::integration_egress::plain_path(socket) && crate::integration_egress::socket_is_its_own(socket))
}

/// What a call needs of the sync, as wacli v0.31.0 takes its store's lock:
/// a read-only one, nothing; `auth logout`, its stop; a write that takes
/// the lock itself, a pause. Handed to a running sync over its socket
/// ([`delegate_of`]), so needing nothing: `send`, `presence`, `poll vote`,
/// `profile picture-info`, `media download`, `messages edit` and `pin`, `chats`
/// archive, pin, mute and mark-read and their opposites, `contacts save` and
/// `check`. Lock-free reads (`poll show`) need nothing either, `sync health` (which asks the running sync) included.
/// `messages delete` and `revoke`, and `groups info`, may be handed over too,
/// but not every one (`--delete-media`, a message the store does not have): each
/// still pauses it, and then takes the lock itself.
/// Where the sandbox cannot let a call from elsewhere reach that socket
/// alone (Linux), one that would be handed over needs a pause instead.
pub(crate) fn need_of(run: &IntegrationRunSpec, argv: &[String]) -> Need {
    need_of_for(run, argv, crate::integration_egress::supports_unix_socket_allowlist())
}

/// [`need_of`], told whether the sandbox can let a proxied call reach the
/// sync's socket. Where it cannot, a proxied `sync health` finds no sync to
/// ask and says so: it has no other way, a pause would only end what it asks
/// after, and Linux's filter is never loosened for it (Landlock does not
/// hold a pathname socket's `connect()`).
pub(crate) fn need_of_for(run: &IntegrationRunSpec, argv: &[String], allow_unix_socket: bool) -> Need {
    // A read-only one takes no lock, `media download` included.
    if read_only(run) {
        return Need::Nothing;
    }
    if run.proxied && !allow_unix_socket && delegate_of(run, argv) == Delegate::OrLock {
        return Need::Pause;
    }
    let said = words(argv);
    match (said.first().copied(), said.get(1).copied(), said.get(2).copied()) {
        (Some("auth"), Some("status"), _) => Need::Nothing,
        (Some("auth"), Some("logout"), _) => Need::Stop,
        // A sign-in on a linked store syncs as it starts: the lock.
        (Some("auth"), _, _) => Need::Pause,
        (Some("sync"), Some("health"), _) => Need::Nothing,
        (Some("sync" | "channels"), _, _) => Need::Pause,
        (Some("history"), Some("coverage" | "fill"), _) => Need::Nothing,
        (Some("history"), _, _) => Need::Pause,
        (Some("groups"), Some("list"), _) | (Some("groups"), Some("participants"), Some("list")) => Need::Nothing,
        (Some("groups"), Some(_), _) => Need::Pause,
        (Some("store"), Some("cleanup"), _) | (Some("chats"), Some("cleanup"), _) => Need::Pause,
        (Some("media"), Some("retry" | "backfill"), _) => Need::Pause,
        (Some("contacts"), Some("refresh" | "alias" | "tags"), _) => Need::Pause,
        (Some("contacts"), Some("import-system"), _) if !flag_on(argv, "--dry-run") => Need::Pause,
        (Some("messages"), Some("delete" | "revoke" | "forward" | "purge"), _) => Need::Pause,
        (Some("profile"), Some("set-picture" | "remove-picture" | "set-about" | "set-name" | "get-about" | "business"), _) => Need::Pause,
        (Some("doctor"), _, _) if flag_on(argv, "--connect") => Need::Pause,
        _ => Need::Nothing,
    }
}

// ------------------------------------------------------- the background sync

type Key = (PathBuf, String, String);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Control {
    /// Runs it makes way for, now.
    pauses: usize,
    /// Parked after too many failures: started again when next used.
    parked: bool,
    stopped: bool,
    /// Its sync is starting or running: set only while no run waits for it
    /// to make way, in the same change that checks so.
    running: bool,
    /// Moved to start it again from the program linked now: an install
    /// upgraded it ([`refresh_program`]).
    reload: u64,
}

/// What a program is on this machine: the file it resolves to, its length
/// and when it was last written (as `mcp_host`'s print of an Integration's
/// program). The same link to the same file is the same.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ProgramId {
    path: PathBuf,
    len: u64,
    modified: u128,
}

fn program_id(path: &Path) -> Option<ProgramId> {
    let resolved = std::fs::canonicalize(path).ok()?;
    let meta = std::fs::metadata(&resolved).ok()?;
    let modified = meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |since| since.as_nanos());
    Some(ProgramId { path: resolved, len: meta.len(), modified })
}

struct Managed {
    spec: Mutex<IntegrationRunSpec>,
    control: watch::Sender<Control>,
    timing: Timing,
    /// The program its sync was last started from (kept after it ended,
    /// so one parked on it is never started again from the same file): none
    /// before one started.
    started_program: Mutex<Option<ProgramId>>,
}

/// The syncs this node keeps, and the profiles it may not start one for,
/// under one lock: a profile is held back in the same change that takes
/// its sync away, so no run in between starts it again.
#[derive(Default)]
struct Registry {
    syncs: HashMap<Key, Arc<Managed>>,
    /// Signed out, signing in, or removed on this node: never started
    /// again until the host's check passes ([`signed_in`]).
    held: HashSet<Key>,
    /// How often each was held back so far: a check that began before the
    /// last time says nothing of the profile since. Never let go of, or a
    /// check begun before would read none as the count it began with.
    holds: HashMap<Key, u64>,
}

impl Registry {
    fn hold(&mut self, key: &Key) {
        self.held.insert(key.clone());
        *self.holds.entry(key.clone()).or_default() += 1;
    }
}

fn registry() -> &'static Mutex<Registry> {
    static SYNCS: OnceLock<Mutex<Registry>> = OnceLock::new();
    SYNCS.get_or_init(Mutex::default)
}

/// Held while a sync's words are kept or forgotten on the disk, with what
/// says which it is to be: the file is always of the sync there is. Taken
/// before the registry's lock, never under it.
fn files() -> &'static Mutex<()> {
    static FILES: Mutex<()> = Mutex::new(());
    &FILES
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn key_of(runner: &Runner, integration: &str, profile: &str) -> Key {
    (runner.data.clone(), integration.to_owned(), profile.to_owned())
}

/// The node's own sync of a profile, from any run of it: its words
/// alone, on its host, never at a level's read-only switch.
pub(crate) fn sync_spec(run: &IntegrationRunSpec) -> IntegrationRunSpec {
    let mut spec = run.clone();
    spec.argv = SYNC_ARGS.iter().map(|word| (*word).to_owned()).collect();
    spec.proxied = false;
    spec.env_defaults.remove(READ_ONLY_ENV);
    spec.prefix_args.retain(|word| word != "--read-only" && !word.starts_with("--read-only="));
    spec.arg_bindings = Default::default();
    spec
}

/// The store a profile's runs name (`--store <folder>`), its folders
/// filled in: none when its runs name none.
fn store_dir(runner: &Runner, run: &IntegrationRunSpec) -> Option<PathBuf> {
    let dir = runner.profile_dir(&run.integration_id, &run.profile).ok()?;
    let shared = runner.shared_dir(&run.integration_id).ok()?;
    let (dir_text, shared_text) = (dir.to_str()?.to_owned(), shared.to_str()?.to_owned());
    let mut words = run.prefix_args.iter();
    while let Some(word) = words.next() {
        let value = if word == STORE_FLAG { words.next().cloned() } else { word.strip_prefix("--store=").map(str::to_owned) };
        if let Some(value) = value {
            return Some(PathBuf::from(with_dirs(&value, &dir_text, &shared_text)));
        }
    }
    None
}

/// Whether a profile's store is linked to a WhatsApp account: it holds a
/// session, and WhatsApp has not revoked it (wacli's `SESSION_REVOKED`).
fn linked(runner: &Runner, run: &IntegrationRunSpec) -> bool {
    store_dir(runner, run).is_some_and(|store| std::fs::symlink_metadata(store.join(SESSION_DB)).is_ok_and(|meta| meta.is_file()) && std::fs::symlink_metadata(store.join(SESSION_REVOKED)).is_err())
}

/// Whether what `wacli --json auth status` printed says it is signed in.
pub(crate) fn says_authenticated(stdout: &str) -> bool {
    serde_json::from_str::<Value>(stdout.trim()).ok().and_then(|said| said.pointer("/data/authenticated").and_then(Value::as_bool)) == Some(true)
}

fn kept_file(runner: &Runner, integration: &str, profile: &str) -> Result<PathBuf, String> {
    let integration = super::integration_ok(integration)?;
    pill_proto::integrations_exec::profile_key_check(profile)?;
    Ok(runner.data.join(super::DIR).join(BACKGROUND).join(integration).join(format!("{profile}.json")))
}

/// What the node runs for a profile, kept for its next start: `0600`, in
/// `0700` folders, written beside and renamed into place.
fn keep(runner: &Runner, spec: &IntegrationRunSpec) -> Result<(), String> {
    use std::io::Write as _;
    let file = kept_file(runner, &spec.integration_id, &spec.profile)?;
    let root = runner.data.join(super::DIR);
    for folder in [root.clone(), root.join(BACKGROUND), file.parent().map(Path::to_path_buf).unwrap_or_default()] {
        super::private_dir(&folder)?;
    }
    let bytes = serde_json::to_vec_pretty(spec).map_err(|err| err.to_string())?;
    let temp = file.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let written = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut out = options.open(&temp)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
        std::fs::rename(&temp, &file)
    })();
    written.map_err(|err| {
        let _ = std::fs::remove_file(&temp);
        format!("WhatsApp's background sync could not be kept: {err}")
    })
}

fn forget(runner: &Runner, integration: &str, profile: &str) {
    if let Ok(file) = kept_file(runner, integration, profile)
        && std::fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file())
    {
        let _ = std::fs::remove_file(file);
    }
}

/// The background sync of the profile a run names, started (or its words
/// brought up to date, or unparked) when the profile is linked, unless it
/// was signed out on this node since its host's check last passed. Never
/// fails a run: what goes wrong is logged.
pub(crate) fn arm(runner: &Runner, run: &IntegrationRunSpec) {
    arm_with(runner, run, Timing::default());
}

pub(crate) fn arm_with(runner: &Runner, run: &IntegrationRunSpec, timing: Timing) {
    if !is_wacli(run) || !linked(runner, run) {
        return;
    }
    let key = key_of(runner, &run.integration_id, &run.profile);
    let spec = sync_spec(run);
    let managed = {
        let mut registry = locked(registry());
        if registry.held.contains(&key) {
            return;
        }
        let running = registry.syncs.get(&key).filter(|managed| !managed.control.borrow().stopped).cloned();
        match running {
            Some(managed) => {
                let changed = {
                    let mut kept = locked(&managed.spec);
                    let changed = *kept != spec;
                    *kept = spec.clone();
                    changed
                };
                managed.control.send_if_modified(|control| std::mem::replace(&mut control.parked, false));
                if !changed {
                    return;
                }
                managed
            }
            None => {
                let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
                let managed = Arc::new(Managed { spec: Mutex::new(spec.clone()), control: watch::Sender::new(Control::default()), timing, started_program: Mutex::new(None) });
                registry.syncs.insert(key.clone(), managed.clone());
                let own = Runner { data: runner.data.clone(), path: runner.path.clone(), clipboard: Clipboard::Unavailable, mcp: None };
                handle.spawn(supervise(own, key.clone(), managed.clone()));
                managed
            }
        }
    };
    // Kept outside the registry's lock, and only while it is still the
    // profile's: one taken away meanwhile leaves no file, nor touches that of
    // another started since.
    let _file = locked(files());
    let still = locked(registry()).syncs.get(&key).is_some_and(|kept| Arc::ptr_eq(kept, &managed));
    if !still {
        return;
    }
    let spec = locked(&managed.spec).clone();
    if let Err(why) = keep(runner, &spec) {
        tracing::warn!(profile = %spec.profile, "{why}");
    }
}

/// How often a profile was held back by now: read as its check's order
/// comes, before anything else of it ([`signed_in`]).
pub(crate) fn holds_of(runner: &Runner, run: &IntegrationRunSpec) -> u64 {
    locked(registry()).holds.get(&key_of(runner, &run.integration_id, &run.profile)).copied().unwrap_or(0)
}

/// The host's check of a profile passed: it may start again. `holds`: how
/// often it was held back as the check began ([`holds_of`]). Held back since
/// (a sign-in, a sign-out, its removal, which may still wait for the sync to
/// stop), the check is of what was before, and it stays so.
pub(crate) fn signed_in(runner: &Runner, run: &IntegrationRunSpec, holds: u64) {
    if !is_wacli(run) {
        return;
    }
    let key = key_of(runner, &run.integration_id, &run.profile);
    {
        let mut registry = locked(registry());
        if registry.holds.get(&key).copied().unwrap_or(0) != holds {
            return;
        }
        registry.held.remove(&key);
    }
    arm(runner, run);
}

/// A profile's background sync stopped and forgotten, waited for until it
/// has ended. `hold`: not started again until the host's check passes (a
/// sign-in, a sign-out, the profile removed); held back in the same
/// change that takes it away, so no run in between starts it again.
pub(crate) async fn disarm(runner: &Runner, integration: &str, profile: &str, hold: bool) {
    if !IDS.contains(&integration) {
        return;
    }
    let key = key_of(runner, integration, profile);
    let managed = {
        let _file = locked(files());
        let managed = {
            let mut registry = locked(registry());
            if hold {
                registry.hold(&key);
            }
            registry.syncs.remove(&key)
        };
        forget(runner, integration, profile);
        managed
    };
    if let Some(managed) = managed {
        managed.control.send_modify(|control| control.stopped = true);
        ended(&managed).await;
    }
}

/// A run's hold on a paused sync: it starts again once every hold is let go.
pub(crate) struct Paused(Option<Arc<Managed>>);

impl Drop for Paused {
    fn drop(&mut self) {
        if let Some(managed) = self.0.take() {
            managed.control.send_modify(|control| control.pauses = control.pauses.saturating_sub(1));
        }
    }
}

/// The profile's sync made to wait, for a run that takes its store's
/// lock: once it has ended (or [`YIELD_WAIT`] passed), until the hold is
/// let go.
pub(crate) async fn pause(runner: &Runner, run: &IntegrationRunSpec) -> Paused {
    let managed = locked(registry()).syncs.get(&key_of(runner, &run.integration_id, &run.profile)).cloned();
    let Some(managed) = managed else { return Paused(None) };
    managed.control.send_modify(|control| control.pauses += 1);
    ended(&managed).await;
    Paused(Some(managed))
}

async fn ended(managed: &Managed) {
    let mut control = managed.control.subscribe();
    let _ = tokio::time::timeout(YIELD_WAIT, control.wait_for(|control| !control.running)).await;
}

/// Whether a profile's sync is running now (tests, and what the node says).
#[cfg_attr(not(all(test, unix)), allow(dead_code))]
pub(crate) fn running(runner: &Runner, integration: &str, profile: &str) -> bool {
    locked(registry()).syncs.get(&key_of(runner, integration, profile)).is_some_and(|managed| managed.control.borrow().running)
}

/// An install linked `program` anew in the node's own installs under
/// `data` (`<data>/integrations/bin/<program>`): each sync of it running
/// (or parked) that was last started from another file is ended and
/// started again from the one linked now, a parked one unparked. One last
/// started from the file linked now is never touched (running, or parked
/// failing on it), so reconciling the same version again ends nothing and
/// unparks nothing. Says how many were started again.
pub(crate) fn refresh_program(data: &Path, program: &str) -> usize {
    let Some(current) = program_id(&data.join(super::DIR).join(super::BIN).join(program)) else { return 0 };
    // Taken out of the registry first: never held while a sync is told.
    let syncs: Vec<Arc<Managed>> = locked(registry()).syncs.iter().filter(|((at, _, _), _)| at == data).map(|(_, managed)| managed.clone()).collect();
    let mut restarted = 0;
    for managed in syncs {
        if locked(&managed.spec).program != program || locked(&managed.started_program).as_ref() == Some(&current) {
            continue;
        }
        let told = managed.control.send_if_modified(|c| {
            if c.stopped || !(c.running || c.parked) {
                return false;
            }
            c.reload = c.reload.wrapping_add(1);
            c.parked = false;
            true
        });
        restarted += usize::from(told);
    }
    restarted
}

/// At the node's start: every profile's sync it kept, started again where
/// the profile is still linked.
pub(crate) fn resume(data: &Path) {
    resume_with(&Runner::of_data(data));
}

fn resume_with(runner: &Runner) {
    let dir = runner.data.join(super::DIR).join(BACKGROUND);
    for integration in IDS {
        let Ok(entries) = std::fs::read_dir(dir.join(integration)) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") || !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let Some(spec) = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<IntegrationRunSpec>(&bytes).ok()) else { continue };
            let named = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
            // Its own file names it: one moved or edited to name another is
            // passed over.
            if !is_wacli(&spec) || spec.integration_id != integration || spec.profile != named {
                continue;
            }
            arm(runner, &spec);
        }
    }
}

/// The sync, kept running for as long as it is armed.
async fn supervise(runner: Runner, key: Key, managed: Arc<Managed>) {
    let timing = managed.timing.clone();
    let mut control = managed.control.subscribe();
    let mut failures: VecDeque<Instant> = VecDeque::new();
    let mut attempt = 0u32;
    loop {
        let Ok(now) = control.wait_for(|c| c.stopped || (c.pauses == 0 && !c.parked)).await.map(|c| *c) else { return };
        if now.stopped {
            return;
        }
        // Running from here, unless a run asked it to make way since.
        let mut go = false;
        let mut reload = 0;
        managed.control.send_if_modified(|c| {
            go = !(c.stopped || c.parked || c.pauses > 0);
            c.running |= go;
            reload = c.reload;
            go
        });
        if !go {
            continue;
        }
        let spec = locked(&managed.spec).clone();
        let started = Instant::now();
        let said = match start(&runner, &spec, &managed.started_program) {
            Err(why) => {
                managed.control.send_modify(|c| c.running = false);
                why
            }
            Ok((mut child, prepared)) => {
                let group = child.id().and_then(|pid| i32::try_from(pid).ok());
                let stderr = child.stderr.take().map(|err| tokio::spawn(tail(err)));
                // Ended to make way for a run, to stop, or to start again
                // from an upgraded program.
                let made_way = tokio::select! {
                    _ = child.wait() => false,
                    _ = control.wait_for(|c| c.stopped || c.pauses > 0 || c.reload != reload) => true,
                };
                if made_way {
                    crate::routines::terminate_process_group_within(&mut child, group, timing.grace, timing.grace).await;
                }
                let said = match stderr {
                    Some(task) => tokio::time::timeout(Duration::from_secs(1), task).await.ok().and_then(Result::ok).unwrap_or_default(),
                    None => String::new(),
                };
                let status = child.try_wait().ok().flatten();
                drop(prepared);
                managed.control.send_modify(|c| c.running = false);
                if made_way {
                    failures.clear();
                    attempt = 0;
                    continue;
                }
                let how = status.and_then(|status| status.code()).map_or_else(|| "it was ended".to_owned(), |code| format!("it exited with code {code}"));
                let said = runner.redact(said.trim());
                if said.is_empty() { how } else { format!("{how}: {}", last_chars(&said, 400)) }
            }
        };
        if says_signed_out(&said) {
            tracing::info!(profile = %spec.profile, "WhatsApp's background sync stopped: the profile is signed out");
            let _file = locked(files());
            {
                let mut registry = locked(registry());
                registry.hold(&key);
                if registry.syncs.get(&key).is_some_and(|kept| Arc::ptr_eq(kept, &managed)) {
                    registry.syncs.remove(&key);
                }
            }
            forget(&runner, &spec.integration_id, &spec.profile);
            return;
        }
        if started.elapsed() >= timing.stable_after {
            failures.clear();
            attempt = 0;
        }
        let at = Instant::now();
        failures.push_back(at);
        while failures.front().is_some_and(|first| at.duration_since(*first) > timing.crash_window) {
            failures.pop_front();
        }
        attempt += 1;
        let parked = failures.len() >= timing.crash_failures;
        tracing::info!(profile = %spec.profile, attempt, parked, "WhatsApp's background sync ended: {said}");
        if parked {
            failures.clear();
            attempt = 0;
            managed.control.send_modify(|c| c.parked = true);
            continue;
        }
        tokio::select! {
            _ = tokio::time::sleep(timing.backoff(attempt)) => {}
            _ = control.wait_for(|c| c.stopped) => return,
        }
    }
}

/// The last `most` characters of `text`.
fn last_chars(text: &str, most: usize) -> &str {
    let count = text.chars().count();
    match text.char_indices().nth(count.saturating_sub(most)) {
        Some((at, _)) if count > most => &text[at..],
        _ => text,
    }
}

/// Whether what the sync said means its profile is signed out.
fn says_signed_out(said: &str) -> bool {
    let lower = said.to_ascii_lowercase();
    lower.contains("not authenticated") || lower.contains("logged out")
}

/// The sync started: its own process group, nothing on its input or its
/// output, what it says kept to tell why it ended. What its program is
/// ([`program_id`]) goes in `started` once it is found, before it runs: a
/// link turned meanwhile is seen as changed, never as the one it runs, and
/// a program that cannot start or crashes is known as the one that failed.
fn start(runner: &Runner, spec: &IntegrationRunSpec, started: &Mutex<Option<ProgramId>>) -> Result<(tokio::process::Child, super::Prepared), String> {
    let prepared = runner.prepare(spec, &spec.argv, true, false).map_err(|why| runner.redact(&why))?;
    *locked(started) = program_id(&prepared.program);
    // Never a webhook, whatever a kept file's fixed or profile words say:
    // checked on the very words about to run.
    if prepared.args.iter().any(|word| word.to_ascii_lowercase().starts_with("--webhook")) {
        return Err("WhatsApp's background sync was refused: its words name a webhook".into());
    }
    let mut command = super::confined_command(&prepared, None)?;
    command.env_clear().envs(&prepared.env).current_dir(&prepared.cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("{} could not start: {err}", prepared.program.display()))?;
    Ok((child, prepared))
}

async fn tail(mut from: tokio::process::ChildStderr) -> String {
    let mut kept: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(read) = from.read(&mut buf).await {
        if read == 0 {
            break;
        }
        kept.extend_from_slice(&buf[..read]);
        if kept.len() > STDERR_TAIL {
            kept.drain(..kept.len() - STDERR_TAIL);
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

// ---------------------------------------------------- the new-message trigger

/// Whether a trigger is wacli's `messages.new`, read from its store.
pub(crate) fn tails_store(run: &pill_proto::wire::IntegrationTriggerRun) -> bool {
    is_wacli(&run.run) && run.trigger_id == MESSAGES_TRIGGER
}

/// `unix` seconds as RFC 3339 in UTC, to the second.
pub(crate) fn utc_text(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    // Civil date from days since 1970-01-01.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// A time as RFC 3339 text, in seconds since 1970.
pub(crate) fn unix_of(text: &str) -> Option<i64> {
    crate::past::rfc3339(text).map(|millis| millis.div_euclid(1000))
}

fn text_of<'a>(message: &'a Map<String, Value>, field: &str) -> Option<&'a str> {
    message.get(field).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty())
}

/// What `wacli --json messages list` printed, as one event for each
/// message, oldest first: `id`, `chat_jid`, `chat_name`, `sender_jid`,
/// `sender_name`, `is_from_me`, `text`, `media_type`, `created_at` (UTC,
/// to the second), over every page read, oldest first. A message with no
/// id or time is passed over. A page with none lists them as `null` (Go's
/// empty slice), which is no failure.
pub(crate) fn message_events(pages: Vec<Value>) -> Result<Vec<Value>, String> {
    let mut events = Vec::new();
    for page in pages {
        let Some(page) = page.as_object() else { continue };
        if page.get("success").and_then(Value::as_bool) == Some(false) {
            let said = page.get("error").and_then(Value::as_str).unwrap_or("it failed");
            return Err(format!("wacli could not read the store: {said}"));
        }
        let messages = match page.get("data").and_then(|data| data.get("messages")) {
            Some(Value::Array(messages)) => messages.as_slice(),
            Some(Value::Null) => &[],
            _ => return Err("what wacli printed has no data.messages".into()),
        };
        for message in messages.iter().filter_map(Value::as_object) {
            let (Some(id), Some(chat)) = (text_of(message, "MsgID"), text_of(message, "ChatJID")) else { continue };
            let Some(at) = text_of(message, "Timestamp").and_then(unix_of) else { continue };
            let mut event = Map::new();
            event.insert("id".into(), id.into());
            event.insert("chat_jid".into(), chat.into());
            for (from, to) in [("ChatName", "chat_name"), ("SenderJID", "sender_jid"), ("SenderName", "sender_name"), ("MediaType", "media_type")] {
                if let Some(text) = text_of(message, from) {
                    event.insert(to.into(), text.into());
                }
            }
            event.insert("is_from_me".into(), Value::Bool(message.get("FromMe").and_then(Value::as_bool).unwrap_or(false)));
            let text = text_of(message, "DisplayText").or_else(|| text_of(message, "Text")).or_else(|| text_of(message, "MediaCaption"));
            event.insert("text".into(), text.map_or(Value::Null, |text| text.into()));
            event.insert("created_at".into(), utc_text(at).into());
            events.push((at, Value::Object(event)));
        }
    }
    // `messages list` reads newest first: passed on oldest first.
    events.sort_by_key(|(at, _)| *at);
    Ok(events.into_iter().map(|(_, event)| event).collect())
}

/// The cursor of the next page, where a page of `messages list` says
/// there is more (`data.page.has_more`, `data.page.next_cursor`).
pub(crate) fn next_page(page: &Value) -> Option<String> {
    let at = page.pointer("/data/page")?;
    if at.get("has_more").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    at.get("next_cursor").and_then(Value::as_str).map(str::trim).filter(|cursor| !cursor.is_empty() && !cursor.starts_with('-') && !cursor.chars().any(char::is_control)).map(str::to_owned)
}

/// Whether a page of `messages list` says there is more after it.
pub(crate) fn has_more(page: &Value) -> bool {
    page.pointer("/data/page/has_more").and_then(Value::as_bool) == Some(true)
}

/// The newest message time on a page of `messages list`, in seconds.
pub(crate) fn newest_at(page: &Value) -> Option<i64> {
    page.pointer("/data/messages")?.as_array()?.iter().filter_map(|message| message.get("Timestamp").and_then(Value::as_str)).filter_map(unix_of).max()
}

/// The first cursor of a trigger: [`TAIL_REWIND_SECS`] ahead of now, so
/// its first read, rewound from it, starts now and never takes what was
/// already in the store as new.
pub(crate) fn primed_cursor() -> String {
    utc_text(crate::node::now_ms().div_euclid(1000) + TAIL_REWIND_SECS)
}

/// The LIDs (`…@lid`) events name as their chat or sender, each once.
pub(crate) fn lids(events: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut known = std::collections::HashSet::new();
    for event in events {
        for field in ["chat_jid", "sender_jid"] {
            if let Some(jid) = event.get(field).and_then(Value::as_str).filter(|jid| jid.ends_with("@lid"))
                && known.insert(jid)
            {
                out.push(jid.to_owned());
            }
        }
    }
    out
}

/// What `wacli --json contacts resolve` printed: each LID to its
/// phone-number JID, where the session knows it (one it does not is listed
/// with `resolved: false`, and is no failure). None where it printed no
/// answer at all.
pub(crate) fn resolutions(stdout: &str) -> Option<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    let page = serde_json::from_str::<Value>(stdout.trim()).ok().filter(|page| page.is_object() && page.get("success").and_then(Value::as_bool) != Some(false))?;
    for found in page.get("data").and_then(Value::as_array).into_iter().flatten() {
        let (Some(lid), Some(jid)) = (found.get("lid").and_then(Value::as_str), found.get("jid").and_then(Value::as_str)) else { continue };
        if found.get("resolved").and_then(Value::as_bool) == Some(true) && lid.ends_with("@lid") && jid.ends_with("@s.whatsapp.net") {
            out.insert(lid.to_owned(), jid.to_owned());
        }
    }
    Some(out)
}

/// Each event's LID chat or sender put as its phone-number JID, the LID
/// kept beside it (`chat_lid`, `sender_lid`): one person's chat is one
/// thread whichever identity a message came under.
pub(crate) fn apply_resolutions(events: &mut [Value], found: &BTreeMap<String, String>) {
    for event in events.iter_mut().filter_map(Value::as_object_mut) {
        for (field, lid_field) in [("chat_jid", "chat_lid"), ("sender_jid", "sender_lid")] {
            let Some(jid) = event.get(field).and_then(Value::as_str).and_then(|lid| found.get(lid).map(|phone| (lid.to_owned(), phone.clone()))) else { continue };
            event.insert(lid_field.into(), jid.0.into());
            event.insert(field.into(), jid.1.into());
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-wacli-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn spec(argv: &[&str], read_only: bool) -> IntegrationRunSpec {
        let mut run = IntegrationRunSpec {
            integration_id: "wacli".into(),
            profile: "default".into(),
            program: "wacli".into(),
            prefix_args: vec![STORE_FLAG.into(), pill_proto::integrations_exec::PROFILE_DIR.into()],
            argv: argv.iter().map(|word| (*word).to_owned()).collect(),
            proxied: true,
            ..IntegrationRunSpec::default()
        };
        if read_only {
            run.env_defaults.insert(READ_ONLY_ENV.into(), "1".into());
        }
        run
    }

    fn need(argv: &[&str]) -> Need {
        let run = spec(argv, false);
        need_of_for(&run, &run.argv, true)
    }

    #[test]
    fn a_run_pauses_or_stops_the_sync_only_when_it_needs_the_store() {
        assert_eq!(need(&["--json", "messages", "list", "--chat", "123"]), Need::Nothing);
        assert_eq!(need(&["send", "text", "--to", "1", "--message", "hi"]), Need::Nothing);
        assert_eq!(need(&["--json", "auth", "status"]), Need::Nothing);
        assert_eq!(need(&["groups", "list"]), Need::Nothing);
        assert_eq!(need(&["groups", "participants", "list", "--jid", "x"]), Need::Nothing);
        assert_eq!(need(&["contacts", "resolve", "1@lid"]), Need::Nothing);
        assert_eq!(need(&["profile", "picture-info", "--jid", "x"]), Need::Nothing);
        assert_eq!(need(&["sync", "health"]), Need::Nothing, "it asks the running sync: never kill it first");
        assert_eq!(need(&["history", "coverage"]), Need::Nothing);
        assert_eq!(need(&["history", "fill", "--chat", "x"]), Need::Nothing);
        assert_eq!(need(&["contacts", "import-system", "--dry-run"]), Need::Nothing);
        assert_eq!(need(&["doctor"]), Need::Nothing);
        assert_eq!(need(&["--timeout", "30s", "history", "backfill", "--chat", "x"]), Need::Pause);
        assert_eq!(need(&["sync", "--once"]), Need::Pause);
        assert_eq!(need(&["store", "cleanup"]), Need::Pause);
        assert_eq!(need(&["messages", "purge", "--chat", "x"]), Need::Pause);
        assert_eq!(need(&["messages", "pin", "--chat", "x", "--id", "y"]), Need::Nothing, "the running sync is handed it");
        assert_eq!(need(&["messages", "delete", "--chat", "x", "--id", "y", "--for-me", "--delete-media"]), Need::Pause, "it takes the lock itself");
        assert_eq!(need(&["groups", "rename", "--jid", "x"]), Need::Pause);
        assert_eq!(need(&["groups", "participants", "add", "--jid", "x"]), Need::Pause);
        for sub in ["set-picture", "remove-picture", "set-about", "set-name", "get-about", "business"] {
            assert_eq!(need(&["profile", sub]), Need::Pause, "profile {sub}");
        }
        assert_eq!(need(&["contacts", "import-system"]), Need::Pause);
        assert_eq!(need(&["contacts", "import-system", "--dry-run=false"]), Need::Pause);
        assert_eq!(need(&["doctor", "--connect"]), Need::Pause);
        assert_eq!(need(&["auth", "--qr-format", "text"]), Need::Pause, "a sign-in on a linked store syncs: it pauses, then the sync runs on");
        assert_eq!(need(&["auth", "--qr-format", "text", "--idle-exit", "5s"]), Need::Pause, "the manifest's own sign-in, as it runs it");
        assert_eq!(need(&["auth", "logout"]), Need::Stop);
        // Read-only: wacli refuses the writes itself; nothing waits.
        let ro = spec(&["history", "backfill"], true);
        assert_eq!(need_of(&ro, &ro.argv), Need::Nothing);
    }

    /// Every call handed to the running sync over its socket.
    const HANDED_OVER: [&[&str]; 20] = [
        &["send", "text", "--to", "1", "--message", "hi"],
        &["--json", "--lock-wait", "5s", "send", "text", "--to", "1", "--message", "hi"],
        &["--lock-wait=5s", "send", "file", "--to", "1"],
        &["presence", "typing", "--to", "1"],
        &["poll", "vote", "--chat", "x", "--id", "1"],
        &["profile", "picture-info", "--jid", "x"],
        &["--json", "media", "download", "--chat", "x", "--id", "1"],
        &["messages", "edit", "--chat", "x", "--id", "1"],
        &["messages", "pin", "--chat", "x", "--id", "1"],
        &["messages", "pin", "--chat", "x", "--id", "1", "--unpin"],
        &["chats", "archive", "--jid", "x"],
        &["chats", "unarchive", "--jid", "x"],
        &["chats", "pin", "--jid", "x"],
        &["chats", "unpin", "--jid", "x"],
        &["chats", "mute", "--jid", "x"],
        &["chats", "unmute", "--jid", "x"],
        &["chats", "mark-read", "--jid", "x"],
        &["chats", "mark-unread", "--jid", "x"],
        &["contacts", "save", "--jid", "x"],
        &["contacts", "check", "1"],
    ];
    /// Lock-free reads, which never dial it.
    const LOCK_FREE: [&[&str]; 16] = [
        &["poll", "show", "--chat", "x", "--id", "1"],
        &["chats", "show", "--jid", "x"],
        &["--json", "chats", "list"],
        &["--json", "--lock-wait", "5s", "messages", "list", "--chat", "send"],
        &["messages", "search", "send"],
        &["messages", "show", "--id", "1"],
        &["messages", "context", "--id", "1"],
        &["messages", "export", "--chat", "x"],
        &["--json", "auth", "status"],
        &["contacts", "resolve", "1@lid"],
        &["groups", "list"],
        &["groups", "participants", "list", "--jid", "x"],
        &["doctor"],
        &["history", "coverage"],
        &["history", "fill", "--chat", "x"],
        &["contacts", "import-system", "--dry-run"],
    ];
    /// Calls that need the sync out of the way.
    const PAUSED: [&[&str]; 11] = [
        &["history", "backfill", "--chat", "x"],
        &["sync", "--once"],
        &["store", "cleanup"],
        &["messages", "delete", "--id", "1"],
        &["messages", "delete", "--id", "1", "--for-me", "--delete-media"],
        &["messages", "revoke", "--id", "1"],
        &["groups", "info", "--jid", "x"],
        &["groups", "rename", "--jid", "x"],
        &["media", "retry"],
        &["profile", "set-about", "x"],
        &["auth", "--qr-format", "text"],
    ];

    #[test]
    fn only_a_call_the_running_sync_answers_uses_its_socket() {
        let of = |argv: &[&str], read_only: bool| {
            let run = spec(argv, read_only);
            delegate_of(&run, &run.argv)
        };
        for argv in HANDED_OVER {
            assert_eq!(of(argv, false), Delegate::OrLock, "{argv:?}");
            assert_eq!(of(argv, true), Delegate::None, "read-only {argv:?}");
        }
        for argv in LOCK_FREE.into_iter().chain(PAUSED).chain([&["auth", "logout"][..], &[], &["--json"]]) {
            assert_eq!((of(argv, false), of(argv, true)), (Delegate::None, Delegate::None), "{argv:?}");
        }
        for read_only in [false, true] {
            assert_eq!(of(&["--json", "sync", "health"], read_only), Delegate::Only);
        }
    }

    /// Where the sandbox cannot let a call from elsewhere reach the sync's
    /// socket, one that would be handed over takes the store's lock itself:
    /// the sync makes way for it, and for nothing it did not before.
    #[test]
    fn a_call_kept_from_the_syncs_socket_pauses_it_instead() {
        let of = |argv: &[&str], read_only: bool, proxied: bool, allowed: bool| {
            let run = IntegrationRunSpec { proxied, ..spec(argv, read_only) };
            need_of_for(&run, &run.argv, allowed)
        };
        for argv in HANDED_OVER {
            assert_eq!(of(argv, false, true, true), Need::Nothing, "{argv:?}");
            assert_eq!(of(argv, false, true, false), Need::Pause, "{argv:?}");
            // wacli refuses a read-only write itself, and downloads media
            // without the lock.
            for allowed in [false, true] {
                assert_eq!(of(argv, true, true, allowed), Need::Nothing, "read-only {argv:?}");
            }
            // A run on its own machine is in no sandbox: it dials it.
            assert_eq!(of(argv, false, false, false), Need::Nothing, "local {argv:?}");
        }
        for allowed in [false, true] {
            for argv in LOCK_FREE.into_iter().chain([&["sync", "health"][..]]) {
                assert_eq!((of(argv, false, true, allowed), of(argv, true, true, allowed)), (Need::Nothing, Need::Nothing), "{argv:?}");
            }
            for argv in PAUSED {
                assert_eq!((of(argv, false, true, allowed), of(argv, true, true, allowed)), (Need::Pause, Need::Nothing), "{argv:?}");
            }
            assert_eq!(of(&["auth", "logout"], false, true, allowed), Need::Stop);
        }
        // What this system's runs get.
        let run = spec(HANDED_OVER[0], false);
        let here = if cfg!(target_os = "macos") { Need::Nothing } else { Need::Pause };
        assert_eq!(need_of(&run, &run.argv), here);
    }

    #[test]
    fn a_calls_socket_is_its_own_stores_and_never_a_link() {
        let dir = scratch("socket");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        let named = |run: &IntegrationRunSpec, allowed: bool| delegate_socket_for(&runner, run, &run.argv, &store, allowed);
        let send = spec(HANDED_OVER[1], false);
        let socket = store.join(SEND_SOCK);
        // The sync just starting, its socket not there yet, then there.
        assert_eq!(named(&send, true), Some(socket.clone()));
        std::fs::write(&socket, b"").unwrap();
        assert_eq!(named(&send, true), Some(socket.clone()));
        assert_eq!(named(&spec(&["sync", "health"], true), true), Some(socket.clone()));
        assert_eq!(named(&spec(&["media", "download"], false), true), Some(socket.clone()));
        assert_eq!(named(&send, false), None, "a sandbox that cannot name it alone");
        assert_eq!(delegate_socket(&runner, &send, &send.argv, &store), cfg!(target_os = "macos").then(|| socket.clone()));
        // Another integration's run, or program, is none of wacli's.
        assert_eq!(named(&IntegrationRunSpec { integration_id: "other".into(), ..send.clone() }, true), None);
        assert_eq!(named(&IntegrationRunSpec { program: "other".into(), ..send.clone() }, true), None);
        for argv in LOCK_FREE.into_iter().chain(PAUSED).chain([&["auth", "logout"][..]]) {
            assert_eq!((named(&spec(argv, false), true), named(&spec(argv, true), true)), (None, None), "{argv:?}");
        }
        for argv in HANDED_OVER {
            assert_eq!(named(&spec(argv, true), true), None, "read-only {argv:?}");
        }
        // A link, to a socket there is or to none.
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("host.sock"), b"").unwrap();
        for target in ["host.sock", "gone.sock"] {
            std::fs::remove_file(&socket).unwrap();
            std::os::unix::fs::symlink(outside.join(target), &socket).unwrap();
            assert_eq!(named(&send, true), None, "{target}");
        }
        std::fs::remove_file(&socket).unwrap();
        // A second name for a socket elsewhere, till that is its only one.
        std::fs::hard_link(outside.join("host.sock"), &socket).unwrap();
        assert_eq!(named(&send, true), None, "a hard link");
        std::fs::remove_file(outside.join("host.sock")).unwrap();
        assert_eq!(named(&send, true), Some(socket.clone()));
        std::fs::remove_file(&socket).unwrap();
        // A store outside the profile's folder: named so, by `..`, by a link
        // in the profile, relative, or not there.
        std::os::unix::fs::symlink(&outside, store.join("linked")).unwrap();
        std::fs::create_dir_all(store.join("inner")).unwrap();
        let profile = pill_proto::integrations_exec::PROFILE_DIR;
        let at = |value: String| named(&IntegrationRunSpec { prefix_args: vec![STORE_FLAG.into(), value], ..send.clone() }, true);
        for escaping in [outside.display().to_string(), format!("{profile}/../.."), format!("{profile}/linked"), "inner".into(), format!("{profile}/gone")] {
            assert_eq!(at(escaping.clone()), None, "{escaping}");
        }
        assert_eq!(at(format!("{profile}/inner")), Some(store.join("inner").join(SEND_SOCK)));
        assert_eq!(named(&IntegrationRunSpec { prefix_args: Vec::new(), ..send.clone() }, true), None, "no store named");
        assert_eq!(delegate_socket_for(&runner, &send, &send.argv, &dir.join("gone"), true), None, "no profile folder");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_nodes_sync_is_its_own_words_never_read_only_or_proxied() {
        let mut run = spec(&["--json", "messages", "list"], true);
        run.prefix_args.push("--read-only".into());
        let sync = sync_spec(&run);
        assert_eq!(sync.argv, SYNC_ARGS.map(String::from).to_vec());
        assert!(!sync.proxied);
        assert!(!read_only(&sync));
        assert_eq!(sync.prefix_args, vec![STORE_FLAG.to_owned(), pill_proto::integrations_exec::PROFILE_DIR.to_owned()]);
        assert!(!sync.argv.iter().any(|word| word.contains("webhook")));
    }

    #[test]
    fn messages_become_events_oldest_first_and_lids_become_phone_numbers() {
        let page = json!({"success": true, "data": {"messages": [
            {"ChatJID": "111@lid", "ChatName": "Ann", "MsgID": "B", "SenderJID": "111@lid", "Timestamp": "2026-12-18T22:05:02.5+02:00", "FromMe": false, "Text": "", "DisplayText": "second", "MediaType": ""},
            {"ChatJID": "222@s.whatsapp.net", "MsgID": "A", "SenderJID": "", "Timestamp": "2026-12-18T20:05:01Z", "FromMe": true, "Text": "first"},
            {"ChatJID": "333@g.us", "MsgID": "", "Timestamp": "2026-12-18T20:05:00Z"},
        ]}});
        let mut events = message_events(vec![page]).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["id"], "A");
        assert_eq!(events[0]["is_from_me"], true);
        assert_eq!(events[0]["text"], "first");
        assert_eq!(events[0]["created_at"], "2026-12-18T20:05:01Z");
        assert!(events[0].get("sender_jid").is_none());
        assert_eq!(events[1]["id"], "B");
        assert_eq!(events[1]["text"], "second");
        assert_eq!(events[1]["created_at"], "2026-12-18T20:05:02Z");
        assert_eq!(lids(&events), vec!["111@lid".to_owned()]);
        let found = resolutions(&json!({"success": true, "data": [
            {"input": "111@lid", "jid": "15551234567@s.whatsapp.net", "phone": "15551234567", "lid": "111@lid", "resolved": true},
            {"input": "999@lid", "lid": "999@lid", "resolved": false},
        ]}).to_string()).expect("an answer");
        assert_eq!(found.len(), 1, "one it cannot match is no failure");
        assert_eq!(resolutions(r#"{"success":true,"data":null}"#), Some(BTreeMap::new()));
        for none in ["", "panic: x", "[]", r#"{"success":false,"error":"locked"}"#] {
            assert_eq!(resolutions(none), None, "{none:?}");
        }
        apply_resolutions(&mut events, &found);
        assert_eq!(events[1]["chat_jid"], "15551234567@s.whatsapp.net");
        assert_eq!(events[1]["chat_lid"], "111@lid");
        assert_eq!(events[1]["sender_jid"], "15551234567@s.whatsapp.net");
        assert_eq!(events[1]["sender_lid"], "111@lid");
        assert!(events[0].get("chat_lid").is_none());
        assert!(message_events(vec![json!({"success": false, "error": "locked"})]).is_err());
    }

    /// The shipped manifest's trigger is the one the node reads from the
    /// store: its id, its `--after {cursor}`, its id and cursor fields.
    #[test]
    fn the_shipped_trigger_is_the_one_read_from_the_store() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/wacli/pill-plugin.json");
        let manifest: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let trigger = manifest["triggers"].as_array().unwrap().iter().find(|t| t["id"] == MESSAGES_TRIGGER).expect("messages.new");
        assert_eq!(trigger["kind"], "stream");
        assert_eq!(trigger["dedupe_key"], "id");
        assert_eq!(trigger["cursor_field"], "created_at");
        let args: Vec<&str> = trigger["command_args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert_eq!(words(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())[..2], ["messages", "list"]);
        assert!(args.windows(2).any(|pair| pair == ["--after", "{cursor}"]), "{args:?}");
        assert!(args.contains(&"--json"));
        assert!(args.contains(&"--asc"), "a backlog is read oldest first, so none is skipped");
        assert!(!args.iter().any(|a| a.contains("webhook")));
    }

    /// `itm_01MA7KBN3MNKNZXSTJW38FBPSA`: the shipped sign-in prints its QR as
    /// text and ends 5s after the first history burst (the node's own quiet
    /// sync runs on from there, IC-2), and its test passes only on a linked
    /// store: `wacli --json auth status` exits 0 either way, saying
    /// `"authenticated": false` on one never linked.
    #[test]
    fn the_shipped_sign_in_ends_promptly_and_its_test_needs_a_linked_store() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/wacli/pill-plugin.json");
        let manifest: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let auth = &manifest["auth"];
        assert_eq!(auth["flow"], "qr_code");
        assert_eq!(auth["login_args"], json!(["auth", "--qr-format", "text", "--idle-exit", "5s"]));
        assert_eq!(auth["test_args"], json!(["--json", "auth", "status"]));
        assert_eq!(auth["test_json_match"], json!({ "data.authenticated": true }));
        let login: Vec<&str> = auth["login_args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert_eq!(need(&login), Need::Pause, "the sign-in pauses the sync, then it runs on");
    }

    #[test]
    fn times_round_trip_and_a_first_cursor_starts_now() {
        assert_eq!(utc_text(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_text(951_782_400), "2000-02-29T00:00:00Z");
        for at in [0i64, 1_797_624_113, 4_102_444_799] {
            assert_eq!(unix_of(&utc_text(at)), Some(at));
        }
        // A first cursor is a rewind ahead of now: its first read starts now.
        let now = crate::node::now_ms().div_euclid(1000);
        let first = unix_of(&primed_cursor()).unwrap();
        assert!((now + TAIL_REWIND_SECS..=now + TAIL_REWIND_SECS + 2).contains(&first), "{first} vs {now}");
        assert_eq!(unix_of("yesterday"), None);
    }

    /// A fake `wacli`: `sync` writes its pid and runs until ended (or exits
    /// as the profile's `mode` file says); anything else exits at once.
    fn fake_wacli(dir: &Path) -> Runner {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = r#"#!/bin/sh
store=""
while [ $# -gt 0 ]; do
  case "$1" in
    --store) store="$2"; shift 2 ;;
    sync) shift; echo "$@" > "$store/sync.args"; echo $$ >> "$store/sync.pids"
          mode=$(cat "$store/mode" 2>/dev/null)
          case "$mode" in
            signed-out) echo "not authenticated; run \`wacli auth\`" >&2; exit 1 ;;
            crash) echo "boom" >&2; exit 2 ;;
          esac
          trap 'exit 0' TERM; while :; do sleep 0.05; done ;;
    *) shift ;;
  esac
done
exit 0
"#;
        crate::test_files::write_executable(&bin.join("wacli"), script);
        let path = std::env::join_paths([bin, PathBuf::from("/usr/bin"), PathBuf::from("/bin")]).unwrap();
        Runner { data: dir.join("data"), path, clipboard: Clipboard::Unavailable, mcp: None }
    }

    fn quick() -> Timing {
        Timing { backoff_first: Duration::from_millis(20), backoff_most: Duration::from_millis(40), stable_after: Duration::from_secs(60), crash_failures: 3, crash_window: Duration::from_secs(60), grace: Duration::from_millis(500) }
    }

    fn store_of(runner: &Runner) -> PathBuf {
        let store = runner.profile_dir("wacli", "default").unwrap();
        std::fs::create_dir_all(&store).unwrap();
        store
    }

    async fn until(what: &str, mut ok: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn pids(store: &Path) -> usize {
        std::fs::read_to_string(store.join("sync.pids")).map(|text| text.lines().count()).unwrap_or(0)
    }

    #[tokio::test]
    async fn a_linked_profile_syncs_quietly_pauses_for_a_backfill_and_stops_on_sign_out() {
        let dir = scratch("supervise");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        let run = spec(&["--json", "messages", "list"], true);
        // Not linked yet: nothing starts.
        arm_with(&runner, &run, quick());
        assert!(!running(&runner, "wacli", "default"));
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        arm_with(&runner, &run, quick());
        until("the sync to start", || running(&runner, "wacli", "default") && pids(&store) == 1).await;
        assert_eq!(std::fs::read_to_string(store.join("sync.args")).unwrap().trim(), "--follow --presence-mode quiet");
        let kept = kept_file(&runner, "wacli", "default").unwrap();
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
        let kept_spec: IntegrationRunSpec = serde_json::from_slice(&std::fs::read(&kept).unwrap()).unwrap();
        assert!(!read_only(&kept_spec) && !kept_spec.proxied);
        // Armed again: the one sync goes on.
        arm_with(&runner, &run, quick());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(pids(&store), 1);
        // A backfill takes the store: the sync makes way, then starts again.
        let backfill = spec(&["history", "backfill", "--chat", "x"], false);
        assert_eq!(need_of(&backfill, &backfill.argv), Need::Pause);
        let held = pause(&runner, &backfill).await;
        assert!(!running(&runner, "wacli", "default"));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(pids(&store), 1, "it started again while paused");
        drop(held);
        until("the sync to start again", || running(&runner, "wacli", "default") && pids(&store) == 2).await;
        // Signed out: it stops, is forgotten, and a read does not start it.
        disarm(&runner, "wacli", "default", true).await;
        assert!(!running(&runner, "wacli", "default"));
        assert!(!kept.exists());
        arm_with(&runner, &run, quick());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(pids(&store), 2);
        // The host's check passed: it runs again.
        locked(registry()).held.remove(&key_of(&runner, "wacli", "default"));
        arm_with(&runner, &run, quick());
        until("the sync after the check", || running(&runner, "wacli", "default") && pids(&store) == 3).await;
        disarm(&runner, "wacli", "default", false).await;
    }

    #[tokio::test]
    async fn a_sync_that_says_it_is_signed_out_stops_itself() {
        let dir = scratch("signed-out");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        std::fs::write(store.join("mode"), "signed-out").unwrap();
        arm_with(&runner, &spec(&["chats", "list"], false), quick());
        let key = key_of(&runner, "wacli", "default");
        until("the sync to give up", || !locked(registry()).syncs.contains_key(&key)).await;
        assert_eq!(pids(&store), 1, "a signed-out sync was retried");
        assert!(locked(registry()).held.contains(&key));
        assert!(!kept_file(&runner, "wacli", "default").unwrap().exists());
    }

    #[tokio::test]
    async fn a_crashing_sync_backs_off_parks_and_starts_again_when_next_used() {
        let dir = scratch("crash");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        std::fs::write(store.join("mode"), "crash").unwrap();
        let run = spec(&["chats", "list"], false);
        arm_with(&runner, &run, quick());
        let key = key_of(&runner, "wacli", "default");
        until("the sync to park", || locked(registry()).syncs.get(&key).is_some_and(|m| m.control.borrow().parked)).await;
        assert_eq!(pids(&store), 3);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(pids(&store), 3, "a parked sync was retried");
        std::fs::remove_file(store.join("mode")).unwrap();
        arm_with(&runner, &run, quick());
        until("the sync to start again", || running(&runner, "wacli", "default")).await;
        disarm(&runner, "wacli", "default", false).await;
    }

    #[tokio::test]
    async fn a_kept_sync_starts_again_with_the_node() {
        let dir = scratch("resume");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        let spec = sync_spec(&spec(&["chats", "list"], false));
        keep(&runner, &spec).unwrap();
        // A kept file naming another profile than its own is passed over.
        let mut other = spec.clone();
        other.profile = "work".into();
        let stray = kept_file(&runner, "wacli", "default").unwrap().with_file_name("stray.json");
        std::fs::write(&stray, serde_json::to_vec(&other).unwrap()).unwrap();
        resume_with(&runner);
        until("the kept sync to start", || running(&runner, "wacli", "default")).await;
        assert!(!running(&runner, "wacli", "work"));
        disarm(&runner, "wacli", "default", false).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_removed_profile_is_never_started_again_until_its_check_passes() {
        let dir = scratch("wipe");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        let run = spec(&["--json", "messages", "list"], true);
        arm_with(&runner, &run, quick());
        until("the sync to start", || running(&runner, "wacli", "default")).await;
        // Removed as the hub removes it: through the node's own order.
        let wiped = runner.answer(pill_proto::integrations_exec::IntegrationOp::ProfileWipe { integration_id: "wacli".into(), profile: "default".into() }).await;
        assert!(!matches!(wiped, pill_proto::integrations_exec::IntegrationResult::Refused { .. }), "{wiped:?}");
        assert!(!running(&runner, "wacli", "default"));
        assert!(!kept_file(&runner, "wacli", "default").unwrap().exists());
        // A trigger's read or a run finishing afterwards, the store linked
        // again on disk: still nothing starts, and nothing is kept.
        let store = store_of(&runner);
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        let pids_before = pids(&store);
        for _ in 0..3 {
            arm_with(&runner, &run, quick());
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(!running(&runner, "wacli", "default"));
        assert_eq!(pids(&store), pids_before);
        assert!(!kept_file(&runner, "wacli", "default").unwrap().exists());
        // Its check passed: it runs again.
        signed_in(&runner, &run, holds_of(&runner, &run));
        assert!(!locked(registry()).held.contains(&key_of(&runner, "wacli", "default")));
        disarm(&runner, "wacli", "default", false).await;
        arm_with(&runner, &run, quick());
        until("the sync after the check", || running(&runner, "wacli", "default")).await;
        disarm(&runner, "wacli", "default", false).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A sign-in waits for the background sync to make way before it starts:
    /// a profile removed meanwhile is seen, one-shot or live, and its folder
    /// is never made again.
    #[tokio::test]
    async fn a_profile_removed_while_the_sync_makes_way_is_never_signed_in() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, OwnerStep};
        let dir = scratch("makes-way");
        let runner = fake_wacli(&dir);
        let run = spec(&["auth", "--qr-format", "text"], false);
        let key = key_of(&runner, "wacli", "default");
        for live in [false, true] {
            // A sync that runs until the test says it has ended.
            let managed = Arc::new(Managed { spec: Mutex::new(sync_spec(&run)), control: watch::Sender::new(Control { running: true, ..Control::default() }), timing: quick(), started_program: Mutex::new(None) });
            locked(registry()).syncs.insert(key.clone(), managed.clone());
            let order = if live {
                IntegrationOp::OwnerStepStart { session_id: format!("ostep_way_{}", uuid::Uuid::new_v4().simple()), run: run.clone(), step: OwnerStep::Login, timeout_ms: 10_000, stdin_pipe: false }
            } else {
                IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 10_000, code: None }
            };
            let (answered, ()) = tokio::join!(runner.answer(order), async {
                until("the sign-in to stop the sync", || !locked(registry()).syncs.contains_key(&key)).await;
                super::super::local_import::note_wipe(&runner, "wacli", "default");
                managed.control.send_modify(|control| control.running = false);
            });
            assert!(matches!(&answered, IntegrationResult::Refused { reason } if reason == super::super::owner_step::PROFILE_REMOVED), "live {live}: {answered:?}");
            assert!(!runner.profile_dir("wacli", "default").unwrap().exists(), "live {live}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A check that passes while its profile's removal waits for the
    /// background sync to stop is of the profile as it was: the sync stays
    /// held back, and none starts on the removed profile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_check_that_passes_during_a_removal_never_starts_the_sync_again() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, OwnerStep};
        for one_shot in [false, true] {
            let dir = scratch("check-removal");
            let runner = fake_wacli(&dir);
            // `auth status` says it is signed in once `go` is there.
            let script = format!("#!/bin/sh\ncase \"$*\" in *status*) touch '{0}/asked'; while [ ! -e '{0}/go' ]; do sleep 0.02; done; echo '{{\"data\":{{\"authenticated\":true}}}}'; exit 0 ;; esac\ntrap 'exit 0' TERM; while :; do sleep 0.05; done\n", dir.display());
            crate::test_files::write_executable(&dir.join("bin/wacli"), &script);
            std::fs::write(store_of(&runner).join(SESSION_DB), b"").unwrap();
            let run = spec(&["--json", "auth", "status"], false);
            let key = key_of(&runner, "wacli", "default");
            // A sync that runs until the test says it has ended.
            let managed = Arc::new(Managed { spec: Mutex::new(sync_spec(&run)), control: watch::Sender::new(Control { running: true, ..Control::default() }), timing: quick(), started_program: Mutex::new(None) });
            locked(registry()).syncs.insert(key.clone(), managed.clone());
            let check = if one_shot {
                IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Probe, timeout_ms: 20_000, code: None }
            } else {
                IntegrationOp::Probe { run: run.clone(), timeout_ms: 20_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() }
            };
            let order = |op: IntegrationOp| {
                let runner = runner.clone();
                tokio::spawn(async move { runner.answer(op).await })
            };
            let checking = order(check);
            until("the check to start", || dir.join("asked").exists()).await;
            let removing = order(IntegrationOp::ProfileWipe { integration_id: "wacli".into(), profile: "default".into() });
            until("the removal to stop the sync", || !locked(registry()).syncs.contains_key(&key)).await;
            std::fs::write(dir.join("go"), b"").unwrap();
            let checked = checking.await.unwrap();
            assert!(matches!(checked, IntegrationResult::Probed { ok: true, .. } | IntegrationResult::Ran(_)), "one-shot {one_shot}: {checked:?}");
            assert!(!locked(registry()).syncs.contains_key(&key), "one-shot {one_shot}: its sync was started again");
            assert!(locked(registry()).held.contains(&key), "one-shot {one_shot}: it is held back no more");
            managed.control.send_modify(|control| control.running = false);
            let wiped = removing.await.unwrap();
            assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }), "one-shot {one_shot}: {wiped:?}");
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!runner.profile_dir("wacli", "default").unwrap().exists(), "one-shot {one_shot}: the removed profile's folder came back");
            assert!(!kept_file(&runner, "wacli", "default").unwrap().exists());
            disarm(&runner, "wacli", "default", false).await;
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A check that comes while the removal waits for the sync to stop is of
    /// the login still there: refused there and then, it never runs, and the
    /// sync stays held back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_check_that_comes_during_a_removal_never_runs() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult};
        let dir = scratch("check-late");
        let runner = fake_wacli(&dir);
        // Signed in only while the store is linked.
        let script = format!("#!/bin/sh\necho >> '{}/asked'\n[ -e \"$2/{SESSION_DB}\" ]\n", dir.display());
        crate::test_files::write_executable(&dir.join("bin/wacli"), &script);
        std::fs::write(store_of(&runner).join(SESSION_DB), b"").unwrap();
        let run = spec(&["--json", "auth", "status"], false);
        let key = key_of(&runner, "wacli", "default");
        let managed = Arc::new(Managed { spec: Mutex::new(sync_spec(&run)), control: watch::Sender::new(Control { running: true, ..Control::default() }), timing: quick(), started_program: Mutex::new(None) });
        locked(registry()).syncs.insert(key.clone(), managed.clone());
        let removing = {
            let runner = runner.clone();
            tokio::spawn(async move { runner.answer(IntegrationOp::ProfileWipe { integration_id: "wacli".into(), profile: "default".into() }).await })
        };
        until("the removal to stop the sync", || !locked(registry()).syncs.contains_key(&key)).await;
        let checked = runner.answer(IntegrationOp::Probe { run, timeout_ms: 20_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() }).await;
        assert!(matches!(&checked, IntegrationResult::Refused { reason } if reason.contains("removed before this ran")), "{checked:?}");
        assert!(!removing.is_finished(), "it waited for the removal");
        managed.control.send_modify(|control| control.running = false);
        let wiped = removing.await.unwrap();
        assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }), "{wiped:?}");
        assert!(!dir.join("asked").exists(), "it ran");
        assert!(locked(registry()).held.contains(&key) && !locked(registry()).syncs.contains_key(&key));
        assert!(!runner.profile_dir("wacli", "default").unwrap().exists());
        disarm(&runner, "wacli", "default", false).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A sync taken away before its words were kept leaves the file of the one
    /// started since as it is, and none where there is no other.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sync_taken_away_as_it_is_kept_leaves_anothers_file_alone() {
        for another in [true, false] {
            let dir = scratch("kept-late");
            let runner = fake_wacli(&dir);
            std::fs::write(store_of(&runner).join(SESSION_DB), b"").unwrap();
            let run = spec(&["chats", "list"], false);
            let key = key_of(&runner, "wacli", "default");
            let file = kept_file(&runner, "wacli", "default").unwrap();
            let handle = tokio::runtime::Handle::current();
            // Off the runtime: a lock held here, and the first waiting for it.
            let of = (runner.clone(), run.clone(), key.clone(), file.clone());
            tokio::task::spawn_blocking(move || {
                let (runner, run, key, file) = of;
                let held = locked(files());
                let arming = {
                    let (runner, run, handle) = (runner.clone(), run.clone(), handle.clone());
                    std::thread::spawn(move || {
                        let _in = handle.enter();
                        arm_with(&runner, &run, quick());
                    })
                };
                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                let first = loop {
                    if let Some(first) = locked(registry()).syncs.remove(&key) {
                        break first;
                    }
                    assert!(std::time::Instant::now() < deadline, "it was never armed");
                    std::thread::sleep(Duration::from_millis(5));
                };
                first.control.send_modify(|control| control.stopped = true);
                if another {
                    let next = Arc::new(Managed { spec: Mutex::new(sync_spec(&run)), control: watch::Sender::new(Control::default()), timing: quick(), started_program: Mutex::new(None) });
                    locked(registry()).syncs.insert(key.clone(), next);
                    keep(&runner, &sync_spec(&run)).unwrap();
                }
                drop(held);
                arming.join().unwrap();
                assert_eq!(file.exists(), another);
            })
            .await
            .unwrap();
            disarm(&runner, "wacli", "default", false).await;
            assert!(!file.exists());
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[tokio::test]
    async fn a_revoked_store_never_syncs_and_a_sync_naming_a_webhook_never_starts() {
        let dir = scratch("revoked");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        std::fs::write(store.join(SESSION_REVOKED), b"logged out").unwrap();
        let run = spec(&["chats", "list"], false);
        assert!(!linked(&runner, &run));
        arm_with(&runner, &run, quick());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!running(&runner, "wacli", "default"));
        assert_eq!(pids(&store), 0);
        std::fs::remove_file(store.join(SESSION_REVOKED)).unwrap();
        assert!(linked(&runner, &run));
        // Whatever a kept file's words say, a webhook never runs.
        let mut kept = sync_spec(&run);
        kept.prefix_args.extend(["--Webhook=https://example.com/hook".to_owned()]);
        let refused = start(&runner, &kept, &Mutex::new(None)).expect_err("refused");
        assert!(refused.contains("webhook"), "{refused}");
        assert_eq!(pids(&store), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_check_counts_only_when_it_says_it_is_signed_in() {
        assert!(says_authenticated(r#"{"success":true,"data":{"authenticated":true,"linked_jid":"1@s.whatsapp.net"}}"#));
        assert!(!says_authenticated(r#"{"success":true,"data":{"authenticated":false}}"#));
        assert!(!says_authenticated("Authenticated: yes"));
    }

    #[test]
    fn a_page_says_where_the_next_one_starts_only_when_there_is_more() {
        assert_eq!(next_page(&json!({"data": {"page": {"has_more": true, "next_cursor": "eyJ2Ijox"}}})).as_deref(), Some("eyJ2Ijox"));
        assert_eq!(next_page(&json!({"data": {"page": {"has_more": false, "next_cursor": "eyJ2Ijox"}}})), None);
        assert_eq!(next_page(&json!({"data": {"page": {"has_more": true, "next_cursor": null}}})), None);
        assert_eq!(next_page(&json!({"data": {"page": {"has_more": true, "next_cursor": "--webhook"}}})), None);
        assert_eq!(next_page(&json!({"data": {"messages": []}})), None);
        let full = json!({"data": {"messages": [{"MsgID": "a", "Timestamp": "2026-12-18T20:05:01Z"}, {"MsgID": "b", "Timestamp": "2026-12-18T22:05:09+02:00"}], "page": {"has_more": true}}});
        assert!(has_more(&full));
        assert_eq!(newest_at(&full), unix_of("2026-12-18T20:05:09Z"));
        assert!(!has_more(&json!({"data": {"messages": [], "page": {"has_more": false}}})));
        assert_eq!(newest_at(&json!({"data": {"messages": []}})), None);
        // Pages read together become one run of events, oldest first.
        let page = |id: &str, at: &str| json!({"success": true, "data": {"messages": [{"ChatJID": "1@s.whatsapp.net", "MsgID": id, "Timestamp": at}]}});
        let events = message_events(vec![page("late", "2026-12-18T20:05:09Z"), page("early", "2026-12-18T20:05:01Z")]).unwrap();
        assert_eq!(events.iter().map(|e| e["id"].as_str().unwrap()).collect::<Vec<_>>(), ["early", "late"]);
    }

    /// `wacli` lists no messages as `null`, not `[]`: a quiet page, where a
    /// page with no list at all is still a failure.
    #[test]
    fn a_page_whose_messages_are_null_is_an_empty_one() {
        let quiet = json!({"success": true, "data": {"messages": null, "fts": true, "page": {"has_more": false, "next_cursor": null}}, "error": null});
        assert_eq!(message_events(vec![quiet.clone()]), Ok(Vec::new()));
        assert_eq!(newest_at(&quiet), None);
        assert_eq!(next_page(&quiet), None);
        assert!(!has_more(&quiet));
        let full = json!({"success": true, "data": {"messages": [{"ChatJID": "1@s.whatsapp.net", "MsgID": "a", "Timestamp": "2026-12-18T20:05:01Z"}]}});
        for pages in [vec![quiet.clone(), full.clone()], vec![full, quiet]] {
            let events = message_events(pages).unwrap();
            assert_eq!(events.iter().map(|e| e["id"].as_str().unwrap()).collect::<Vec<_>>(), ["a"]);
        }
        for data in [json!(null), json!([]), json!({}), json!({"messages": {}}), json!({"messages": 42}), json!({"messages": "none"}), json!({"messages": false})] {
            let said = message_events(vec![json!({"success": true, "data": data})]);
            assert_eq!(said, Err("what wacli printed has no data.messages".to_owned()), "{data}");
        }
        assert!(message_events(vec![json!({"success": true})]).is_err());
    }

    /// `wacli` at `version` in the node's own installs: its `sync` notes
    /// `<version> <pid>` as it starts and again as it is ended, and runs
    /// until then.
    fn installed_wacli(runner: &Runner, version: &str) -> PathBuf {
        installed_wacli_as(runner, version, false)
    }

    /// [`installed_wacli`], its `sync` crashing at once when `crash`.
    fn installed_wacli_as(runner: &Runner, version: &str, crash: bool) -> PathBuf {
        let ends = if crash { r#"echo "boom" >&2; exit 2"# } else { r#"trap 'echo "{version} $$" >> "$store/sync.ended"; exit 0' TERM; while :; do sleep 0.05; done"# };
        let ends = ends.replace("{version}", version);
        let dir = runner.install_dir("dev.pill.wacli", version).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!(
            r#"#!/bin/sh
store=""
while [ $# -gt 0 ]; do
  case "$1" in
    --store) store="$2"; shift 2 ;;
    sync) echo "{version} $$" >> "$store/sync.started"
          {ends} ;;
    *) shift ;;
  esac
done
exit 0
"#
        );
        let file = dir.join("wacli");
        crate::test_files::write_executable(&file, script);
        file
    }

    /// `<data>/integrations/bin/wacli` turned to `target` as an install
    /// links it: made beside it, moved into place.
    fn link_wacli(runner: &Runner, target: &Path) {
        std::fs::create_dir_all(runner.bin()).unwrap();
        let fresh = runner.bin().join(".wacli.fresh");
        std::os::unix::fs::symlink(target, &fresh).unwrap();
        std::fs::rename(&fresh, runner.bin().join("wacli")).unwrap();
    }

    fn noted(store: &Path, what: &str) -> Vec<String> {
        std::fs::read_to_string(store.join(what)).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn versions_noted(store: &Path, what: &str) -> Vec<String> {
        noted(store, what).iter().map(|line| line.split(' ').next().unwrap_or_default().to_owned()).collect()
    }

    /// N1: an install that turns `wacli`'s link to v2 ends the sync started
    /// from v1 and starts it again from v2. Refreshed while still at v1
    /// (the same version reconciled again), or for another program, nothing
    /// is touched; refreshed again at v2, the v2 sync goes on.
    #[tokio::test]
    async fn an_upgraded_wacli_starts_its_sync_again_from_the_new_program_only() {
        let dir = scratch("upgrade");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        let (v1, v2) = (installed_wacli(&runner, "v1"), installed_wacli(&runner, "v2"));
        link_wacli(&runner, &v1);
        arm_with(&runner, &spec(&["chats", "list"], false), quick());
        until("the v1 sync to start", || running(&runner, "wacli", "default") && versions_noted(&store, "sync.started") == ["v1"]).await;
        let first = noted(&store, "sync.started");

        // The same version, or another program: nothing ends.
        link_wacli(&runner, &v1);
        assert_eq!(refresh_program(&runner.data, "wacli"), 0);
        assert_eq!(refresh_program(&runner.data, "other"), 0);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(noted(&store, "sync.started"), first, "the same sync goes on");
        assert!(noted(&store, "sync.ended").is_empty());
        assert!(running(&runner, "wacli", "default"));

        // Upgraded to v2: v1's ends, v2's starts.
        link_wacli(&runner, &v2);
        assert_eq!(refresh_program(&runner.data, "wacli"), 1);
        until("the v2 sync to start", || running(&runner, "wacli", "default") && versions_noted(&store, "sync.started") == ["v1", "v2"]).await;
        assert_eq!(noted(&store, "sync.ended"), first, "v1's sync was ended");
        let second = noted(&store, "sync.started");

        // Refreshed again at v2: the v2 sync goes on.
        assert_eq!(refresh_program(&runner.data, "wacli"), 0);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(noted(&store, "sync.started"), second);
        assert_eq!(noted(&store, "sync.ended"), first);
        assert!(running(&runner, "wacli", "default"));
        disarm(&runner, "wacli", "default", false).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// N1 (P2-2): a sync parked crashing on v1 stays parked when the same
    /// v1 is reconciled again; turned to a working v2, it is unparked and
    /// runs v2.
    #[tokio::test]
    async fn a_sync_parked_on_its_program_is_unparked_only_by_another() {
        let dir = scratch("upgrade-parked");
        let runner = fake_wacli(&dir);
        let store = store_of(&runner);
        std::fs::write(store.join(SESSION_DB), b"").unwrap();
        let (v1, v2) = (installed_wacli_as(&runner, "v1", true), installed_wacli(&runner, "v2"));
        link_wacli(&runner, &v1);
        arm_with(&runner, &spec(&["chats", "list"], false), quick());
        let key = key_of(&runner, "wacli", "default");
        until("the v1 sync to park", || locked(registry()).syncs.get(&key).is_some_and(|m| m.control.borrow().parked)).await;
        let crashed = noted(&store, "sync.started");
        assert_eq!(versions_noted(&store, "sync.started"), ["v1", "v1", "v1"]);

        // The same v1 again: still parked, nothing started.
        link_wacli(&runner, &v1);
        assert_eq!(refresh_program(&runner.data, "wacli"), 0);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(locked(registry()).syncs.get(&key).is_some_and(|m| m.control.borrow().parked), "still parked");
        assert_eq!(noted(&store, "sync.started"), crashed);

        // A working v2: unparked, and it runs.
        link_wacli(&runner, &v2);
        assert_eq!(refresh_program(&runner.data, "wacli"), 1);
        until("the v2 sync to run", || running(&runner, "wacli", "default") && versions_noted(&store, "sync.started").last().map(String::as_str) == Some("v2")).await;
        assert_eq!(refresh_program(&runner.data, "wacli"), 0, "v2 is what it runs");
        disarm(&runner, "wacli", "default", false).await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
