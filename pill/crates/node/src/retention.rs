//! Bounded retention of what the node's threads leave on its disk.
//!
//! Every turn leaves files in the node's folder that nothing took away: the
//! engine's run journal of each chat (`engine/.../journals/<chat>.jsonl`), the
//! sessions each harness writes in its own home (`homes/<harness>/…`), and
//! each thread's own folder (`threads/<id>`). The hub keeps every thread's
//! transcript; these are the node's working copies, and they grow without
//! end unless something takes them.
//!
//! Two ways:
//!
//! - **A thread removed** (the hub's `ArchiveThread` with `remove`): what is
//!   its alone goes at once ([`remove_thread`]): its harness sessions (their
//!   usage read first), its chat in the engine with its journal, its own
//!   folder unless a repository is kept in it, its own folder of archives
//!   packed for its sandboxes (`sandbox-packs/<thread>`), and its rows here.
//! - **A sweep** every [`Config::every`] ([`run`], [`sweep`]): journals of
//!   chats no thread here has; of archived threads untouched for
//!   [`Config::journal_keep`], and of open settled threads untouched for at
//!   least [`OPEN_JOURNAL_FLOOR`]; harness sessions no thread here would
//!   resume (of no thread here, or superseded by a later session of their
//!   thread's harness) untouched for [`Config::harness_keep`], then the
//!   oldest of those while a harness's store is past
//!   [`Config::harness_max_bytes`]; the worktrees of threads archived for
//!   [`Config::worktree_keep`] (or of no thread here, on their own branch),
//!   when nothing in them is lost ([`crate::git::reap_managed_worktree`]);
//!   the own folders of threads archived for [`Config::thread_dir_keep`],
//!   where one is set (by default those holding any file of the member's
//!   are kept), or of no thread here; archives packed for threads' sandboxes left
//!   behind for an hour ([`sweep_packs`]); the harness sessions kept of an
//!   isolated thread whose VM was stopped, once no thread here would resume
//!   them ([`sweep_vm_sessions`]); and the harnesses' own logs
//!   untouched for [`Config::harness_log_keep`], then the oldest while past
//!   [`Config::harness_log_max_bytes`] ([`sweep_harness_logs`]).
//!
//! What is never taken, by either: anything changed within
//! [`Config::active_grace`]; anything of a thread that is followed, has a
//! process or a turn running, or has a piece or a message not settled with
//! the hub; the session any thread here would resume (the engine's resume
//! mark for it, and its last session of each harness it ran), whatever its
//! age and however full its store: the harness's memory of the thread is in
//! it, and nothing gives it back; a copy of a past session placed for a
//! thread to go on from; a folder holding a git repository at any depth
//! (but a thread's own worktree, `threads/<id>/tree`, which goes only as
//! git removes it, with nothing in it lost: never one holding work not
//! committed, or a file git ignores that neither a build nor the node makes
//! again, a `.env` or a local database); and anything reached through a
//! link (links are removed as links, never followed). The worktree of a thread
//! its member removed is another matter: where it could not go with the thread
//! (an Isolated VM wrote there, it could not be looked into, git failed), a
//! sweep has git take it as any other, and one that git does not take goes
//! whole, with no git run, once no VM writes in it ([`take_removed_worktree`]).
//!
//! No git is run where an Isolated VM writes ([`outside_vms`]). A thread's VM is
//! ended as it is archived: one archived with nothing left to do writes no more
//! ([`vm_is_over`]), though it is kept that its next turn runs in one. But for one
//! that is still here ([`Host::left_vm_keys`]): a process of it may have outlived
//! that.
//!
//! The sweep's checks and what it changes for a thread are made under one
//! gate ([`gate`]) that a thread's follower takes as it starts
//! (`crate::threads::ensure`), and that a turn takes as it opens an archived
//! thread again (`crate::drive`): no follower starts, and no thread opens,
//! between the sweep's look and what it does.
//!
//! Each sweep also tidies the node's own file ([`sweep_store_file`]): the
//! orders the hub sent that were done more than a week ago are let go, a
//! file from before is changed over to give back its freed pages (once the
//! start's own tidying is through), the pages freed since are given back a
//! slice at a time, and the write-ahead log is folded back.
//!
//! Open threads idle long enough give back what can be made again: a
//! clean worktree ([`Config::open_worktree_keep`]), a folder holding only
//! what the node makes again ([`Config::open_empty_dir_keep`],
//! [`recreatable_only`]), and the pin on the
//! sessions they would resume ([`Config::open_session_keep`]); never a
//! folder with any other file in it, never anything of a thread followed,
//! running, draining or not settled with the hub. Pi's and Codex's session
//! stores are kept bounded as Antigravity's and Claude Code's are, and
//! Codex's scratch and logs as the harnesses' logs ([`sweep_codex_scratch`]).
//!
//! A sweep can be asked to only say what it would take
//! ([`SweepMode::DryRun`]), and what the node's folder holds is measured by
//! kind ([`measure_storage`]). The member asks for either with `pill-node
//! gc` ([`gc_at`]): of a running node through its socket ([`GC_SOCKET`]),
//! or, with the node stopped, here. Sweeps in a running node go one at a
//! time ([`single_flight`]).
//!
//! Set by the node's environment ([`Config::from_env`]); off with
//! `PILL_NODE_RETENTION_DISABLED=1`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use pill_proto::ThreadId;
use zeron_engine::uploads::PurgedImages;

use crate::checkpoints::{Reach, VmLooks};
use crate::node::{Node, now_ms};
use crate::store::{DocChatState, Store, ThreadLifecycle, ThreadRow, ThreadWorktree};

// --- the gate ----------------------------------------------------------------

static GATE: Mutex<()> = Mutex::new(());

/// Held while the sweep looks at a thread and changes what it starts from,
/// and by whatever starts a thread's follower or opens a thread again. Never
/// held across a wait, nor while a folder is removed.
pub fn gate() -> MutexGuard<'static, ()> {
    GATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Held for the whole of a removed thread's removal ([`remove_thread`]), so
/// a wave of removals goes one at a time rather than each walking every
/// thread's row and folder at once. Always taken before the [`gate`], never
/// while it is held: the gate is taken (briefly) inside a removal, so whatever
/// holds the gate never waits on a removal.
static REMOVE_LOCK: Mutex<()> = Mutex::new(());

fn remove_lock() -> MutexGuard<'static, ()> {
    REMOVE_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Each thread's lock on its own worktree (`threads/<id>/tree`), held while
/// it is made (`crate::drive`'s create), made again (a turn that opens the
/// thread again), removed with the thread, or taken by the sweep: one of
/// those at a time. Never held with [`REMOVE_LOCK`]; the [`gate`] is taken
/// only briefly under it, never the other way round, and never across git.
static WORKTREE_LOCKS: LazyLock<Mutex<WorktreeLocks>> = LazyLock::new(Default::default);

/// Each thread's worktree lock, held by whoever has it now.
type WorktreeLocks = HashMap<ThreadId, Weak<tokio::sync::Mutex<()>>>;

/// The thread's worktree lock ([`WORKTREE_LOCKS`]): the one any other holder
/// has, or a new one. Locks no one holds are let go as this is asked.
pub(crate) fn worktree_lock(thread: &ThreadId) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = WORKTREE_LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(lock) = locks.get(thread).and_then(Weak::upgrade) {
        return lock;
    }
    locks.retain(|_, lock| lock.strong_count() > 0);
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    locks.insert(thread.clone(), Arc::downgrade(&lock));
    lock
}

// --- settings ----------------------------------------------------------------

/// Off: `1`, `true`, `yes` or `on`.
pub const DISABLED_VAR: &str = "PILL_NODE_RETENTION_DISABLED";
/// Where a running node keeps the [`Config`] it sweeps by, in its file's
/// `meta`, for `pill-node gc` to sweep by while it is stopped.
pub const RETENTION_CONFIG_KEY: &str = "retention_config_last";
pub const INTERVAL_VAR: &str = "PILL_NODE_RETENTION_INTERVAL_SECS";
pub const ACTIVE_GRACE_VAR: &str = "PILL_NODE_RETENTION_ACTIVE_GRACE_SECS";
pub const JOURNAL_KEEP_VAR: &str = "PILL_NODE_JOURNAL_KEEP_HOURS";
pub const HARNESS_KEEP_VAR: &str = "PILL_NODE_HARNESS_KEEP_HOURS";
pub const HARNESS_MAX_VAR: &str = "PILL_NODE_HARNESS_MAX_MB";
/// A harness's own log ([`HARNESS_LOGS`]), kept this long after it was last
/// written.
pub const HARNESS_LOG_KEEP_VAR: &str = "PILL_NODE_HARNESS_LOG_KEEP_HOURS";
/// Past this, a harness's logs lose the oldest first (`0`: no cap).
pub const HARNESS_LOG_MAX_VAR: &str = "PILL_NODE_HARNESS_LOG_MAX_MB";
/// An archived thread's own folder with files in it, taken this long after
/// it was archived ([`Config::thread_dir_keep`]; unset: never. `0` is not
/// off here, as every keep of an archived thread's in the environment: gone
/// once past the active grace).
pub const THREAD_DIR_KEEP_VAR: &str = "PILL_NODE_THREAD_DIR_KEEP_HOURS";
pub const WORKTREE_KEEP_VAR: &str = "PILL_NODE_WORKTREE_KEEP_HOURS";
pub const ARCHIVED_SESSION_KEEP_VAR: &str = "PILL_NODE_ARCHIVED_SESSION_KEEP_HOURS";
/// The most worktrees one sweep takes (`0`: no limit).
pub const WORKTREE_REAP_LIMIT_VAR: &str = "PILL_NODE_WORKTREE_REAP_LIMIT";
/// An archived thread's chat doc in the engine, kept this long after it was
/// archived (`0`: gone once past the active grace).
pub const DOC_ARCHIVED_KEEP_VAR: &str = "PILL_NODE_DOC_ARCHIVED_KEEP_HOURS";
/// An open thread's chat doc, kept this long after its last turn, its last
/// save and its journal's last write.
pub const DOC_OPEN_KEEP_VAR: &str = "PILL_NODE_DOC_OPEN_KEEP_HOURS";
/// Past this, the engine's chat docs lose archived threads' first, then
/// open ones' idle for at least [`OPEN_DOC_CAP_FLOOR`] (or the active
/// grace, if longer), the longest idle first in each (`0`: no cap).
pub const DOC_MAX_VAR: &str = "PILL_NODE_DOC_MAX_MB";
/// The most chat docs one sweep takes (`0`: no limit).
pub const DOC_REAP_LIMIT_VAR: &str = "PILL_NODE_DOC_REAP_LIMIT";
/// The engine's chat docs kept, whatever their age or size (`1`, `true`,
/// `yes` or `on`); its docs store is still tidied.
pub const DOC_SWEEP_DISABLED_VAR: &str = "PILL_NODE_DOC_SWEEP_DISABLED";
/// An open thread's clean worktree, taken once the thread is idle this long
/// ([`Config::open_worktree_keep`]; `0`: never).
pub const OPEN_WORKTREE_KEEP_VAR: &str = "PILL_NODE_OPEN_WORKTREE_KEEP_HOURS";
/// An open thread's own folder holding nothing but what the node makes
/// again ([`recreatable_only`]), taken once the thread is idle this long ([`Config::open_empty_dir_keep`]; `0`: never).
pub const OPEN_EMPTY_DIR_KEEP_VAR: &str = "PILL_NODE_OPEN_EMPTY_DIR_KEEP_HOURS";
/// An open thread idle this long no longer keeps the sessions it would
/// resume ([`Config::open_session_keep`]; `0`: always kept).
pub const OPEN_SESSION_KEEP_VAR: &str = "PILL_NODE_OPEN_SESSION_KEEP_HOURS";

/// No open thread loses anything to the sweep within this of its last
/// turn (or of anything written in what it would lose), whatever is set:
/// a thread idle a day may still be the member's current one.
pub const OPEN_KEEP_FLOOR: Duration = Duration::from_secs(24 * HOUR);

/// An open (not archived) thread's journal is kept at least this long,
/// whatever [`Config::journal_keep`] is. The engine reads a session's last
/// turn-ends from the whole journal to retire one that keeps failing
/// (silent, poisoned, its tools never starting): a journal taken sooner
/// would let such a session be resumed, and fail, again. Archived threads
/// and chats of no thread go by [`Config::journal_keep`] alone.
pub const OPEN_JOURNAL_FLOOR: Duration = Duration::from_secs(72 * HOUR);
/// Nothing changed more recently than this is ever taken, whatever is set.
const GRACE_FLOOR: Duration = Duration::from_secs(5 * 60);
/// The shortest time between two sweeps, whatever is set.
const EVERY_FLOOR: Duration = Duration::from_secs(60);
const HOUR: u64 = 3600;
const MIB: u64 = 1024 * 1024;

/// How long each kind of file is kept, and how often the sweep runs. Kept
/// by a running node in its file ([`RETENTION_CONFIG_KEY`]) for `pill-node
/// gc` to sweep by while it is stopped; a field a later binary adds reads
/// as its default.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    /// Between two sweeps.
    pub every: Duration,
    /// Before the first, after the node starts.
    pub first_after: Duration,
    /// Nothing changed within this is taken.
    pub active_grace: Duration,
    /// A settled thread's journal, untouched this long.
    pub journal_keep: Duration,
    /// A harness's session, untouched this long.
    pub harness_keep: Duration,
    /// Past this, a harness's store loses its oldest sessions no thread
    /// would resume first. Zero: no cap, age alone.
    pub harness_max_bytes: u64,
    /// A harness's own log ([`HARNESS_LOGS`]), untouched this long.
    pub harness_log_keep: Duration,
    /// Past this, a harness's logs lose the oldest first, any not written
    /// within [`Config::active_grace`]. Zero: no cap, age alone.
    pub harness_log_max_bytes: u64,
    /// An archived thread's own folder with files in it, this long after it
    /// was archived; [`NEVER`], the default: it stays with them in it.
    /// One holding nothing but what the node makes again goes by
    /// [`Config::empty_dir_keep`] either way.
    pub thread_dir_keep: Duration,
    /// An archived thread's own folder holding nothing but what the node
    /// makes again ([`recreatable_only`]), and the folder of no thread here,
    /// untouched.
    pub empty_dir_keep: Duration,
    /// An archived thread's worktree, this long after it was archived (the
    /// worktree of no thread here, untouched this long).
    pub worktree_keep: Duration,
    /// The most worktrees one sweep takes: a node with hundreds left from
    /// before is cleared a few sweeps at a time. Zero: no limit.
    pub worktree_reap_limit: usize,
    /// A thread archived this long (and not followed) no longer keeps the
    /// harnesses' sessions it would resume: they go by age and by the
    /// store's cap as any other. Restored later, its next turn starts a
    /// fresh session of the harness (the engine's own fallback when the one
    /// it would resume is gone), its list still the hub's.
    pub archived_session_keep: Duration,
    /// An archived thread's chat doc in the engine (and its sub-agents'),
    /// this long after it was archived ([`prune_docs`]). Its next turn
    /// resumes the harness's own session (the engine keeps which in its
    /// registry, not in the doc).
    pub doc_archived_keep: Duration,
    /// An open, unfollowed thread's chat doc, this long after its last
    /// turn, its last save and its journal's last write.
    pub doc_open_keep: Duration,
    /// Past this, the engine's chat docs lose archived threads' first, then
    /// open ones' idle for at least [`OPEN_DOC_CAP_FLOOR`] (or
    /// [`Config::active_grace`], if longer), the longest idle first in each
    /// ([`prune_docs`]). Zero: no cap, age alone.
    pub doc_max_bytes: u64,
    /// The most chat docs one sweep takes. Zero: no limit.
    pub doc_reap_limit: usize,
    /// No chat doc is taken ([`DOC_SWEEP_DISABLED_VAR`]); the docs store
    /// is still tidied.
    pub doc_sweep_disabled: bool,
    /// An open thread's own worktree (`threads/<id>/tree`), taken once the
    /// thread (not followed, settled, draining no slot) had no turn, and
    /// nothing in the worktree was written, for this long; only as an
    /// archived thread's is, with nothing in it lost and where to make it
    /// again from noted first: its next turn makes it again. Zero: never.
    pub open_worktree_keep: Duration,
    /// An open thread's own folder holding nothing but what the node makes
    /// again ([`recreatable_only`]: no session's brain, no `.env`), taken
    /// once the thread had no turn, and nothing in the folder was written,
    /// for this long: its next turn makes it anew. A folder with any other
    /// entry is never taken while its thread is open. Zero: never.
    pub open_empty_dir_keep: Duration,
    /// An open thread (not followed, settled, draining no slot) with no
    /// turn for this long no longer keeps the harnesses' sessions it would
    /// resume: they go by age and by the store's cap as any other, and its
    /// next turn starts a fresh session. Zero: always kept.
    pub open_session_keep: Duration,
}

/// A keep that is off (an archived thread's folder's by default; set by the
/// member, [`Config::with_overrides`]: `0` for an archived thread's sessions
/// or folder): a century, so nothing is taken for its age. Said as `0` (off)
/// again ([`GcPolicy`]).
pub const NEVER: Duration = Duration::from_secs(100 * 365 * 24 * HOUR);

/// The most a folder apart made for an archived thread is kept
/// ([`sweep_overlays_apart`]), however long the thread's own folder is (by
/// default one with files in it stays): it
/// holds nothing of the member's, and the thread's next turn makes it again.
const APART_KEEP: Duration = Duration::from_secs(168 * HOUR);

/// What a node's own settings may set over its environment
/// ([`Config::with_overrides`]): each one left out keeps what the
/// environment (or the default) says. Hours and MiB as the variables are.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Overrides {
    pub enabled: Option<bool>,
    pub harness_max_mb: Option<u64>,
    pub open_worktree_keep_hours: Option<u64>,
    pub open_empty_dir_keep_hours: Option<u64>,
    pub open_session_keep_hours: Option<u64>,
    pub archived_session_keep_hours: Option<u64>,
    pub thread_dir_keep_hours: Option<u64>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            every: Duration::from_secs(1800),
            first_after: Duration::from_secs(120),
            active_grace: Duration::from_secs(HOUR),
            journal_keep: Duration::from_secs(24 * HOUR),
            harness_keep: Duration::from_secs(72 * HOUR),
            harness_max_bytes: 4096 * MIB,
            // A log is for a recent turn gone wrong; it holds the prompts'
            // text, so it is kept no longer than a settled thread's journal
            // (which holds them too), not as long as the sessions.
            harness_log_keep: Duration::from_secs(24 * HOUR),
            harness_log_max_bytes: 256 * MIB,
            // The files in it may be the only copy of what the thread made:
            // they go only where the member (or the environment) says so.
            thread_dir_keep: NEVER,
            empty_dir_keep: Duration::from_secs(24 * HOUR),
            // Made again from its branch when the thread is opened again.
            worktree_keep: Duration::from_secs(4 * HOUR),
            worktree_reap_limit: 64,
            archived_session_keep: Duration::from_secs(14 * 24 * HOUR),
            doc_archived_keep: Duration::from_secs(24 * HOUR),
            doc_open_keep: Duration::from_secs(72 * HOUR),
            doc_max_bytes: 1024 * MIB,
            doc_reap_limit: 4096,
            doc_sweep_disabled: false,
            open_worktree_keep: Duration::from_secs(168 * HOUR),
            open_empty_dir_keep: Duration::from_secs(336 * HOUR),
            open_session_keep: Duration::from_secs(720 * HOUR),
        }
    }
}

impl Config {
    /// From the node's environment; anything unset or unreadable keeps its
    /// default.
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// From `get`, by the variables' names: [`Config::from_env`] for a test.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        Self::over(Config::default(), get)
    }

    /// `base`, with what `get` sets by the variables' names over it (one
    /// unset or unreadable leaves `base`'s): floored.
    pub fn over(base: Config, get: impl Fn(&str) -> Option<String>) -> Self {
        let mut config = base;
        let number = |name: &str| get(name).and_then(|value| value.trim().parse::<u64>().ok());
        let on = |value: String| matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on");
        if let Some(value) = get(DISABLED_VAR) {
            config.enabled = !on(value);
        }
        if let Some(value) = get(DOC_SWEEP_DISABLED_VAR) {
            config.doc_sweep_disabled = on(value);
        }
        if let Some(secs) = number(INTERVAL_VAR) {
            config.every = Duration::from_secs(secs);
        }
        if let Some(secs) = number(ACTIVE_GRACE_VAR) {
            config.active_grace = Duration::from_secs(secs);
        }
        if let Some(hours) = number(JOURNAL_KEEP_VAR) {
            config.journal_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(hours) = number(HARNESS_KEEP_VAR) {
            config.harness_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(mib) = number(HARNESS_MAX_VAR) {
            config.harness_max_bytes = mib.saturating_mul(MIB);
        }
        if let Some(hours) = number(HARNESS_LOG_KEEP_VAR) {
            config.harness_log_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(mib) = number(HARNESS_LOG_MAX_VAR) {
            config.harness_log_max_bytes = mib.saturating_mul(MIB);
        }
        if let Some(hours) = number(THREAD_DIR_KEEP_VAR) {
            config.thread_dir_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(hours) = number(WORKTREE_KEEP_VAR) {
            config.worktree_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(most) = number(WORKTREE_REAP_LIMIT_VAR) {
            config.worktree_reap_limit = usize::try_from(most).unwrap_or(usize::MAX);
        }
        if let Some(hours) = number(ARCHIVED_SESSION_KEEP_VAR) {
            config.archived_session_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(hours) = number(DOC_ARCHIVED_KEEP_VAR) {
            config.doc_archived_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(hours) = number(DOC_OPEN_KEEP_VAR) {
            config.doc_open_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(mib) = number(DOC_MAX_VAR) {
            config.doc_max_bytes = mib.saturating_mul(MIB);
        }
        if let Some(most) = number(DOC_REAP_LIMIT_VAR) {
            config.doc_reap_limit = usize::try_from(most).unwrap_or(usize::MAX);
        }
        if let Some(hours) = number(OPEN_WORKTREE_KEEP_VAR) {
            config.open_worktree_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(hours) = number(OPEN_EMPTY_DIR_KEEP_VAR) {
            config.open_empty_dir_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        if let Some(hours) = number(OPEN_SESSION_KEEP_VAR) {
            config.open_session_keep = Duration::from_secs(hours.saturating_mul(HOUR));
        }
        config.floored()
    }

    /// This, with what a node's own settings set over it (`overrides`):
    /// floored as the environment's is.
    pub fn with_overrides(mut self, overrides: &Overrides) -> Self {
        let hours = |hours: u64| Duration::from_secs(hours.saturating_mul(HOUR));
        if let Some(enabled) = overrides.enabled {
            self.enabled = enabled;
        }
        if let Some(mib) = overrides.harness_max_mb {
            self.harness_max_bytes = mib.saturating_mul(MIB);
        }
        if let Some(h) = overrides.open_worktree_keep_hours {
            self.open_worktree_keep = hours(h);
        }
        if let Some(h) = overrides.open_empty_dir_keep_hours {
            self.open_empty_dir_keep = hours(h);
        }
        if let Some(h) = overrides.open_session_keep_hours {
            self.open_session_keep = hours(h);
        }
        // An archived thread's keeps, set by its member: `0` is off (kept
        // for as long as [`NEVER`]), as the open ones' are.
        let archived = |h: u64| if h == 0 { NEVER } else { hours(h) };
        if let Some(h) = overrides.archived_session_keep_hours {
            self.archived_session_keep = archived(h);
        }
        if let Some(h) = overrides.thread_dir_keep_hours {
            self.thread_dir_keep = archived(h);
        }
        self.floored()
    }

    /// No window shorter than the grace, and no grace or interval below
    /// their floors.
    fn floored(mut self) -> Self {
        self.every = self.every.max(EVERY_FLOOR);
        self.active_grace = self.active_grace.max(GRACE_FLOOR);
        for keep in [&mut self.journal_keep, &mut self.harness_keep, &mut self.harness_log_keep, &mut self.thread_dir_keep, &mut self.empty_dir_keep, &mut self.worktree_keep, &mut self.archived_session_keep, &mut self.doc_archived_keep, &mut self.doc_open_keep] {
            *keep = (*keep).max(self.active_grace);
        }
        // An open thread's keeps: zero stays off; any other is at least
        // the open floor and the grace.
        let open_floor = OPEN_KEEP_FLOOR.max(self.active_grace);
        for keep in [&mut self.open_worktree_keep, &mut self.open_empty_dir_keep, &mut self.open_session_keep] {
            if !keep.is_zero() {
                *keep = (*keep).max(open_floor);
            }
        }
        self
    }
}

// --- what the sweep reaches --------------------------------------------------

/// What a sweep asks of the node, and does through it: the node's own
/// ([`NodeHost`]), or a test's.
pub trait Host {
    /// The node's folder.
    fn data(&self) -> &Path;
    /// The engine's folder of run journals.
    fn journals(&self) -> Option<PathBuf>;
    fn store(&self) -> &Store;
    /// Copies of past sessions placed for threads to go on from.
    fn placed(&self) -> HashSet<PathBuf>;
    /// Whether a task follows the thread now.
    fn followed(&self, thread: &ThreadId) -> bool;
    /// Whether the chat has a process or a turn running in the engine.
    fn busy(&self, chat: &str) -> bool;
    /// Remove a chat's journal through the engine.
    fn discard_journal(&self, chat: &str);
    /// Drop the engine's own copy of a chat's conversation, its row kept
    /// (`crate::engine::Engine::purge_chat_doc`).
    fn purge_chat_doc(&self, chat: &str);
    /// Blank the start of the chat's last message on the row the engine
    /// keeps of it (`crate::engine::Engine::forget_message_preview`).
    fn forget_message_preview(&self, chat: &str);
    /// Remove the pictures the engine stored for each of `chats`, and what
    /// went by chat (`crate::engine::Engine::purge_chats_images`).
    fn purge_chats_images(&self, chats: &[&str]) -> BTreeMap<String, PurgedImages>;
    /// The files `doc` alone names, for [`Self::purge_chats_images`] to find
    /// once it is dropped (`crate::engine::Engine::untagged_media_paths`).
    fn doc_untagged_media(&self, _doc: &str) -> zeron_doc::ChatMediaPaths {
        zeron_doc::ChatMediaPaths::default()
    }
    /// Remove a chat from the engine for good.
    fn delete_chat(&self, chat: &str);
    /// The session the chat's next run would resume, as the engine keeps it.
    fn resume_session(&self, chat: &str) -> Option<String>;
    /// The number of the last event of the chat's journal on disk
    /// (`crate::engine::Engine::journal_tail`).
    fn journal_tail(&self, chat: &str) -> Option<Option<u64>>;
    /// Read what is left of a harness's usage before its files go; false
    /// when that could not be done.
    fn flush_usage(&self, harness: &str) -> bool;
    /// Every doc the engine's docs store keeps, with its bytes
    /// (`crate::engine::Engine::doc_sizes`).
    fn doc_sizes(&self) -> anyhow::Result<Vec<(String, u64)>>;
    /// When the doc was last saved whole, in ms.
    fn doc_saved_at(&self, doc: &str) -> Option<i64>;
    /// Whether the doc (and its sub-agents' docs) has sync work kept on
    /// disk; one that cannot be told has.
    fn doc_pending_sync(&self, doc: &str, include_subagents: bool) -> bool;
    /// Drop the doc (and its sub-agents' docs) only while nothing works on
    /// it (`crate::engine::Engine::purge_chat_doc_if_idle`): whether it went.
    fn purge_chat_doc_if_idle(&self, doc: &str, include_subagents: bool) -> bool;
    /// The docs store's upkeep: the pages it gave back to the disk. A file
    /// from before is converted (holding the store whole) only with
    /// `allow_conversion`.
    fn maintain_docs_store(&self, allow_conversion: bool) -> anyhow::Result<u64>;
    /// Whether a warm consult session keeps `chat` between its turns.
    fn is_warm_chat(&self, chat: &str) -> bool;
    /// Whether no turn runs in the engine now.
    fn engine_idle(&self) -> bool;
    /// The threads that have an Isolated VM now. With no node running none has:
    /// those kept in one are told from the node's folder either way
    /// ([`VmLooks::look_sync`]).
    fn live_vm_keys(&self) -> HashSet<String> {
        HashSet::new()
    }
    /// The threads of which a VM is still here, though it was stopped or is none
    /// this node loaded: something of it may run, and write, yet. Where that
    /// cannot be told of each, those it can be told of, as an error. With no node
    /// running no VM is taken for over anyway.
    fn left_vm_keys(&self) -> Result<HashSet<String>, HashSet<String>> {
        Ok(HashSet::new())
    }
    /// No node runs on the folder (`pill-node gc` with the node stopped,
    /// or a look beside one that answers no requests): there is no engine
    /// to ask what a chat would resume or to take a journal or doc through,
    /// and no usage to read before a session goes. The sweep then leaves
    /// the journals, the harnesses' sessions and the engine's docs alone.
    fn offline(&self) -> bool {
        false
    }
    /// A sweep that ran (never a dry run) ended so, said as it ends, before
    /// another can start ([`single_flight`]).
    fn sweep_ended(&self, _swept: &Swept) {}
}

/// The node's own [`Host`].
pub struct NodeHost(pub Arc<Node>);

impl Host for NodeHost {
    fn data(&self) -> &Path {
        &self.0.shared.config.data
    }
    /// For the node's next look at itself, whoever asked for the sweep.
    fn sweep_ended(&self, swept: &Swept) {
        crate::diagnostics::note_sweep(&self.0, swept.summary(now_ms()));
    }
    fn journals(&self) -> Option<PathBuf> {
        Some(self.0.engine.journals_dir())
    }
    fn store(&self) -> &Store {
        self.0.store()
    }
    fn placed(&self) -> HashSet<PathBuf> {
        self.0.sessions.placed()
    }
    fn followed(&self, thread: &ThreadId) -> bool {
        self.0.threads.followed(thread)
    }
    fn busy(&self, chat: &str) -> bool {
        self.0.engine.has_process(chat) || self.0.engine.turn_running(chat)
    }
    fn discard_journal(&self, chat: &str) {
        self.0.engine.discard_journal(chat);
    }
    fn purge_chat_doc(&self, chat: &str) {
        self.0.engine.purge_chat_doc(chat);
    }
    fn forget_message_preview(&self, chat: &str) {
        self.0.engine.forget_message_preview(chat);
    }
    fn purge_chats_images(&self, chats: &[&str]) -> BTreeMap<String, PurgedImages> {
        // With what the docs a sweep dropped named ([`prune_doc`]). Of a
        // chat whose list cannot be read, the rest goes, and it is an error:
        // the chat stays owed, and its list kept.
        let (mut extra, mut unread) = (BTreeMap::new(), Vec::new());
        for chat in chats {
            match self.0.store().untagged_media(chat) {
                Ok(media) if media.is_empty() => {}
                Ok(media) => {
                    extra.insert((*chat).to_owned(), media);
                }
                Err(err) => {
                    tracing::warn!(%chat, error = %err, "the files a chat's dropped docs named could not be read: they are left for now");
                    unread.push(*chat);
                }
            }
        }
        let mut purged = self.0.engine.purge_chats_images_with_extra(chats, &extra);
        for chat in unread {
            purged.entry(chat.to_owned()).or_default().errors += 1;
        }
        purged
    }
    fn doc_untagged_media(&self, doc: &str) -> zeron_doc::ChatMediaPaths {
        self.0.engine.untagged_media_paths(doc)
    }
    fn delete_chat(&self, chat: &str) {
        self.0.engine.delete_chat(chat);
    }
    fn resume_session(&self, chat: &str) -> Option<String> {
        self.0.engine.resume_session(chat)
    }
    fn journal_tail(&self, chat: &str) -> Option<Option<u64>> {
        self.0.engine.journal_tail(chat)
    }
    fn flush_usage(&self, harness: &str) -> bool {
        crate::run_usage::flush_harness(&self.0, harness)
    }
    fn doc_sizes(&self) -> anyhow::Result<Vec<(String, u64)>> {
        self.0.engine.doc_sizes()
    }
    fn doc_saved_at(&self, doc: &str) -> Option<i64> {
        self.0.engine.doc_saved_at(doc)
    }
    fn doc_pending_sync(&self, doc: &str, include_subagents: bool) -> bool {
        self.0.engine.doc_pending_sync(doc, include_subagents)
    }
    fn purge_chat_doc_if_idle(&self, doc: &str, include_subagents: bool) -> bool {
        self.0.engine.purge_chat_doc_if_idle(doc, include_subagents)
    }
    fn maintain_docs_store(&self, allow_conversion: bool) -> anyhow::Result<u64> {
        self.0.engine.maintain_docs_store(allow_conversion)
    }
    fn is_warm_chat(&self, chat: &str) -> bool {
        self.0.asks.warm.has_chat(chat)
    }
    fn live_vm_keys(&self) -> HashSet<String> {
        self.0.shared.vm.live_keys()
    }
    fn left_vm_keys(&self) -> Result<HashSet<String>, HashSet<String>> {
        self.0.shared.vm.left_keys_told()
    }
    fn engine_idle(&self) -> bool {
        !self.0.engine.any_active()
    }
}

/// What one sweep, or one removal, took.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub journals: usize,
    pub sessions: usize,
    pub thread_dirs: usize,
    /// Archived threads' worktrees removed ([`crate::git::reap_managed_worktree`]).
    pub worktrees: usize,
    pub bytes: u64,
    /// How far the harnesses' stores stay past their caps after the sweep,
    /// summed. What holds each there is in `over_cap`: sessions threads
    /// here would resume, placed copies and recent writes, which are never
    /// taken, and sessions that could go and did not (a removal failed, or
    /// usage could not be read first), tried again at the next sweep.
    pub over_cap_bytes: u64,
    /// Each store left past its cap, and what keeps it there
    /// ([`OverCap`]): `over_cap_bytes`, said store by store.
    pub over_cap: Vec<OverCap>,
    /// In a dry run, what each store with any session holds that no sweep
    /// takes and what this one would, past its cap or not
    /// ([`StoreShare`]). A store not here was not looked at (the sessions
    /// threads here would resume could not be read, or the node is
    /// stopped), which is not the same as holding nothing.
    pub shares: Vec<StoreShare>,
    /// Archives packed for threads' sandboxes left behind
    /// ([`sweep_packs`]), and folders of them of threads gone.
    pub packs: usize,
    /// Harnesses' own logs removed ([`sweep_harness_logs`], and a purge's
    /// [`purge_harness_logs`]).
    pub logs: usize,
    /// Pictures the engine stored for a purged or removed thread's chats
    /// ([`purge_thread_images`]).
    pub images: usize,
    /// Chats whose pictures could not go yet, noted to be tried again
    /// ([`retry_owed_images`]).
    pub images_owed: usize,
    /// Each harness's log folder left past its cap, and what keeps it there
    /// ([`LogsOverCap`]).
    pub logs_over_cap: Vec<LogsOverCap>,
    /// Folders found in a harness's log folder: none is expected there,
    /// and none is looked in or taken.
    pub log_folders: Vec<PathBuf>,
    /// Steps that failed (each said in the log as it happened).
    pub errors: usize,
    /// Orders done long ago let go of the node's file ([`Store::prune_done_inbox`]).
    pub inbox_pruned: usize,
    /// The node's file's freed pages given back to the disk
    /// ([`Store::incremental_vacuum`]).
    pub pages_reclaimed: u64,
    /// Chat docs (and sub-agents' docs) dropped from the engine's docs
    /// store ([`prune_docs`]).
    pub docs_pruned: usize,
    /// What those docs held.
    pub docs_bytes: u64,
    /// The docs store's freed pages given back to the disk.
    pub docs_pages_reclaimed: u64,
}

impl Swept {
    /// How it ended, for the node's next look at itself
    /// ([`crate::diagnostics`]): its stores past their caps among it.
    pub fn summary(&self, at: pill_proto::Millis) -> pill_proto::node_diag::RetentionSummary {
        pill_proto::node_diag::RetentionSummary {
            at,
            bytes_taken: self.bytes.saturating_add(self.docs_bytes),
            over_cap_bytes: self.over_cap_bytes,
            pages_reclaimed: self.pages_reclaimed,
            errors: self.errors as u64,
            over_cap: self
                .over_cap
                .iter()
                .map(|over| pill_proto::node_diag::OverCapStore {
                    harness: over.harness.to_owned(),
                    total_bytes: over.total_bytes,
                    over_bytes: over.over_bytes,
                    resumable_bytes: over.resumable_bytes,
                    resumable_sessions: over.resumable_sessions as u64,
                    placed_bytes: over.placed_bytes,
                    recent_bytes: over.recent_bytes,
                    left_bytes: over.left_bytes,
                })
                .collect(),
        }
    }
}

/// A harness's store left past its cap after a sweep, and what of it the
/// sweep may not take, by why: the cap is a bound on what can go, never on
/// what threads here still need.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverCap {
    pub harness: &'static str,
    /// What the store holds.
    pub total_bytes: u64,
    /// How far past its cap.
    pub over_bytes: u64,
    /// Sessions a thread here would resume (open, or archived within
    /// [`Config::archived_session_keep`]).
    pub resumable_bytes: u64,
    pub resumable_sessions: usize,
    /// Sessions placed for a thread to go on from, or with files of other
    /// names (a placed copy is a hard link).
    pub placed_bytes: u64,
    /// Sessions written within [`Config::active_grace`].
    pub recent_bytes: u64,
    /// Sessions that could go and did not (a removal failed, or usage could
    /// not be read first).
    pub left_bytes: u64,
}

/// What of a harness's store a dry run found pinned, and what it would take
/// ([`Swept::shares`]). The rest was written lately, or is within its keep
/// and the cap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreShare {
    pub harness: &'static str,
    /// [`OverCap::resumable_bytes`] and [`OverCap::placed_bytes`].
    pub pinned_bytes: u64,
    pub reclaimable_bytes: u64,
}

/// A harness's log folder ([`HARNESS_LOGS`]) left past
/// [`Config::harness_log_max_bytes`] after a sweep, and what of it the sweep
/// may not take, by why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogsOverCap {
    /// The folder, as [`HARNESS_LOGS`] names it.
    pub folder: &'static str,
    /// What its logs hold.
    pub total_bytes: u64,
    /// How far past its cap.
    pub over_bytes: u64,
    /// Logs written within [`Config::active_grace`] (a process may still be
    /// writing them).
    pub recent_bytes: u64,
    /// Logs that could go and did not (a removal failed), tried again at
    /// the next sweep.
    pub left_bytes: u64,
}

/// How often a store that stays past its cap by about as much is said
/// again ([`OverCapWarnings`]).
const OVER_CAP_WARN_EVERY: Duration = Duration::from_secs(24 * HOUR);

/// What of each store past its cap was last said, and when: a store is
/// said again only when it first goes past its cap (or again after falling
/// under it), when how far past moves by a tenth or more of what was last
/// said, or a day ([`OVER_CAP_WARN_EVERY`]) on.
#[derive(Debug, Default)]
pub struct OverCapWarnings {
    said: HashMap<&'static str, (u64, SystemTime)>,
}

impl OverCapWarnings {
    /// Of the stores past their caps after a sweep, at `now`, those to say,
    /// noted as said. A store no longer among them is forgotten: past its
    /// cap again, it is said at once.
    pub fn due<'a>(&mut self, over_cap: &'a [OverCap], now: SystemTime) -> Vec<&'a OverCap> {
        self.due_by(over_cap, |over| (over.harness, over.over_bytes), now)
    }

    /// [`OverCapWarnings::due`] for the harnesses' log folders
    /// ([`LogsOverCap`]); one instance says one kind or the other.
    pub fn due_logs<'a>(&mut self, over_cap: &'a [LogsOverCap], now: SystemTime) -> Vec<&'a LogsOverCap> {
        self.due_by(over_cap, |over| (over.folder, over.over_bytes), now)
    }

    fn due_by<'a, T>(&mut self, over_cap: &'a [T], said_of: impl Fn(&T) -> (&'static str, u64), now: SystemTime) -> Vec<&'a T> {
        self.said.retain(|key, _| over_cap.iter().any(|over| said_of(over).0 == *key));
        let mut due = Vec::new();
        for over in over_cap {
            let (key, over_bytes) = said_of(over);
            let say = match self.said.get(key) {
                None => true,
                Some(&(said, at)) => {
                    over_bytes.abs_diff(said).saturating_mul(10) >= said
                        || !now.duration_since(at).is_ok_and(|since| since < OVER_CAP_WARN_EVERY)
                }
            };
            if say {
                self.said.insert(key, (over_bytes, now));
                due.push(over);
            }
        }
        due
    }
}

impl Swept {
    fn took_anything(&self) -> bool {
        self.journals + self.sessions + self.thread_dirs + self.worktrees + self.packs + self.logs + self.images + self.inbox_pruned + self.docs_pruned > 0 || self.bytes > 0 || self.pages_reclaimed > 0 || self.docs_pages_reclaimed > 0
    }
}

// --- the sweep ---------------------------------------------------------------

/// Sweeps every [`Config::every`], the first [`Config::first_after`] the
/// node starts, by the settings it holds now ([`live_config`]): its
/// environment's, with its member's over them, taken again whenever the hub
/// sends them changed ([`settings_changed`]), no restart. Turned off, it
/// waits, and sweeps again once turned on; `pill-node gc`, a fresh look the
/// hub asks for and a cleanup it asks for are answered either way. After
/// each sweep, the node says what its folder holds to a hub that speaks of
/// it ([`NodeFrame::Storage`](pill_proto::wire::NodeFrame::Storage)).
pub fn run(node: &Arc<Node>) {
    let config = live_config(node);
    // What this node sweeps by, kept for `pill-node gc` to sweep by while
    // it is stopped ([`gc_at`]); kept again whenever it changes.
    keep_config(node.store(), &config);
    keep_threads_pictures(node);
    // The member's own `pill-node gc` is answered whether or not the sweep
    // runs on its schedule.
    #[cfg(unix)]
    serve_gc_socket(node);
    if !config.enabled {
        tracing::info!("the node's retention sweep is off on its schedule ({DISABLED_VAR}, or its member's setting): it runs once turned on");
    }
    let node = node.clone();
    tokio::spawn(async move {
        let mut due = tokio::time::Instant::now() + config.first_after;
        // A store kept over its cap by sessions threads would resume stays
        // so, a few bytes more or less each sweep: said again only when that
        // changes by much, or a day on ([`OverCapWarnings`]).
        let mut warnings = OverCapWarnings::default();
        let mut log_warnings = OverCapWarnings::default();
        // A folder in a harness's log folder is said once each run.
        let mut said_log_folders: HashSet<PathBuf> = HashSet::new();
        loop {
            // Until it is due and on, or its settings change: looked at
            // again then.
            let config = loop {
                let config = live_config(&node);
                let now = tokio::time::Instant::now();
                if config.enabled && now >= due {
                    break config;
                }
                let wait = if config.enabled { due - now } else { Duration::from_secs(24 * HOUR) };
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    () = node.shared.retention.changed.notified() => {}
                }
            };
            let host = NodeHost(node.clone());
            let at = config.clone();
            let report = node.shared.retention.reports(&node);
            match tokio::task::spawn_blocking(move || {
                let _flight = single_flight();
                let swept = sweep(&host, &at, SystemTime::now());
                // Measured under the same flight, for a hub that hears it,
                // when the sweep changed anything or the last measure is
                // old ([`Live::report_due`]): a measure walks the folder.
                let measured = (report && host.0.shared.retention.report_due(&swept, now_ms())).then(|| measure_with(&host, &at, SystemTime::now()).0);
                (swept, measured)
            })
            .await
            {
                Ok((swept, measured)) => {
                    node.shared.retention.note_sweep(summary_of(&swept, false));
                    if let Some(breakdown) = measured {
                        say(&node, node.shared.retention.measured(&breakdown, config.enabled, None));
                    }
                    let due = warnings.due(&swept.over_cap, SystemTime::now());
                    let logs_due = log_warnings.due_logs(&swept.logs_over_cap, SystemTime::now());
                    let over_cap_changed = !due.is_empty() || !logs_due.is_empty();
                    for over in logs_due {
                        tracing::warn!(
                            folder = over.folder,
                            total_bytes = over.total_bytes,
                            over_bytes = over.over_bytes,
                            recent_bytes = over.recent_bytes,
                            left_bytes = over.left_bytes,
                            "a harness's log folder stays past its cap: held there by logs written within the active grace (never taken) and logs that could go and did not (left: a removal failed; tried again next sweep)"
                        );
                    }
                    for folder in &swept.log_folders {
                        if said_log_folders.insert(folder.clone()) {
                            tracing::warn!(folder = %folder.display(), "a folder was found in a harness's log folder: it is neither looked in nor taken");
                        }
                    }
                    for over in due {
                        tracing::warn!(
                            harness = over.harness,
                            total_bytes = over.total_bytes,
                            over_bytes = over.over_bytes,
                            resumable_bytes = over.resumable_bytes,
                            resumable_sessions = over.resumable_sessions,
                            placed_bytes = over.placed_bytes,
                            recent_bytes = over.recent_bytes,
                            left_bytes = over.left_bytes,
                            "a harness's store stays past its cap: held there by sessions threads here would resume, placed copies and recent writes (never taken), and sessions that could go and did not (left: a removal failed, or usage could not be read; tried again next sweep)"
                        );
                    }
                    if swept.took_anything() || swept.errors > 0 || over_cap_changed {
                        tracing::info!(
                            journals = swept.journals,
                            sessions = swept.sessions,
                            thread_dirs = swept.thread_dirs,
                            worktrees = swept.worktrees,
                            packs = swept.packs,
                            logs = swept.logs,
                            images = swept.images,
                            images_owed = owed_if_any(&swept),
                            bytes = swept.bytes,
                            over_cap_bytes = swept.over_cap_bytes,
                            inbox_pruned = swept.inbox_pruned,
                            pages_reclaimed = swept.pages_reclaimed,
                            docs_pruned = swept.docs_pruned,
                            docs_bytes = swept.docs_bytes,
                            docs_pages_reclaimed = swept.docs_pages_reclaimed,
                            errors = swept.errors,
                            "the retention sweep took what threads left on disk"
                        );
                    }
                }
                Err(err) => {
                    node.shared.retention.note_error(format!("the retention sweep stopped: {err}"));
                    tracing::warn!(error = %err, "the retention sweep stopped");
                }
            }
            // The file checkpoints of threads no longer here (a removal that
            // could not reach them).
            let dropped = crate::checkpoints::sweep_orphans(&node).await;
            if dropped > 0 {
                tracing::info!(refs = dropped, "the retention sweep let go of removed threads' file checkpoints");
            }
            due = tokio::time::Instant::now() + config.every;
        }
    });
}

/// `config` kept in the node's file ([`RETENTION_CONFIG_KEY`]), for
/// `pill-node gc` to sweep by while the node is stopped.
fn keep_config(store: &Store, config: &Config) {
    match serde_json::to_string(config) {
        Ok(text) => {
            if let Err(err) = store.set_meta(RETENTION_CONFIG_KEY, &text) {
                tracing::warn!(error = %err, "the node's retention settings could not be kept for `pill-node gc`");
            }
        }
        Err(err) => tracing::warn!(error = %err, "the node's retention settings could not be written down"),
    }
}

// --- live: the member's settings and what the hub is told (GC-2) ----------

/// A node's retention as it runs ([`crate::node::Shared::retention`]): what
/// wakes its schedule when its member's settings change, and what it last
/// told the hub of its folder.
#[derive(Debug, Default)]
pub struct Live {
    /// Woken by [`settings_changed`]: the schedule looks at its settings
    /// again (turned on, it sweeps when due).
    changed: tokio::sync::Notify,
    /// The hub of this connection speaks of storage
    /// ([`pill_proto::storage::NODE_STORAGE_GC_FEATURE`]).
    hub_speaks: std::sync::atomic::AtomicBool,
    /// A fresh look for the hub is under way: another asked meanwhile is
    /// answered by it.
    measuring: std::sync::atomic::AtomicBool,
    /// A cleanup the hub asked for is under way: another is refused.
    cleaning: std::sync::atomic::AtomicBool,
    /// The last sweep that ran ([`Live::note_sweep`]: on its schedule, or a
    /// cleanup asked for, never a dry run), whether or not it took
    /// anything; and the last error: that sweep's could-not-remove count,
    /// or why the last sweep or measure stopped ([`Live::note_error`]),
    /// cleared by the next sweep with none.
    last: Mutex<(Option<pill_proto::storage::LastSweepSummary>, Option<String>)>,
    /// What the folder held as last measured, with the last sweep that ran
    /// (never a dry run's): said again as the node connects or its settings
    /// change, unmeasured.
    last_report: Mutex<Option<pill_proto::storage::NodeStorageReport>>,
    /// How the last sweep that ran ended, each store past its cap among it,
    /// for the node's look at itself ([`crate::diagnostics`]).
    ended: Mutex<Option<pill_proto::node_diag::RetentionSummary>>,
}

/// After a scheduled sweep that took nothing and failed at nothing, the
/// folder is measured and told the hub again only this long after the
/// last measure ([`Live::report_due`]): a measure walks the whole folder.
pub const STORAGE_REPORT_EVERY: Duration = Duration::from_secs(6 * HOUR);

/// What a scheduled sweep frees, at least, to be told the hub before
/// [`STORAGE_REPORT_EVERY`] is up ([`Live::report_due`]), when it took no
/// worktree or thread's folder.
pub const MATERIAL_SWEEP: u64 = 256 * MIB;

/// A sweep's error as the hub is told it: how many things it could not
/// remove, none when it removed all it tried.
fn sweep_error(errors: u64) -> Option<String> {
    (errors > 0).then(|| format!("{errors} could not be removed: tried again next sweep"))
}

/// Lets a flag of [`Live`] go once dropped.
struct Flag<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for Flag<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

impl<'a> Flag<'a> {
    /// The flag taken, or None while another holds it.
    fn take(flag: &'a std::sync::atomic::AtomicBool) -> Option<Flag<'a>> {
        use std::sync::atomic::Ordering;
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).ok().map(|_| Flag(flag))
    }
}

impl Live {
    /// Whether the node tells its hub of its folder: a hub that speaks of
    /// it, and a machine (a cloud sandbox's disk goes with it).
    fn reports(&self, node: &Node) -> bool {
        self.hub_speaks.load(std::sync::atomic::Ordering::Acquire) && !node.shared.is_sandbox_server()
    }

    /// A sweep that ran: the last one, and its errors as the last error.
    fn note_sweep(&self, summary: pill_proto::storage::LastSweepSummary) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.1 = sweep_error(summary.errors);
        last.0 = Some(summary);
    }

    /// How a sweep that ran ended ([`Live::ended`]).
    pub(crate) fn note_ended(&self, summary: pill_proto::node_diag::RetentionSummary) {
        *self.ended.lock().unwrap_or_else(PoisonError::into_inner) = Some(summary);
    }

    /// How the last sweep that ran ended, whether or not the sweep is on now.
    pub(crate) fn ended(&self) -> Option<pill_proto::node_diag::RetentionSummary> {
        self.ended.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// A sweep or a measure that stopped.
    fn note_error(&self, why: String) {
        self.last.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(why);
    }

    /// What the folder holds (`breakdown`) as the hub is told it, with the
    /// last sweep (or `sweep`, a cleanup just asked for, a dry run's too),
    /// kept (with the last sweep that ran, never `sweep`) to say again as
    /// the node connects or its settings change.
    fn measured(&self, breakdown: &StorageBreakdown, automatic: bool, sweep: Option<pill_proto::storage::LastSweepSummary>) -> pill_proto::storage::NodeStorageReport {
        let (last_sweep, last_error) = self.last.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let kept = report_of(breakdown, automatic, last_sweep, last_error);
        let said = match sweep {
            Some(sweep) => pill_proto::storage::NodeStorageReport { last_sweep: Some(sweep), ..kept.clone() },
            None => kept.clone(),
        };
        *self.last_report.lock().unwrap_or_else(PoisonError::into_inner) = Some(kept);
        said
    }

    /// A cleanup asked for is done (`summary`; `dry_run`: it took nothing):
    /// noted as the last sweep unless a dry run, and the folder after it
    /// ([`Live::measured`]) with its summary.
    fn cleaned(&self, breakdown: &StorageBreakdown, automatic: bool, summary: pill_proto::storage::LastSweepSummary, dry_run: bool) -> pill_proto::storage::NodeStorageReport {
        if !dry_run {
            self.note_sweep(summary.clone());
        }
        self.measured(breakdown, automatic, Some(summary))
    }

    /// What was last told, kept with the sweep's on/off as it is now
    /// (`automatic`), the last sweep and error as they are now ([`Live::last`],
    /// never older than the measure's), and when it was measured left as it
    /// was: None when nothing was measured yet.
    fn kept_with(&self, automatic: bool) -> Option<pill_proto::storage::NodeStorageReport> {
        let (last_sweep, last_error) = self.last.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut kept = self.last_report.lock().unwrap_or_else(PoisonError::into_inner);
        let report = kept.as_mut()?;
        report.automatic_enabled = automatic;
        report.last_sweep = last_sweep;
        report.last_error = last_error;
        report.defaults = defaults_of(&Config::from_env());
        Some(report.clone())
    }

    /// Whether a scheduled sweep (`swept`) is followed by a measure told the
    /// hub: one that changed the folder materially ([`MATERIAL_SWEEP`]), one
    /// whose error is not the one last told (it came, changed or cleared),
    /// none measured yet, or the last measured [`STORAGE_REPORT_EVERY`] ago
    /// (`now_ms`). The routine tidying of every sweep (journals, logs, the
    /// node's file) alone is no reason to walk the folder again.
    fn report_due(&self, swept: &Swept, now_ms: i64) -> bool {
        let kept = self.last_report.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(last) = kept.as_ref() else { return true };
        let material = swept.worktrees + swept.thread_dirs > 0 || swept.bytes.saturating_add(swept.docs_bytes) >= MATERIAL_SWEEP;
        let every = i64::try_from(STORAGE_REPORT_EVERY.as_millis()).unwrap_or(i64::MAX);
        material || sweep_error(u64::try_from(swept.errors).unwrap_or(u64::MAX)) != last.last_error || now_ms.saturating_sub(last.measured_at) >= every
    }
}

/// `report` said to the hub, if this node tells it ([`Live::reports`]).
fn say(node: &Node, report: pill_proto::storage::NodeStorageReport) {
    if node.shared.retention.reports(node) {
        node.link.send(pill_proto::wire::NodeFrame::Storage(report));
    }
}

/// What a node's member set ([`pill_proto::storage::NodeRetentionSettings`])
/// as [`Overrides`] over its environment: one to one.
pub fn overrides_of(settings: &pill_proto::storage::NodeRetentionSettings) -> Overrides {
    Overrides {
        enabled: settings.enabled,
        harness_max_mb: settings.harness_max_mb,
        open_worktree_keep_hours: settings.open_worktree_keep_hours,
        open_empty_dir_keep_hours: settings.open_empty_dir_keep_hours,
        open_session_keep_hours: settings.open_session_keep_hours,
        archived_session_keep_hours: settings.archived_session_keep_hours,
        thread_dir_keep_hours: settings.thread_dir_keep_hours,
    }
}

/// What each setting its member leaves out comes to on this node, as the
/// hub is told it ([`pill_proto::storage::NodeStorageReport::defaults`]):
/// `config` is the environment's alone ([`Config::from_env`]), never with
/// the member's over it ([`live_config`]). Every field is said. MiB are
/// rounded up as hours are ([`keep_hours`]): `0` is no cap, and only that.
pub fn defaults_of(config: &Config) -> pill_proto::storage::NodeRetentionSettings {
    pill_proto::storage::NodeRetentionSettings {
        enabled: Some(config.enabled),
        harness_max_mb: Some(config.harness_max_bytes.div_ceil(MIB)),
        open_worktree_keep_hours: Some(keep_hours(config.open_worktree_keep)),
        open_empty_dir_keep_hours: Some(keep_hours(config.open_empty_dir_keep)),
        open_session_keep_hours: Some(keep_hours(config.open_session_keep)),
        archived_session_keep_hours: Some(keep_hours(config.archived_session_keep)),
        thread_dir_keep_hours: Some(keep_hours(config.thread_dir_keep)),
    }
}

/// A keep as it is said, in hours: `0` only where it is off (zero, or
/// [`NEVER`]). Rounded up: a keep under an hour (an archived thread's comes
/// down to [`Config::active_grace`], five minutes at the least) said as `0`
/// would read as kept for good, the opposite of what it is.
fn keep_hours(keep: Duration) -> u64 {
    if keep.is_zero() || keep >= NEVER { 0 } else { keep.as_secs().div_ceil(HOUR).max(1) }
}

/// The settings the node sweeps by now: its environment's, with its
/// member's (as the hub last sent them, kept in its file) over them.
pub fn live_config(node: &Node) -> Config {
    Config::from_env().with_overrides(&overrides_of(&node.shared.raw_settings().retention))
}

/// The hub sent the member's retention settings changed: taken at once (the
/// schedule woken), kept for `pill-node gc` to sweep by while the node is
/// stopped, and the hub told at once whether the sweep runs on its own now
/// (the last measure said again, nothing walked; and a look at itself,
/// which says how the last sweep ended only while the sweep is on).
pub fn settings_changed(node: &Arc<Node>) {
    let config = live_config(node);
    keep_config(node.store(), &config);
    tracing::info!(automatic = config.enabled, "the node's retention settings changed: taken now");
    let live = &node.shared.retention;
    live.changed.notify_one();
    crate::diagnostics::look_soon();
    if let Some(report) = live.kept_with(config.enabled) {
        say(node, report);
    }
}

/// The node was welcomed by a hub (`speaks`: one that hears of its folder):
/// told what it last said, or, said nothing yet, what it measures now.
pub fn hub_welcomed(node: &Arc<Node>, speaks: bool) {
    let live = &node.shared.retention;
    live.hub_speaks.store(speaks, std::sync::atomic::Ordering::Release);
    if !live.reports(node) {
        return;
    }
    match live.kept_with(live_config(node).enabled) {
        Some(report) => say(node, report),
        None => {
            let node = node.clone();
            tokio::spawn(async move {
                if let Err(err) = refresh(&node).await {
                    tracing::warn!(error = %err, "the node's folder could not be measured for the hub");
                }
            });
        }
    }
}

/// Measures the node's folder ([`measure_storage`], off the runtime's
/// threads) and tells the hub. One asked while another is under way is
/// answered by that one.
pub async fn refresh(node: &Arc<Node>) -> anyhow::Result<()> {
    let live = &node.shared.retention;
    let Some(_measuring) = Flag::take(&live.measuring) else { return Ok(()) };
    let config = live_config(node);
    let host = NodeHost(node.clone());
    let at = config.clone();
    match tokio::task::spawn_blocking(move || measure_storage(&host, &at, SystemTime::now())).await {
        Ok(breakdown) => {
            say(node, live.measured(&breakdown, config.enabled, None));
            Ok(())
        }
        Err(err) => {
            live.note_error(format!("the node's folder could not be measured: {err}"));
            anyhow::bail!("the node's folder could not be measured: {err}")
        }
    }
}

/// A cleanup the hub asked for ([`gc`]: `dry_run`, only what it would
/// take), whether or not the sweep runs on its schedule, then the folder
/// measured and told the hub with the cleanup's summary. One at a time: a
/// second asked meanwhile is refused.
pub async fn run_gc(node: &Arc<Node>, dry_run: bool) -> anyhow::Result<()> {
    let live = &node.shared.retention;
    let Some(_cleaning) = Flag::take(&live.cleaning) else { anyhow::bail!("a cleanup is already running on this machine: try again once it is done") };
    let config = live_config(node);
    let host = NodeHost(node.clone());
    let at = config.clone();
    match tokio::task::spawn_blocking(move || gc(&host, &at, SystemTime::now(), dry_run)).await {
        Ok(report) => {
            let summary = summary_of_report(&report.swept, dry_run);
            tracing::info!(dry_run, bytes = report.swept.bytes, worktrees = report.swept.worktrees, sessions = report.swept.sessions, thread_dirs = report.swept.thread_dirs, "a cleanup the hub asked for is done");
            say(node, live.cleaned(&report.breakdown, config.enabled, summary, dry_run));
            Ok(())
        }
        Err(err) => {
            live.note_error(format!("the cleanup stopped: {err}"));
            anyhow::bail!("the cleanup stopped: {err}")
        }
    }
}

/// What a sweep took (or would), in short, for the hub.
pub fn summary_of(swept: &Swept, dry_run: bool) -> pill_proto::storage::LastSweepSummary {
    summary_of_report(&SweptSummary::from(swept), dry_run)
}

fn summary_of_report(swept: &SweptSummary, dry_run: bool) -> pill_proto::storage::LastSweepSummary {
    let n = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
    pill_proto::storage::LastSweepSummary {
        at: now_ms(),
        dry_run,
        bytes_freed: swept.bytes.saturating_add(swept.docs_bytes),
        journals: n(swept.journals),
        sessions: n(swept.sessions),
        thread_dirs: n(swept.thread_dirs),
        worktrees: n(swept.worktrees),
        packs: n(swept.packs),
        docs_pruned: n(swept.docs_pruned),
        errors: n(swept.errors),
    }
}

/// What the folder holds ([`StorageBreakdown`]) as the hub is told it, with
/// what the node's settings come to where its member sets none
/// ([`defaults_of`]).
pub fn report_of(breakdown: &StorageBreakdown, automatic: bool, last_sweep: Option<pill_proto::storage::LastSweepSummary>, last_error: Option<String>) -> pill_proto::storage::NodeStorageReport {
    let n = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
    pill_proto::storage::NodeStorageReport {
        measured_at: breakdown.measured_at,
        automatic_enabled: automatic,
        total_bytes: breakdown.total_bytes,
        reclaimable_bytes: breakdown.reclaimable_bytes,
        disk_free_bytes: breakdown.disk_free_bytes,
        disk_total_bytes: breakdown.disk_total_bytes,
        threads_bytes: breakdown.threads_bytes,
        thread_dirs: n(breakdown.thread_dirs),
        worktrees_bytes: breakdown.worktrees_bytes,
        worktrees: n(breakdown.worktrees),
        engine_bytes: breakdown.engine_bytes,
        database_bytes: breakdown.database_bytes,
        other_bytes: breakdown.other_bytes,
        harnesses: breakdown
            .harnesses
            .iter()
            .map(|held| pill_proto::storage::HarnessStorageUsage { harness: held.harness.clone(), bytes: held.bytes, sessions: n(held.sessions), cap_bytes: held.cap_bytes, over_cap_bytes: held.over_cap_bytes, pinned_bytes: held.pinned_bytes, reclaimable_bytes: held.reclaimable_bytes })
            .collect(),
        last_sweep,
        last_error,
        defaults: defaults_of(&Config::from_env()),
    }
}

/// Whether a sweep takes what it finds, or only says what it would take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SweepMode {
    /// What can go goes.
    #[default]
    Apply,
    /// Every look and check of [`SweepMode::Apply`], nothing removed,
    /// marked or written: [`Swept`] says what would go (its bytes, what
    /// would be freed). A worktree is counted only where git, asked as a
    /// sweep asks it, says nothing in it is lost
    /// ([`crate::git::would_reap_managed_worktree`]): one with work not
    /// committed, or a `.env`, is not said to be freed. Git is asked of only
    /// so many in one look ([`TreeTally::may_ask`]), and one kept is kept in
    /// mind for the next: where there are more, the first looks say less
    /// than would go, never more. Two things are told
    /// as near as can be without changing anything: the node's own file is
    /// not tidied at all, and a thread's folder is not counted beside a
    /// worktree in it that would go first (it still holds it), so a sweep
    /// may take more folders than are counted.
    DryRun,
}

impl SweepMode {
    fn apply(self) -> bool {
        self == SweepMode::Apply
    }
}

/// Held for the whole of a sweep or a measure in a running node
/// ([`single_flight`]): the sweep on its schedule, and one asked for by the
/// member (`pill-node gc`, through [`GC_SOCKET`]), go one at a time.
static SINGLE_FLIGHT: Mutex<()> = Mutex::new(());

/// One sweep or measure at a time ([`SINGLE_FLIGHT`]). Never taken under
/// the [`gate`], nor the gate's other locks: a sweep takes those itself.
pub fn single_flight() -> MutexGuard<'static, ()> {
    SINGLE_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One sweep over the journals, the harnesses' stores and the threads' own
/// folders.
pub fn sweep(host: &impl Host, config: &Config, now: SystemTime) -> Swept {
    sweep_with_mode(host, config, now, SweepMode::Apply)
}

/// [`sweep`], taking what it finds or (`DryRun`) only saying what it would.
/// In a running node, under [`single_flight`].
pub fn sweep_with_mode(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode) -> Swept {
    let mut swept = Swept::default();
    let offline = host.offline();
    empty_trash(host.data(), mode, &mut swept);
    // With no engine here (`Host::offline`): no journal goes (the engine
    // takes them), no session (what a chat would resume is the engine's to
    // say, and usage is read first), no doc.
    if !offline {
        sweep_journals(host, config, now, mode, &mut swept);
    }
    let resumable = if offline {
        None
    } else {
        match resumable_released(host, config, now) {
            Ok((resumable, released)) => {
                for store in &STORES {
                    sweep_store(host, config, now, mode, store, &resumable, &released, &mut swept);
                }
                sweep_overlay_brains(host, config, now, mode, &resumable, &released, &mut swept);
                sweep_vm_sessions(host, config, now, mode, &mut swept);
                Some(resumable)
            }
            Err(err) => {
                tracing::warn!(error = %err, "the sessions threads here would resume could not be read: no harness's session is taken");
                swept.errors += 1;
                None
            }
        }
    };
    // Threads' folders first: taking a pack's file from a folder in one
    // makes the folder new again, and so would keep the thread's folder a
    // round longer.
    sweep_thread_dirs(host, config, now, mode, &mut swept);
    sweep_overlays_apart(host, config, now, mode, &mut swept, crate::harness_tools::MUSE_OVERLAYS, "Muse's configuration folder apart");
    sweep_overlays_apart(host, config, now, mode, &mut swept, crate::harness_tools::CODEX_OVERLAYS, "Codex's home apart");
    sweep_packs(host.data(), host.store(), config, now, mode, &mut swept);
    sweep_harness_logs(host.data(), config, now, mode, &mut swept);
    sweep_codex_scratch(host.data(), config, now, mode, resumable.as_ref(), &mut swept);
    // What is owed of a chat before the docs, which name some of it: one
    // owed still keeps its doc ([`prune_doc`]).
    if !offline && mode.apply() {
        retry_owed_images(host, None, &mut swept);
    }
    if !offline {
        sweep_docs(host, config, now, mode, &mut swept);
    }
    if mode.apply() {
        sweep_store_file(host.store(), now, &mut swept);
        host.sweep_ended(&swept);
    }
    swept
}

/// The node's own file: orders done long ago go, pieces the hub
/// acknowledged past their keeping go, and the pages freed since
/// the last round are given back to the disk, a slice at a time. A file
/// from before is changed over to that first, once past the trial and the
/// start's own tidying (never while that writes), and tried at each round
/// until it is (a day apart after one that failed). Last, the write-ahead
/// log is folded back and cut, should a walk have kept it from that
/// before. Nothing here is a thread's, so none of it is under the [`gate`].
fn sweep_store_file(store: &Store, now: SystemTime, swept: &mut Swept) {
    let now_ms = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    match store.prune_done_inbox(now_ms) {
        Ok(pruned) => swept.inbox_pruned += pruned,
        Err(err) => {
            tracing::warn!(error = %err, "orders done long ago could not be let go");
            swept.errors += 1;
        }
    }
    // Pieces the hub acknowledged long enough ago, kept in case it is put
    // back to an earlier copy of its record, go too ([`Store::prune_acked`]).
    if let Err(err) = store.prune_acked(now_ms) {
        tracing::warn!(error = %err, "pieces the hub acknowledged long ago could not be let go");
        swept.errors += 1;
    }
    if store.contracting()
        && store.tidy_done()
        && let Err(err) = store.enable_incremental_vacuum()
    {
        tracing::warn!(error = %err, "the node's file could not be changed over to give back its freed pages");
    }
    match store.incremental_vacuum() {
        Ok(pages) => swept.pages_reclaimed += pages,
        Err(err) => {
            tracing::warn!(error = %err, "the node's file's freed pages could not be given back");
            swept.errors += 1;
        }
    }
    store.checkpoint_wal();
}

// --- the engine's docs -------------------------------------------------------

/// A sub-agent's doc is named `{chat}--sub--{suffix}`.
const SUBAGENT_DOC_SEPARATOR: &str = "--sub--";

/// The cap ([`Config::doc_max_bytes`]) never takes an open thread's chat doc
/// within this of its last turn, its last save or its journal's last
/// write: a session retired on its next turn starts again from that doc.
pub const OPEN_DOC_CAP_FLOOR: Duration = Duration::from_secs(24 * HOUR);

/// A chat id as the engine makes one: a hyphenated UUID, 36 characters.
fn canonical_uuid(id: &str) -> bool {
    id.len() == 36 && uuid::Uuid::try_parse(id).is_ok()
}

/// A chat's docs in the engine's store: its own (none when only its
/// sub-agents' are left) and its sub-agents', with their bytes.
#[derive(Debug, Default)]
struct DocTree {
    own: Option<u64>,
    subs: Vec<(String, u64)>,
}

impl DocTree {
    fn bytes(&self) -> u64 {
        self.own.unwrap_or(0) + self.subs.iter().map(|(_, bytes)| bytes).sum::<u64>()
    }

    fn docs(&self) -> usize {
        usize::from(self.own.is_some()) + self.subs.len()
    }

    /// The tree's docs by id: `root`'s own first.
    fn members<'a>(&'a self, root: &'a str) -> Vec<&'a str> {
        self.own.map(|_| root).into_iter().chain(self.subs.iter().map(|(sub, _)| sub.as_str())).collect()
    }
}

/// The engine's chat docs ([`prune_docs`], unless
/// [`Config::doc_sweep_disabled`]), then the docs store's upkeep at every
/// sweep, whether or not a doc went: freed pages given back, and a file
/// from before converted to give them back once it is small enough
/// ([`Host::maintain_docs_store`]), only while no turn runs in the engine
/// (the conversion's VACUUM holds the store whole).
fn sweep_docs(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    if config.doc_sweep_disabled {
        tracing::debug!("the engine's chat docs are kept ({DOC_SWEEP_DISABLED_VAR}); its store is still tidied");
    } else {
        prune_docs(host, config, now, mode, swept);
    }
    if !mode.apply() {
        return;
    }
    match host.maintain_docs_store(host.engine_idle()) {
        Ok(pages) => swept.docs_pages_reclaimed += pages,
        Err(err) => {
            tracing::warn!(error = %err, "the engine's docs store could not give back its freed pages");
            swept.errors += 1;
        }
    }
    if swept.docs_pruned > 0 || swept.docs_pages_reclaimed > 0 {
        tracing::info!(
            docs_pruned = swept.docs_pruned,
            docs_bytes = swept.docs_bytes,
            docs_pages_reclaimed = swept.docs_pages_reclaimed,
            "the engine's docs store was pruned and compacted"
        );
    }
}

/// The engine's copy of each chat's conversation (its doc, and its
/// sub-agents' docs) goes once it is idle long enough. What reads it then:
/// a thread's next turn resumes its harness's own session, which the engine
/// keeps in its registry (never taken here), and the hub keeps every
/// thread's whole transcript. Only a session the engine retires (silent,
/// poisoned, its tools never starting, timing out on resume, crashing)
/// starts again from the doc, replaying what is there
/// (`fork_history_prompt`); with the doc gone, that fresh session starts
/// without the conversation and the engine says so to the user. Four
/// passes, at most [`Config::doc_reap_limit`] docs in all:
///
/// 1. sub-agents' docs of a chat of no thread here, or of a thread not
///    followed and with no slot draining;
/// 2. docs of a chat of no thread here (a chat id the engine makes, a
///    UUID: any other doc of no thread here is something else's, kept),
///    but a warm consult session's;
/// 3. docs of threads archived for [`Config::doc_archived_keep`], or open,
///    unfollowed and idle (no turn, no save, no journal write) for
///    [`Config::doc_open_keep`];
/// 4. while the chat docs left hold more than [`Config::doc_max_bytes`],
///    those of archived threads first, then of open ones idle for at least
///    [`OPEN_DOC_CAP_FLOOR`], the longest idle first in each, none
///    followed or with a slot draining.
///
/// Never taken: the engine's own docs; a doc saved, or its chat turned or
/// written to its journal, within the pass's own floor (at least
/// [`Config::active_grace`]); one with sync work kept; one of a chat with
/// a process or turn running, of a thread followed, draining a slot, or
/// not settled with the hub, or of a warm consult session; one open in the
/// engine and pinned there. Each is looked at again and dropped under the
/// [`gate`].
fn prune_docs(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    let docs = match host.doc_sizes() {
        Ok(docs) => docs,
        Err(err) => {
            tracing::warn!(error = %err, "the engine's docs could not be listed: none is taken");
            swept.errors += 1;
            return;
        }
    };
    let chats = match host.store().doc_retention_chats() {
        Ok(chats) => chats,
        Err(err) => {
            tracing::warn!(error = %err, "the threads' chats could not be read: no doc is taken");
            swept.errors += 1;
            return;
        }
    };
    let mut trees: BTreeMap<String, DocTree> = BTreeMap::new();
    for (id, bytes) in docs {
        if crate::engine::is_system_doc(&id) {
            continue;
        }
        match id.split_once(SUBAGENT_DOC_SEPARATOR) {
            Some((root, _)) => trees.entry(root.to_owned()).or_default().subs.push((id, bytes)),
            None => trees.entry(id).or_default().own = Some(bytes),
        }
    }
    // A doc of no chat here whose id is no chat's: something else's.
    trees.retain(|root, _| !crate::engine::is_system_doc(root) && (chats.contains_key(root) || canonical_uuid(root)));
    let total: u64 = trees.values().map(DocTree::bytes).sum();
    let limit = config.doc_reap_limit;
    fn full(swept: &Swept, limit: usize) -> bool {
        limit > 0 && swept.docs_pruned >= limit
    }
    fn took(swept: &mut Swept, docs: usize, bytes: u64) {
        swept.docs_pruned += docs;
        swept.docs_bytes += bytes;
    }
    let quiet = |state: Option<&DocChatState>| state.is_none_or(|state| !state.live && !state.draining);

    // 1: sub-agents' docs, one at a time.
    for (root, tree) in trees.iter_mut() {
        let state = chats.get(root);
        if !quiet(state) {
            continue;
        }
        let mut kept = Vec::new();
        for (sub, bytes) in std::mem::take(&mut tree.subs) {
            if !full(swept, limit) && prune_doc(host, config.active_grace, now, mode, &sub, &[sub.as_str()], false, root, state) {
                took(swept, 1, bytes);
            } else {
                kept.push((sub, bytes));
            }
        }
        tree.subs = kept;
    }
    trees.retain(|_, tree| tree.docs() > 0);

    // 2 and 3: whole chats, of no thread here (not a warm consult
    // session's) or past their keep.
    let due: Vec<String> = trees
        .keys()
        .filter(|root| match chats.get(*root) {
            None => !host.is_warm_chat(root),
            Some(state) if state.live || state.draining => false,
            Some(state) => match state.archived_at {
                Some(at) => millis_age(now, at) >= config.doc_archived_keep,
                None => millis_age(now, state.last_active_at) >= config.doc_open_keep,
            },
        })
        .cloned()
        .collect();
    for root in due {
        if full(swept, limit) {
            break;
        }
        let state = chats.get(&root);
        // An open thread's doc is kept until idle for its whole keep.
        let fresh = match state {
            Some(state) if state.archived_at.is_none() => config.doc_open_keep,
            _ => config.active_grace,
        };
        let Some(tree) = trees.get(&root) else { continue };
        if prune_doc(host, fresh, now, mode, &root, &tree.members(&root), true, &root, state) {
            took(swept, tree.docs(), tree.bytes());
            trees.remove(&root);
        }
    }

    // 4: past the cap, archived threads' first, then open ones' idle past
    // the floor; the longest idle first in each.
    if config.doc_max_bytes == 0 {
        return;
    }
    let mut left = total.saturating_sub(swept.docs_bytes);
    if left <= config.doc_max_bytes {
        return;
    }
    let open_floor = OPEN_DOC_CAP_FLOOR.max(config.active_grace);
    let mut oldest: Vec<(bool, i64, String)> = trees
        .keys()
        .filter_map(|root| {
            let state = chats.get(root).filter(|state| quiet(Some(*state)))?;
            let open = state.archived_at.is_none();
            (!open || millis_age(now, state.last_active_at) >= open_floor).then(|| (open, state.last_active_at, root.clone()))
        })
        .collect();
    oldest.sort_unstable();
    for (open, _, root) in oldest {
        if left <= config.doc_max_bytes || full(swept, limit) {
            break;
        }
        let Some(tree) = trees.get(&root) else { continue };
        let fresh = if open { open_floor } else { config.active_grace };
        if prune_doc(host, fresh, now, mode, &root, &tree.members(&root), true, &root, chats.get(&root)) {
            took(swept, tree.docs(), tree.bytes());
            left = left.saturating_sub(tree.bytes());
            trees.remove(&root);
        }
    }
    if left > config.doc_max_bytes {
        tracing::info!(left_bytes = left, max_bytes = config.doc_max_bytes, "the engine's chat docs stay past their cap: what is left is in use, recent or of threads followed");
    }
}

/// Drop `doc` (with `include_subagents`, its sub-agents' docs too) if
/// nothing of it is newer than `fresh`: every one of `members` saved, the
/// last turn of its threads (`state`), and the last write to the journal
/// of `chat` (the chat it is of, its root's for a sub-agent's doc; written
/// at every event, where a doc saved by deltas keeps its older save time).
/// It must have no sync work kept and, looked at again under the [`gate`],
/// nothing of `chat` may run: every thread it is of, when it has one, is
/// still here, settled, draining no slot and with no turn newer than
/// `fresh` (read again: one may have started since the sweep's scan); when
/// it has none, still no thread or slot runs in it and no warm consult
/// session keeps it. Nothing of `chat` may be owed ([`Store::chat_is_owed`]):
/// its doc goes with that, or after. The engine drops it only if no handle
/// of it is pinned. Of a chat that is or was a thread's here, the files the
/// doc alone names are kept first ([`Store::remember_untagged_media`]), for
/// the thread's purge or removal: it stays when they cannot be.
#[allow(clippy::too_many_arguments)]
fn prune_doc(host: &impl Host, fresh: Duration, now: SystemTime, mode: SweepMode, doc: &str, members: &[&str], include_subagents: bool, chat: &str, state: Option<&DocChatState>) -> bool {
    if state.is_some_and(|state| millis_age(now, state.last_active_at) < fresh) {
        return false;
    }
    for member in members {
        if host.doc_saved_at(member).is_some_and(|at| millis_age(now, at) < fresh) {
            return false;
        }
    }
    if let Some(dir) = host.journals()
        && let Ok(meta) = dir.join(format!("{chat}.jsonl")).symlink_metadata()
        && meta.modified().is_ok_and(|at| age(now, at) < fresh)
    {
        return false;
    }
    if host.doc_pending_sync(doc, include_subagents) {
        return false;
    }
    let _gate = gate();
    if host.busy(chat) || host.busy(doc) || host.store().chat_is_owed(chat).unwrap_or(true) {
        return false;
    }
    match state {
        Some(state) => {
            for thread in &state.threads {
                let Ok(Some(row)) = host.store().thread(thread) else { return false };
                if !settled(host, &row) {
                    return false;
                }
                // Its last turn read again: a turn's `reopen` notes it under
                // the gate before the engine (or `settled`) sees the turn.
                if !host.store().last_active_at(thread).is_ok_and(|at| at.is_some_and(|at| millis_age(now, at) >= fresh)) {
                    return false;
                }
                if !host.store().draining_slots(thread).is_ok_and(|slots| slots.is_empty()) {
                    return false;
                }
            }
        }
        None => {
            if !matches!(host.store().has_thread_or_slot_chat(chat), Ok(false)) || host.is_warm_chat(chat) {
                return false;
            }
        }
    }
    // Would go: the engine's own last look (nothing of it pinned) is not
    // asked.
    if !mode.apply() {
        return true;
    }
    let owned = match state {
        Some(_) => true,
        None => match host.store().names_chat(chat) {
            Ok(owned) => owned,
            Err(err) => {
                tracing::warn!(%chat, %doc, error = %err, "whether a chat was a thread's could not be read: its doc is left for now");
                return false;
            }
        },
    };
    if owned && let Err(err) = host.store().remember_untagged_media(chat, &host.doc_untagged_media(doc)) {
        tracing::warn!(%chat, %doc, error = %err, "the files a doc alone names could not be kept: the doc is left for now");
        return false;
    }
    host.purge_chat_doc_if_idle(doc, include_subagents)
}

fn age(now: SystemTime, at: SystemTime) -> Duration {
    // One in the future is as young as can be.
    now.duration_since(at).unwrap_or_default()
}

fn millis_age(now: SystemTime, at_ms: i64) -> Duration {
    let now_ms = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    Duration::from_millis(now_ms.saturating_sub(at_ms).max(0) as u64)
}

/// Nothing of the thread is under way or waiting for the hub. Asked under
/// the [`gate`]. A store that cannot say keeps the thread.
fn settled(host: &impl Host, row: &ThreadRow) -> bool {
    !host.followed(&row.thread) && !host.busy(&row.chat) && !host.store().has_unacked_or_open(&row.thread).unwrap_or(true)
}

// --- journals ----------------------------------------------------------------

/// The files the engine keeps per chat in its journals' folder.
const JOURNAL_EXTS: [&str; 4] = ["jsonl", "resume", "shutdown", "stopped"];

fn sweep_journals(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    let Some(dir) = host.journals() else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    // Each chat's files, newest time and size together.
    let mut chats: BTreeMap<String, (SystemTime, u64)> = BTreeMap::new();
    for entry in entries.flatten() {
        let Ok(meta) = entry.path().symlink_metadata() else { continue };
        if !meta.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((chat, ext)) = name.rsplit_once('.') else { continue };
        if !JOURNAL_EXTS.contains(&ext) || !plain_id(chat) {
            continue;
        }
        let modified = meta.modified().unwrap_or(now);
        let held = chats.entry(chat.to_owned()).or_insert((SystemTime::UNIX_EPOCH, 0));
        held.0 = held.0.max(modified);
        held.1 += meta.len();
    }
    for (chat, (newest, bytes)) in chats {
        let idle = age(now, newest);
        if idle < config.active_grace {
            continue;
        }
        let row = match host.store().thread_of_chat(&chat) {
            Ok(row) => row,
            Err(err) => {
                tracing::warn!(%chat, error = %err, "a journal's thread could not be read: kept");
                swept.errors += 1;
                continue;
            }
        };
        if let Some(row) = &row {
            // Archived: its own keep. Open: never sooner than the floor the
            // engine's retiring of failing sessions needs.
            let archived = host.store().archived_at(&row.thread).ok().flatten().is_some();
            let keep = if archived { config.journal_keep } else { config.journal_keep.max(OPEN_JOURNAL_FLOOR) };
            if idle < keep {
                continue;
            }
        }
        {
            let _gate = gate();
            match &row {
                // No thread here has it: nothing will read it again.
                None => {
                    if host.busy(&chat) {
                        continue;
                    }
                    if !mode.apply() {
                        swept.journals += 1;
                        swept.bytes += bytes;
                        continue;
                    }
                    host.discard_journal(&chat);
                }
                Some(row) => {
                    // Looked at again under the gate: no follower starts now.
                    let Ok(Some(now_row)) = host.store().thread(&row.thread) else { continue };
                    if !settled(host, &now_row) {
                        continue;
                    }
                    // Every event of it is in the list: none past what the
                    // list read (one that cannot be told is kept).
                    let read = serde_json::from_str::<crate::entries::MergeState>(&now_row.merge).map(|state| state.journal).ok();
                    match (read, host.journal_tail(&chat)) {
                        (Some(read), Some(tail)) if tail.is_none_or(|tail| tail <= read) => {}
                        _ => continue,
                    }
                    if !mode.apply() {
                        swept.journals += 1;
                        swept.bytes += bytes;
                        continue;
                    }
                    // The removal is marked in the list first, then done, then
                    // the list told to read the next journal from its start
                    // in a new era: should the node stop between, the
                    // follower finds the mark and does the same
                    // (`crate::threads::follow`). A journal shorter than
                    // its list with no mark is one a crash cut, never read
                    // again from its start.
                    match host.store().begin_journal_restart(&row.thread) {
                        Ok(true) => {}
                        Ok(false) => continue,
                        Err(err) => {
                            tracing::warn!(thread = %row.thread, error = %err, "a thread's list could not be marked: its journal is kept");
                            swept.errors += 1;
                            continue;
                        }
                    }
                    host.discard_journal(&chat);
                    if dir.join(format!("{chat}.jsonl")).symlink_metadata().is_ok() {
                        tracing::warn!(%chat, "a thread's journal could not be removed: its list is left as it was");
                        if let Err(err) = host.store().cancel_journal_restart(&row.thread) {
                            tracing::warn!(thread = %row.thread, error = %err, "a journal removal that did not happen could not be unmarked: its follower will");
                        }
                        swept.errors += 1;
                        continue;
                    }
                    match host.store().restart_journal(&row.thread) {
                        Ok(true) => {}
                        Ok(false) => tracing::warn!(thread = %row.thread, "a thread's journal was removed and its list could not be told: its follower will"),
                        Err(err) => tracing::warn!(thread = %row.thread, error = %err, "a thread's journal was removed and its list could not be told: its follower will"),
                    }
                }
            }
        }
        if JOURNAL_EXTS.iter().all(|ext| dir.join(format!("{chat}.{ext}")).symlink_metadata().is_err()) {
            swept.journals += 1;
            swept.bytes += bytes;
        } else {
            swept.errors += 1;
        }
    }
}

/// An id the engine names a file by: letters, digits, `-` and `_`.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

// --- harnesses' stores -------------------------------------------------------

/// Where a harness keeps its sessions in its home, and how a session's
/// files are found there.
#[derive(Clone, Copy, Debug)]
pub struct SessionStore {
    /// The harness, as sessions are noted under it (`harness_id`).
    pub harness: &'static str,
    /// The folders, under `homes/`, holding a session's files directly as
    /// `<session>.*` or `<session>/`.
    pub flat: &'static [&'static str],
    /// The folder, under `homes/`, holding one folder per project, each
    /// holding `<session>.jsonl` and `<session>/`.
    pub by_project: Option<&'static str>,
    /// The folders, under `homes/`, holding each session's transcript as
    /// one file named for it at its end (`<anything>_<session>.jsonl`,
    /// `<anything>-<session>.jsonl`, or `<session>.jsonl`), some folders
    /// down ([`Suffixed`]).
    pub suffixed: &'static [Suffixed],
}

/// A folder of a harness's store whose sessions are each one file named
/// for the session at its end ([`suffixed_session`]), `depth` folders
/// below it (none of them a link): Pi's `sessions/<project>/<time>_<session>.jsonl`,
/// Codex's `sessions/<year>/<month>/<day>/rollout-<time>-<session>.jsonl`
/// and `archived_sessions/rollout-<time>-<session>.jsonl`.
#[derive(Clone, Copy, Debug)]
pub struct Suffixed {
    /// Under `homes/`.
    pub dir: &'static str,
    /// The folders between it and a session's file.
    pub depth: usize,
    /// The folder just above a session's file is its project's: sessions
    /// are told apart by it too, and it is removed once a session leaves it
    /// empty. Otherwise (Codex's folders of days) it is left as it is.
    pub by_project: bool,
}

/// The harnesses whose stores the node keeps bounded.
pub const STORES: [SessionStore; 5] = [
    SessionStore {
        harness: "antigravity",
        flat: &[
            "antigravity/.gemini/antigravity-acp/conversations",
            "antigravity/.gemini/antigravity-acp/brain",
            "antigravity/.gemini/antigravity-cli/conversations",
            // The CLI's per-conversation folder: its transcripts, artifacts
            // and the images a prompt carried (`.user_uploaded/`), since
            // 1.5.32 the only copy of them.
            "antigravity/.gemini/antigravity-cli/brain",
            // Its note of each conversation (`<id>.pbtxt`, the title the
            // CLI gave it): goes with the conversation.
            "antigravity/.gemini/antigravity-cli/annotations",
        ],
        by_project: None,
        suffixed: &[],
    },
    SessionStore { harness: "claude-code", flat: &[], by_project: Some("claude-code/.claude/projects"), suffixed: &[] },
    // `harnesses/pi.json`: `sessions/*/*_{id}.jsonl` in its agent folder.
    SessionStore { harness: "pi", flat: &[], by_project: None, suffixed: &[Suffixed { dir: "pi/agent/sessions", depth: 1, by_project: true }] },
    // `harnesses/codex.json`: `sessions/*/*/*/rollout-<time>-{id}.jsonl`,
    // and the same files once Codex archives them. Every mode's home links
    // these of its shared home (`crate::settings`' `CODEX_SHARED`), so the
    // shared home's alone are walked.
    SessionStore {
        harness: "codex",
        flat: &[],
        by_project: None,
        suffixed: &[Suffixed { dir: "codex/sessions", depth: 3, by_project: false }, Suffixed { dir: "codex/archived_sessions", depth: 0, by_project: false }],
    },
    SessionStore {
        harness: "codex-security",
        flat: &[],
        by_project: None,
        suffixed: &[Suffixed { dir: "codex-security/sessions", depth: 3, by_project: false }, Suffixed { dir: "codex-security/archived_sessions", depth: 0, by_project: false }],
    },
];

/// The session a file of a [`Suffixed`] store is named for: the UUID at
/// the end of its name before `.jsonl`, after `_` or `-` (or the whole
/// name). None for any other name.
fn suffixed_session(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".jsonl")?;
    let at = stem.len().checked_sub(36)?;
    let session = stem.get(at..)?;
    if !session_id(session) {
        return None;
    }
    match stem[..at].chars().next_back() {
        None | Some('_' | '-') => Some(session),
        Some(_) => None,
    }
}

/// Every session's file in a [`Suffixed`] folder under the node's folder
/// `data`, as `(project, session, file)`: only files (never a link), in
/// folders none of which is a link, exactly `depth` below it.
fn suffixed_files(data: &Path, suffixed: &Suffixed) -> Vec<(Option<PathBuf>, String, PathBuf)> {
    let mut found = Vec::new();
    let Some(root) = real_dir(data, &format!("{}/{}", crate::harness_tools::HOMES, suffixed.dir)) else { return found };
    let mut stack = vec![(root, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else { continue };
            if depth < suffixed.depth {
                if meta.is_dir() {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(session) = suffixed_session(&name) {
                let project = (suffixed.by_project && suffixed.depth > 0).then(|| dir.clone());
                found.push((project, session.to_owned(), path));
            }
        }
    }
    found
}

/// One session's files in a harness's store, taken together or not at all.
#[derive(Clone, Debug)]
struct Unit {
    session: String,
    paths: Vec<PathBuf>,
    bytes: u64,
    newest: SystemTime,
    /// A file in it has another name (a placed copy is a hard link).
    linked: bool,
    /// The project's folder it is in, in a store kept by project: removed
    /// too once the session leaves it empty.
    project: Option<PathBuf>,
}

/// A session id a harness names files by: a UUID.
fn session_id(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, &b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

/// The folder `rel` under `base` (each part `/`-separated), only when every
/// part of the way below `base` is a folder and none is a link: nothing is
/// reached out of the node's folder through one.
pub(crate) fn real_dir(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut at = base.to_path_buf();
    // The node's folder itself may be a link to where it is kept.
    if !at.metadata().ok()?.is_dir() {
        return None;
    }
    for part in rel.split('/').filter(|part| !part.is_empty()) {
        if part == "." || part == ".." {
            return None;
        }
        at.push(part);
        let meta = at.symlink_metadata().ok()?;
        if !meta.is_dir() {
            return None;
        }
    }
    Some(at)
}

/// The session of a file or folder's name in a flat store: the name before
/// its first `.`.
fn session_of(name: &str) -> Option<&str> {
    let session = name.split('.').next()?;
    session_id(session).then_some(session)
}

/// Every session's files in `store` under the node's folder `data`, by
/// session (and project). A store reached through a link (its harness's
/// home, or `homes/` itself, moved elsewhere) is not looked in.
fn units(data: &Path, store: &SessionStore) -> Vec<Unit> {
    let homes = crate::harness_tools::HOMES;
    let mut found: BTreeMap<(String, String), (Option<PathBuf>, Vec<PathBuf>)> = BTreeMap::new();
    for rel in store.flat {
        let Some(dir) = real_dir(data, &format!("{homes}/{rel}")) else { continue };
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(session) = session_of(&name) {
                found.entry((String::new(), session.to_owned())).or_default().1.push(entry.path());
            }
        }
    }
    if let Some(rel) = store.by_project
        && let Some(projects) = real_dir(data, &format!("{homes}/{rel}"))
        && let Ok(entries) = std::fs::read_dir(&projects)
    {
        for project in entries.flatten() {
            if !project.path().symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                continue;
            }
            let Ok(inside) = std::fs::read_dir(project.path()) else { continue };
            let key = project.file_name().to_string_lossy().into_owned();
            for entry in inside.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let session = name.strip_suffix(".jsonl").unwrap_or(&name);
                if session_id(session) {
                    let unit = found.entry((key.clone(), session.to_owned())).or_default();
                    unit.0 = Some(project.path());
                    unit.1.push(entry.path());
                }
            }
        }
    }
    for suffixed in store.suffixed {
        for (project, session, path) in suffixed_files(data, suffixed) {
            let key = project.as_ref().map(|project| project.to_string_lossy().into_owned()).unwrap_or_default();
            let unit = found.entry((key, session)).or_default();
            unit.0 = project;
            unit.1.push(path);
        }
    }
    found.into_iter().map(|((_, session), (project, paths))| measure_unit(session, project, paths)).collect()
}

fn measure_unit(session: String, project: Option<PathBuf>, paths: Vec<PathBuf>) -> Unit {
    let mut unit = Unit { session, paths: Vec::new(), bytes: 0, newest: SystemTime::UNIX_EPOCH, linked: false, project };
    for path in paths {
        let measured = measure_session(&path);
        unit.bytes += measured.bytes;
        unit.newest = unit.newest.max(measured.newest);
        unit.linked |= measured.linked;
        unit.paths.push(path);
    }
    unit
}

/// What a walk of a file or folder found, links never followed.
#[derive(Debug)]
struct Measured {
    bytes: u64,
    newest: SystemTime,
    /// A file in it has another name elsewhere (a hard link), or may have.
    /// Looked for by [`measure_session`] alone: on Windows each file is
    /// opened to tell.
    linked: bool,
    /// A git repository is in it, at any depth: an entry named `.git` (a
    /// folder, a worktree's file or a link) or a folder named `*.git` (a
    /// bare clone); or a folder that cannot be read, which may hold one. With
    /// [`measure_dir`] stopping at one, the rest is not measured.
    git: bool,
}

fn measure(path: &Path) -> Measured {
    measure_walk(path, false, false)
}

/// [`measure`] for a session's file or folder, which says too whether a
/// file in it has another name elsewhere ([`Measured::linked`]).
fn measure_session(path: &Path) -> Measured {
    measure_walk(path, false, true)
}

/// [`measure`] for a thread's folder, which is kept whole when a
/// repository is found in it: the walk stops there.
fn measure_dir(path: &Path) -> Measured {
    measure_walk(path, true, false)
}

fn measure_walk(path: &Path, stop_at_git: bool, links: bool) -> Measured {
    let mut measured = Measured { bytes: 0, newest: SystemTime::UNIX_EPOCH, linked: false, git: false };
    let mut stack = vec![(path.to_path_buf(), 0usize, false)];
    while let Some((at, depth, in_overlay)) = stack.pop() {
        let in_overlay = in_overlay || (depth == 1 && at.file_name().is_some_and(|name| name == crate::harness_tools::HUB_OVERLAYS));
        let Ok(meta) = at.symlink_metadata() else { continue };
        if depth > 0 {
            let name = at.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            if name == ".git" || (meta.is_dir() && name.ends_with(".git")) {
                measured.git = true;
                if stop_at_git {
                    return measured;
                }
            }
        }
        // One that cannot say when it changed is taken as changed now.
        if !(in_overlay && nodes_own_time(&at, &meta)) {
            measured.newest = measured.newest.max(meta.modified().unwrap_or_else(|_| SystemTime::now()));
        }
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            // One that cannot be read may hold a repository: never taken for
            // empty.
            let listed = std::fs::read_dir(&at).and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>());
            match listed {
                Ok(entries) => stack.extend(entries.iter().map(|entry| (entry.path(), depth + 1, in_overlay))),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    measured.git = true;
                    if stop_at_git {
                        return measured;
                    }
                }
            }
        } else {
            measured.bytes += meta.len();
            if links && !measured.linked && hard_linked(&at, &meta) {
                measured.linked = true;
            }
        }
    }
    measured
}

/// What a walk of a thread's worktree found, links never followed.
#[derive(Debug)]
struct TreeMeasured {
    bytes: u64,
    newest: SystemTime,
    /// A repository is in it besides its own `.git` file: an entry named
    /// `.git` below it (ignored by git or not), a folder named `*.git`, or a
    /// folder holding `HEAD`, `objects/` and `refs/` (a bare clone by any
    /// name). Such a worktree is never taken: git's removal would take that
    /// repository with it. The walk stops there.
    nested_git: bool,
    /// A folder in it the node cannot read, or cannot remove what is in:
    /// git's removal would stop part way, its record of the worktree gone
    /// and the rest left behind. Never taken. The walk stops there.
    unremovable: bool,
}

/// [`measure`] for a thread's worktree at `tree`: its own `.git` file (the
/// one entry named so at its top) is its own.
fn measure_worktree(tree: &Path) -> TreeMeasured {
    let mut measured = TreeMeasured { bytes: 0, newest: SystemTime::UNIX_EPOCH, nested_git: false, unremovable: false };
    let mut stack = vec![(tree.to_path_buf(), 0usize)];
    while let Some((at, depth)) = stack.pop() {
        let Ok(meta) = at.symlink_metadata() else { continue };
        if depth > 0 {
            let name = at.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            let own = depth == 1 && name == ".git" && meta.is_file();
            let bare = meta.is_dir() && at.join("HEAD").is_file() && at.join("objects").is_dir() && at.join("refs").is_dir();
            if !own && (name == ".git" || (meta.is_dir() && name.ends_with(".git")) || bare) {
                measured.nested_git = true;
                return measured;
            }
        }
        measured.newest = measured.newest.max(meta.modified().unwrap_or_else(|_| SystemTime::now()));
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let entries = match std::fs::read_dir(&at) {
                Ok(entries) if writable(&at) => entries,
                _ => {
                    measured.unremovable = true;
                    return measured;
                }
            };
            for entry in entries.flatten() {
                stack.push((entry.path(), depth + 1));
            }
        } else {
            measured.bytes += meta.len();
        }
    }
    measured
}

/// Whether what is in the folder can be removed by the node: it may write
/// to it and go through it.
#[cfg(unix)]
fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // SAFETY: `access` reads the nul-ended path it is given and touches no other memory.
    unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

#[cfg(not(unix))]
fn writable(_: &Path) -> bool {
    true
}

/// Whether what `at` in a harness's home of a thread's own says of when it
/// was written is the node's or the shared home's, never the thread's: on
/// Windows a sign-in or settings are hard links there, with the shared
/// file's own time, and each renewal of one writes the node's notes of them
/// anew, and so the folder they are in. Else a home nobody uses would never
/// look unused.
fn nodes_own_time(at: &Path, meta: &std::fs::Metadata) -> bool {
    if meta.is_dir() {
        return at.join(crate::settings::LINK_NOTES).symlink_metadata().is_ok();
    }
    at.file_name().is_some_and(|name| name == crate::settings::LINK_NOTES) || (meta.is_file() && names_of(at, meta).is_ok_and(|names| names > 1))
}

/// [`measure_at`] of a harness's home apart: its bytes, and the newest time
/// that is the thread's ([`nodes_own_time`]). None as there.
fn measure_overlay_at(dir: &crate::harness_tools::at::Dir, depth: usize) -> Option<(u64, SystemTime)> {
    use crate::harness_tools::at;
    let noted = std::ffi::OsStr::new(crate::settings::LINK_NOTES);
    let own = if at::stat(dir, noted).is_ok() { None } else { at::fstat(dir).ok().and_then(|now| now.modified) };
    let mut found = (0u64, own.unwrap_or(SystemTime::UNIX_EPOCH));
    for name in at::names(dir).ok()? {
        let Ok(now) = at::stat(dir, &name) else { continue };
        match now.kind {
            at::Kind::File => {
                found.0 += now.len;
                if name != noted && now.links < 2 {
                    found.1 = found.1.max(now.modified.unwrap_or(SystemTime::UNIX_EPOCH));
                }
            }
            at::Kind::Dir if depth > 0 => {
                if let Ok(inner) = at::open_dir(dir, &name) {
                    let (bytes, newest) = measure_overlay_at(&inner, depth - 1)?;
                    found = (found.0 + bytes, found.1.max(newest));
                }
            }
            _ => {}
        }
    }
    Some(found)
}

/// How many names the file at `at` has (its hard links), `meta` being its own.
#[cfg(unix)]
fn names_of(_: &Path, meta: &std::fs::Metadata) -> std::io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(meta.nlink())
}

#[cfg(not(unix))]
fn names_of(at: &Path, _: &std::fs::Metadata) -> std::io::Result<u64> {
    pill_platform::sealed_root::FileIdentity::links_at(at)
}

/// Whether the file at `at` has another name elsewhere. One that cannot be
/// told is taken to have, so it is kept; one that is gone has none. Gone is
/// asked twice: Windows says it too of a path too long for the call that
/// counts names.
fn hard_linked(at: &Path, meta: &std::fs::Metadata) -> bool {
    let gone = |err: &std::io::Error| err.kind() == std::io::ErrorKind::NotFound;
    match names_of(at, meta) {
        Ok(names) => names > 1,
        Err(err) if gone(&err) && at.symlink_metadata().is_err_and(|err| gone(&err)) => false,
        Err(err) => {
            tracing::warn!(file = %at.display(), error = %err, "whether a file has another name could not be told: it is kept");
            true
        }
    }
}

/// Remove a file, a link or a folder (links in it removed as links), however deep
/// an agent or a guest made it.
fn remove_path(path: &Path) -> std::io::Result<()> {
    pill_platform::sealed_root::at::remove_tree(path)
}

fn remove_unit(unit: &Unit, swept: &mut Swept) -> bool {
    let mut ok = true;
    for path in &unit.paths {
        if let Err(err) = remove_path(path) {
            tracing::warn!(path = %path.display(), error = %err, "a harness's session could not be removed");
            ok = false;
        }
    }
    // A project's folder left empty goes too (`remove_dir` takes only an
    // empty one).
    if let Some(project) = &unit.project {
        let _ = std::fs::remove_dir(project);
    }
    if ok {
        swept.sessions += 1;
        swept.bytes += unit.bytes;
    } else {
        swept.errors += 1;
    }
    ok
}

fn is_placed(unit: &Unit, placed: &HashSet<PathBuf>) -> bool {
    placed.iter().any(|place| unit.paths.iter().any(|path| place.starts_with(path)))
}

/// Every session a thread here would resume: the engine's resume mark for
/// each thread, and each thread's last session of each harness it ran (one
/// it would resume on going back to that harness, by a mark of the engine's
/// the node cannot read). Session ids are a harness's UUIDs. A thread
/// archived past [`Config::archived_session_keep`], and not followed,
/// keeps none; nor does an open thread with no turn for
/// [`Config::open_session_keep`] that is settled (not followed, nothing
/// running in its chat, nothing waiting for the hub), drains no slot and is
/// kept by no warm consult session. A session another thread would resume
/// is still kept by that one.
#[cfg(all(test, unix))]
fn resumable(host: &impl Host, config: &Config, now: SystemTime) -> anyhow::Result<HashSet<String>> {
    Ok(resumable_released(host, config, now)?.0)
}

/// The sessions no longer kept only because every open thread that would
/// resume them has been idle for [`Config::open_session_keep`], with those
/// threads: each is looked at again under the [`gate`] just before such a
/// session goes ([`hold_released`]), as a turn may have started on one
/// since the sweep read them.
type Released = HashMap<String, Vec<ThreadId>>;

/// [`resumable`], with the sessions it lets go of only for their open
/// threads' idleness ([`Released`]).
fn resumable_released(host: &impl Host, config: &Config, now: SystemTime) -> anyhow::Result<(HashSet<String>, Released)> {
    let store = host.store();
    let now_ms = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let before = |keep: Duration| now_ms.saturating_sub(i64::try_from(keep.as_millis()).unwrap_or(i64::MAX));
    let mut gone_by: HashSet<ThreadId> = store.archived_before(before(config.archived_session_keep))?.into_iter().filter(|thread| !host.followed(thread)).collect();
    let mut idle_open: HashSet<ThreadId> = HashSet::new();
    if !config.open_session_keep.is_zero() {
        for thread in store.open_idle_before(before(config.open_session_keep))? {
            if host.followed(&thread) {
                continue;
            }
            let Ok(Some(row)) = store.thread(&thread) else { continue };
            if !settled(host, &row) || host.is_warm_chat(&row.chat) || !store.draining_slots(&thread).is_ok_and(|slots| slots.is_empty()) {
                continue;
            }
            idle_open.insert(thread.clone());
            gone_by.insert(thread);
        }
    }
    let current = store.current_sessions_by_thread()?;
    let mut kept: HashSet<String> = current.iter().filter(|(thread, ..)| !gone_by.contains(thread)).map(|(_, _, session)| session.clone()).collect();
    let mut idle_resumes: Vec<(ThreadId, String)> = Vec::new();
    for (thread, chat) in store.thread_chats()? {
        if !gone_by.contains(&thread) {
            kept.extend(host.resume_session(&chat));
        } else if idle_open.contains(&thread)
            && let Some(session) = host.resume_session(&chat)
        {
            idle_resumes.push((thread, session));
        }
    }
    let mut released: Released = HashMap::new();
    let of_idle = current.into_iter().filter(|(thread, ..)| idle_open.contains(thread)).map(|(thread, _, session)| (thread, session));
    for (thread, session) in of_idle.chain(idle_resumes) {
        if !kept.contains(&session) {
            let threads = released.entry(session).or_default();
            if !threads.contains(&thread) {
                threads.push(thread);
            }
        }
    }
    Ok((kept, released))
}

/// A session [`Released`] for `threads` goes only while each of them is
/// still open and idle for [`Config::open_session_keep`]
/// ([`open_still_idle`]): looked at again under the [`gate`], which is
/// handed back held while the session is set aside (renamed, never walked:
/// [`take_released_unit`], [`set_aside_at`]), so a turn that starts on one
/// of them meanwhile either is seen here (and the session kept) or waits
/// for the rename and starts on a fresh session. The gate is never held
/// while what was set aside is removed. None: keep it.
fn hold_released(host: &impl Host, config: &Config, now: SystemTime, threads: &[ThreadId]) -> Option<MutexGuard<'static, ()>> {
    let held = gate();
    threads.iter().all(|thread| open_still_idle(host, thread, config.open_session_keep, now)).then_some(held)
}

/// Where sessions let go of under the [`gate`] are set aside before they
/// are removed, in the node's folder: emptied by every sweep
/// ([`empty_trash`]) of what an earlier one could not finish.
pub const SESSION_TRASH_DIR: &str = "trash";

/// Each name set aside in [`SESSION_TRASH_DIR`] apart from every other.
static TRASH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A new name in [`SESSION_TRASH_DIR`] for `name`: when it was set aside
/// first (as [`empty_trash`] reads it), then a number of its own.
fn trash_name(name: &std::ffi::OsStr) -> String {
    let seq = TRASH_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{seq}-{}", now_ms(), name.to_string_lossy())
}

/// The node's [`SESSION_TRASH_DIR`], made when missing: a real folder in
/// the node's folder, never through a link (one there, or a file, is
/// refused and nothing is set aside).
fn session_trash(data: &Path) -> std::io::Result<PathBuf> {
    let trash = data.join(SESSION_TRASH_DIR);
    match trash.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(trash),
        Ok(_) => Err(std::io::Error::other(format!("{} is not a folder of the node's own (a link or a file)", trash.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => match std::fs::create_dir(&trash) {
            Ok(()) => Ok(trash),
            // Made meanwhile: looked at again, never followed.
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && trash.symlink_metadata().is_ok_and(|meta| meta.is_dir()) => Ok(trash),
            Err(err) => Err(err),
        },
        Err(err) => Err(err),
    }
}

/// `from` renamed to `to`, as [`set_aside_paths`] does it outside a test.
fn rename_path(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// What [`set_aside_paths`] did with a session's paths.
#[derive(Debug, Default, PartialEq, Eq)]
struct SetAside {
    /// Each path renamed into the trash: where it was, where it is.
    moved: Vec<(PathBuf, PathBuf)>,
    /// Paths on another disk than the trash, removed where they were.
    removed_in_place: usize,
}

/// `paths` renamed into `trash` by `rename` (whole or not at all: on a
/// failure, what was moved is put back and the error given). A path on
/// another disk than the trash (`CrossesDevices`) cannot be renamed there:
/// it is removed where it is, as before the trash, under the caller's
/// [`gate`]. Paths already gone are passed over.
fn set_aside_paths(paths: &[PathBuf], trash: &Path, mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<SetAside> {
    let mut done = SetAside::default();
    for path in paths {
        if path.symlink_metadata().is_err() {
            continue;
        }
        let aside = trash.join(trash_name(path.file_name().unwrap_or_default()));
        match rename(path, &aside) {
            Ok(()) => done.moved.push((path.clone(), aside)),
            Err(err) if err.kind() == std::io::ErrorKind::CrossesDevices => {
                remove_path(path)?;
                done.removed_in_place += 1;
            }
            Err(err) => {
                // Whole or not at all: what was moved goes back while the
                // gate is still held.
                for (from, to) in done.moved.iter().rev() {
                    let _ = std::fs::rename(to, from);
                }
                return Err(err);
            }
        }
    }
    Ok(done)
}

/// A harness's session [`Released`] for `threads` ([`hold_released`]): its
/// files and folders renamed into [`SESSION_TRASH_DIR`] while the [`gate`]
/// is held ([`set_aside_paths`]: all of them, or, should one fail, none),
/// then removed with the gate let go. None: kept, a thread is no longer
/// idle. `Some(false)`: it could not be set aside or not all removed
/// (tried again next sweep).
fn take_released_unit(host: &impl Host, config: &Config, now: SystemTime, threads: &[ThreadId], unit: &Unit, swept: &mut Swept) -> Option<bool> {
    let set_aside = {
        let _held = hold_released(host, config, now, threads)?;
        session_trash(host.data()).and_then(|trash| set_aside_paths(&unit.paths, &trash, rename_path))
    };
    let set_aside = match set_aside {
        Ok(set_aside) => set_aside,
        Err(err) => {
            tracing::warn!(session = %unit.session, error = %err, "a harness's session could not be set aside: kept for the next sweep");
            swept.errors += 1;
            return Some(false);
        }
    };
    let mut ok = true;
    for (_, aside) in &set_aside.moved {
        if let Err(err) = remove_path(aside) {
            tracing::warn!(path = %aside.display(), error = %err, "a harness's session was set aside but not all removed: the next sweep tries again");
            ok = false;
        }
    }
    if let Some(project) = &unit.project {
        let _ = std::fs::remove_dir(project);
    }
    if ok {
        swept.sessions += 1;
        swept.bytes += unit.bytes;
    } else {
        swept.errors += 1;
    }
    Some(ok)
}

/// One of a thread's own Antigravity sessions ([`sweep_overlay_brains`]),
/// in `brains` held open: renamed aside in the same folder (a name no
/// session has, [`TRASH_PREFIX`]) while the [`gate`] is held, then removed
/// with it let go. None: kept, a thread is no longer idle.
fn set_aside_at(host: &impl Host, config: &Config, now: SystemTime, threads: &[ThreadId], brains: &crate::harness_tools::at::Dir, session: &std::ffi::OsStr) -> Option<std::io::Result<()>> {
    use crate::harness_tools::at;
    let aside = std::ffi::OsString::from(format!("{TRASH_PREFIX}{}", trash_name(session)));
    {
        let _held = hold_released(host, config, now, threads)?;
        if let Err(err) = at::rename(brains, session, &aside) {
            return Some(Err(err));
        }
    }
    Some(at::remove_all(brains, &aside, MEASURE_DEPTH + 1))
}

#[allow(clippy::too_many_arguments)]
fn sweep_store(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, store: &SessionStore, resumable: &HashSet<String>, released: &Released, swept: &mut Swept) {
    let units = units(host.data(), store);
    if units.is_empty() {
        return;
    }
    let mut total: u64 = units.iter().map(|unit| unit.bytes).sum();
    let held = total;
    let placed = host.placed();
    // Only sessions no thread here would resume: of no thread here, or
    // superseded by a later one of their thread's harness. What is kept is
    // counted by why, to say what holds a store past its cap.
    let mut over = OverCap { harness: store.harness, ..OverCap::default() };
    let mut losable: Vec<Unit> = Vec::new();
    for unit in units {
        if resumable.contains(&unit.session) {
            over.resumable_bytes += unit.bytes;
            over.resumable_sessions += 1;
        } else if unit.linked || is_placed(&unit, &placed) {
            over.placed_bytes += unit.bytes;
        } else if age(now, unit.newest) < config.active_grace {
            over.recent_bytes += unit.bytes;
        } else {
            losable.push(unit);
        }
    }
    losable.sort_by_key(|unit| unit.newest);
    let capped = config.harness_max_bytes > 0;
    let mut flushed = None;
    let mut left = losable.into_iter();
    while let Some(unit) = left.next() {
        let over_age = age(now, unit.newest) >= config.harness_keep;
        if !over_age && !(capped && total > config.harness_max_bytes) {
            // Oldest first: none after it is older, and the store fits.
            over.left_bytes += unit.bytes + left.by_ref().map(|unit| unit.bytes).sum::<u64>();
            break;
        }
        // Would go: nothing read, nothing removed.
        if !mode.apply() {
            if let Some(threads) = released.get(&unit.session)
                && hold_released(host, config, now, threads).is_none()
            {
                over.resumable_bytes += unit.bytes;
                over.resumable_sessions += 1;
                continue;
            }
            swept.sessions += 1;
            swept.bytes += unit.bytes;
            total = total.saturating_sub(unit.bytes);
            continue;
        }
        // What was used is read before any of its transcripts go.
        if !*flushed.get_or_insert_with(|| host.flush_usage(store.harness)) {
            tracing::warn!(harness = store.harness, "usage could not be read: none of the harness's sessions is taken this time");
            swept.errors += 1;
            over.left_bytes += unit.bytes + left.by_ref().map(|unit| unit.bytes).sum::<u64>();
            break;
        }
        // Changed since it was measured: kept.
        if unit.paths.iter().any(|path| path.symlink_metadata().ok().and_then(|meta| meta.modified().ok()).is_some_and(|at| age(now, at) < config.active_grace)) {
            over.recent_bytes += unit.bytes;
            continue;
        }
        // Let go of only for its open threads' idleness: still so, looked
        // at under the gate, and set aside while it is held; removed after.
        let removed = match released.get(&unit.session) {
            Some(threads) => match take_released_unit(host, config, now, threads, &unit, swept) {
                Some(removed) => removed,
                None => {
                    over.resumable_bytes += unit.bytes;
                    over.resumable_sessions += 1;
                    continue;
                }
            },
            None => remove_unit(&unit, swept),
        };
        if removed {
            total = total.saturating_sub(unit.bytes);
        } else {
            over.left_bytes += unit.bytes;
        }
    }
    // After the loop: a session let go of and then held back is pinned too.
    if !mode.apply() {
        swept.shares.push(StoreShare { harness: store.harness, pinned_bytes: over.resumable_bytes + over.placed_bytes, reclaimable_bytes: held - total });
    }
    if capped && total > config.harness_max_bytes {
        over.total_bytes = total;
        over.over_bytes = total - config.harness_max_bytes;
        swept.over_cap_bytes += over.over_bytes;
        swept.over_cap.push(over);
    }
}

/// The brains a thread's own Antigravity home keeps
/// ([`crate::harness_tools::overlay_brains`]) of sessions no thread here
/// would resume, untouched past the harness's keep: taken, as the shared
/// home's are ([`sweep_store`]). Never one of a session a thread would
/// resume, one written lately, or one whose files have other names. All of
/// it is walked and taken from the thread's folder held open, never by a
/// path that what runs in that folder could change on the way (a link in
/// it is never followed). The node's notes of the homes it made
/// ([`crate::harness_tools::OVERLAYS_MADE`]) of threads whose folder is
/// gone go too.
fn sweep_overlay_brains(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, resumable: &HashSet<String>, released: &Released, swept: &mut Swept) {
    use crate::harness_tools::at;
    let Some(threads) = real_dir(host.data(), THREADS_DIR) else { return };
    let Ok(held) = at::open_path(&threads) else { return };
    let Ok(names) = at::names(&held) else { return };
    let brains_at = crate::harness_tools::overlay_brains();
    let mut flushed = None;
    for name in &names {
        if name.to_string_lossy().starts_with(TRASH_PREFIX) {
            continue;
        }
        let Ok(thread) = at::open_dir(&held, name) else { continue };
        let Ok(brains) = at::open_under(&thread, &brains_at, false) else { continue };
        let Ok(sessions) = at::names(&brains) else { continue };
        for session in sessions {
            let id = session.to_string_lossy().into_owned();
            // One an earlier sweep set aside and could not finish removing.
            if id.starts_with(TRASH_PREFIX) {
                if mode.apply() && at::stat(&brains, &session).is_ok_and(|now| now.kind == at::Kind::Dir) {
                    let _ = at::remove_all(&brains, &session, MEASURE_DEPTH + 1);
                }
                continue;
            }
            if !session_id(&id) || resumable.contains(&id) || !at::stat(&brains, &session).is_ok_and(|now| now.kind == at::Kind::Dir) {
                continue;
            }
            let Ok(inside) = at::open_dir(&brains, &session) else { continue };
            let Some((bytes, newest, linked)) = measure_at(&inside, MEASURE_DEPTH) else { continue };
            if linked || age(now, newest) < config.harness_keep.max(config.active_grace) {
                continue;
            }
            if !mode.apply() {
                if released.get(&id).is_none_or(|threads| hold_released(host, config, now, threads).is_some()) {
                    swept.sessions += 1;
                    swept.bytes += bytes;
                }
                continue;
            }
            // What was used is read before any of its transcripts go.
            if !*flushed.get_or_insert_with(|| host.flush_usage("antigravity")) {
                tracing::warn!("usage could not be read: no thread's own Antigravity session is taken this time");
                swept.errors += 1;
                return;
            }
            let removed = match released.get(&id) {
                Some(threads) => match set_aside_at(host, config, now, threads, &brains, &session) {
                    Some(removed) => removed,
                    None => continue,
                },
                None => at::remove_all(&brains, &session, MEASURE_DEPTH + 1),
            };
            match removed {
                Ok(()) => {
                    swept.sessions += 1;
                    swept.bytes += bytes;
                }
                Err(err) => {
                    tracing::warn!(session = %id, error = %err, "a thread's own Antigravity session could not be removed");
                    swept.errors += 1;
                }
            }
        }
    }
    // Notes of homes made for threads no longer here.
    if !mode.apply() {
        return;
    }
    let made = host.data().join(crate::harness_tools::OVERLAYS_MADE);
    if let Ok(notes) = std::fs::read_dir(&made) {
        for note in notes.flatten() {
            let thread = note.file_name();
            if !thread.to_string_lossy().starts_with('.') && at::stat(&held, &thread).is_err() {
                let _ = std::fs::remove_file(note.path());
            }
        }
    }
}

/// The folders apart the node made for threads in `folder` of its own
/// (Muse's configuration folders, [`crate::harness_tools::MUSE_OVERLAYS`];
/// Codex's homes, [`crate::harness_tools::CODEX_OVERLAYS`]; `what` one of
/// them in the log) of threads no longer here: taken away whole, never
/// through a link (one in a folder's place is taken away itself; a link
/// inside one, to its mode's home's sessions, never followed). One is kept
/// while any of these holds:
/// - the store knows the thread and it is open, followed, or archived less
///   than [`Config::thread_dir_keep`] ago, [`APART_KEEP`] at most (past
///   that, whether or not its folder in [`THREADS_DIR`] is still there: one
///   kept for the files in it keeps nothing here; and a sandbox server's
///   root thread works outside [`THREADS_DIR`], so its folder there says
///   nothing);
/// - the store does not know it, and its folder in [`THREADS_DIR`] is still
///   there;
/// - anything in it was written within [`Config::active_grace`], or the
///   thread is not settled with the hub.
///
/// Nothing is taken when the store cannot be read. Run after the threads'
/// folders are swept, so a folder taken this round takes its folder apart
/// with it. Each is set aside under the [`gate`] first, looked at again
/// there, so a turn that opens the thread again makes its own anew; one an
/// earlier sweep could not finish removing goes as one of no thread.
fn sweep_overlays_apart(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept, folder: &str, what: &str) {
    use crate::harness_tools::at;
    let Some(root) = real_dir(host.data(), folder) else { return };
    let Ok(held) = at::open_path(&root) else { return };
    let Ok(names) = at::names(&held) else { return };
    let set_aside = |name: &std::ffi::OsStr| name.to_string_lossy().starts_with(TRASH_PREFIX);
    let names: Vec<_> = names.into_iter().filter(|name| !name.to_string_lossy().starts_with('.') || set_aside(name)).collect();
    if names.is_empty() {
        return;
    }
    let rows = match host.store().lifecycle_dirs() {
        Ok(rows) => rows,
        Err(err) => {
            tracing::warn!(error = %err, "the threads could not be read: no {what} is taken");
            swept.errors += 1;
            return;
        }
    };
    // When each was archived (none: open) and whether it is followed.
    let by_id: HashMap<&ThreadId, (Option<i64>, bool)> = rows.iter().map(|row| (&row.thread, (row.archived_at, row.live))).collect();
    // No folder of threads here (a sandbox server's root threads alone):
    // none is there to keep one.
    let threads = real_dir(host.data(), THREADS_DIR).and_then(|threads| at::open_path(&threads).ok());
    for name in names {
        let shown = name.to_string_lossy().into_owned();
        let Ok(here) = at::stat(&held, &name) else { continue };
        let thread = ThreadId::parse(&shown).ok();
        let known = thread.as_ref().and_then(|thread| by_id.get(thread).copied());
        match known {
            Some((None, _)) | Some((_, true)) => continue,
            Some((Some(archived), _)) if millis_age(now, archived) < config.thread_dir_keep.min(APART_KEEP) => continue,
            // Archived past its keep: its own folder, there or not, says
            // nothing of this one.
            Some(_) => {}
            None => {
                if let Some(threads) = &threads
                    && !matches!(at::stat(threads, &name), Err(err) if err.kind() == std::io::ErrorKind::NotFound)
                {
                    continue;
                }
            }
        }
        // Written lately: its own times, never through a link.
        let (bytes, newest) = if here.kind == at::Kind::Dir {
            let Ok(inside) = at::open_dir(&held, &name) else { continue };
            let Some(measured) = measure_overlay_at(&inside, MEASURE_DEPTH) else { continue };
            measured
        } else {
            (here.len, here.modified.unwrap_or(SystemTime::UNIX_EPOCH))
        };
        if age(now, newest) < config.active_grace {
            continue;
        }
        let taken = if set_aside(&name) { name.clone() } else { format!("{TRASH_PREFIX}{shown}-{}", now_ms()).into() };
        {
            let _gate = gate();
            let still = thread.as_ref().is_none_or(|thread| {
                let store = host.store();
                match store.thread(thread) {
                    Ok(None) => known.is_none(),
                    Ok(Some(row)) => known.is_some() && store.archived_at(thread).ok().flatten().is_some() && settled(host, &row),
                    Err(_) => false,
                }
            });
            if !still {
                continue;
            }
            if !mode.apply() {
                swept.bytes += bytes;
                continue;
            }
            if taken != name
                && let Err(err) = at::rename(&held, &name, &taken)
            {
                tracing::warn!(thread = %shown, error = %err, "{what} of a thread no longer here could not be taken away");
                swept.errors += 1;
                continue;
            }
        }
        match at::remove_all(&held, &taken, MEASURE_DEPTH) {
            Ok(()) => {
                swept.bytes += bytes;
                tracing::info!(thread = %shown, "{what} of a thread archived or no longer here: taken away");
            }
            Err(err) => {
                tracing::warn!(thread = %shown, error = %err, "{what} of a thread archived or no longer here was set aside but not all removed: the next sweep tries again");
                swept.errors += 1;
            }
        }
    }
}

/// How deep a thread's own session is measured and taken.
const MEASURE_DEPTH: usize = 32;

/// What the folder held open as `dir` holds, at most `depth` folders deep,
/// never through a link: its files' bytes, the newest time one of them or
/// a folder in it was written, and whether a file in it has other names.
/// None where a folder in it could not be listed: what is in that one may be
/// in use, so nothing is taken for unused by what was seen.
/// Through the sealed walker (`harness_tools::at`): `openat` on Unix,
/// handle-relative `NtCreateFile` on Windows.
fn measure_at(dir: &crate::harness_tools::at::Dir, depth: usize) -> Option<(u64, SystemTime, bool)> {
    use crate::harness_tools::at;
    let mut found = (0u64, at::fstat(dir).ok().and_then(|now| now.modified).unwrap_or(SystemTime::UNIX_EPOCH), false);
    for name in at::names(dir).ok()? {
        let Ok(now) = at::stat(dir, &name) else { continue };
        match now.kind {
            at::Kind::File => {
                found.0 += now.len;
                found.1 = found.1.max(now.modified.unwrap_or(SystemTime::UNIX_EPOCH));
                found.2 |= now.links > 1;
            }
            at::Kind::Dir if depth > 0 => {
                if let Ok(inner) = at::open_dir(dir, &name) {
                    let (bytes, newest, linked) = measure_at(&inner, depth - 1)?;
                    found = (found.0 + bytes, found.1.max(newest), found.2 || linked);
                }
            }
            _ => {}
        }
    }
    Some(found)
}

/// A session's own files in its harness's store, looked up by its id: the
/// entries of a flat store's folders named for it, and in a store kept by
/// project, `<session>.jsonl` and `<session>/` in each project's folder.
/// Nothing else of the store is walked.
fn session_units(data: &Path, harness: &str, session: &str) -> Vec<Unit> {
    if !session_id(session) {
        return Vec::new();
    }
    let homes = crate::harness_tools::HOMES;
    let mut units = Vec::new();
    for store in STORES.iter().filter(|store| store.harness == harness) {
        let mut paths = Vec::new();
        for rel in store.flat {
            let Some(dir) = real_dir(data, &format!("{homes}/{rel}")) else { continue };
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                if session_of(&entry.file_name().to_string_lossy()) == Some(session) {
                    paths.push(entry.path());
                }
            }
        }
        if !paths.is_empty() {
            units.push(measure_unit(session.to_owned(), None, paths));
        }
        if let Some(rel) = store.by_project
            && let Some(projects) = real_dir(data, &format!("{homes}/{rel}"))
            && let Ok(entries) = std::fs::read_dir(&projects)
        {
            for project in entries.flatten() {
                let project = project.path();
                if !project.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                    continue;
                }
                let paths: Vec<PathBuf> = [project.join(format!("{session}.jsonl")), project.join(session)].into_iter().filter(|path| path.symlink_metadata().is_ok()).collect();
                if !paths.is_empty() {
                    units.push(measure_unit(session.to_owned(), Some(project), paths));
                }
            }
        }
        let mut by_project: BTreeMap<Option<PathBuf>, Vec<PathBuf>> = BTreeMap::new();
        for suffixed in store.suffixed {
            for (project, of, path) in suffixed_files(data, suffixed) {
                if of == session {
                    by_project.entry(project).or_default().push(path);
                }
            }
        }
        for (project, paths) in by_project {
            units.push(measure_unit(session.to_owned(), project, paths));
        }
    }
    units
}

// --- threads' own folders ----------------------------------------------------

/// The folder of every thread's own, in the node's.
pub const THREADS_DIR: &str = "threads";
/// A folder being taken: renamed first, under the [`gate`], then removed.
const TRASH_PREFIX: &str = ".retention-trash-";
/// A folder set aside this recently is left to the removal that set it.
const TRASH_SETTLE_MS: i64 = 60_000;

/// The name of the folder under `threads/` a thread's folder is in, if it
/// is in one: a thread's own (`threads/<id>`, its worktree
/// `threads/<id>/tree`) or one it was given there. Compared as the paths are
/// written, as the node writes a thread's folder from its own.
fn threads_dir_of(threads: &Path, folder: &str) -> Option<String> {
    match Path::new(folder).strip_prefix(threads).ok()?.components().next()? {
        std::path::Component::Normal(first) => Some(first.to_string_lossy().into_owned()),
        _ => None,
    }
}

/// The threads working in each folder under `threads/`, by that folder's
/// name ([`threads_dir_of`]).
fn folder_users(threads: &Path, rows: &[ThreadLifecycle]) -> HashMap<String, Vec<ThreadId>> {
    let mut users: HashMap<String, Vec<ThreadId>> = HashMap::new();
    for row in rows {
        if let Some(name) = threads_dir_of(threads, &row.folder) {
            users.entry(name).or_default().push(row.thread.clone());
        }
    }
    users
}

/// Whether a thread other than `thread` works in `threads/<name>` or under
/// it ([`folder_users`]).
fn worked_in_by_other(users: &HashMap<String, Vec<ThreadId>>, name: &str, thread: &ThreadId) -> bool {
    users.get(name).is_some_and(|threads| threads.iter().any(|other| other != thread))
}

/// [`worked_in_by_other`] of `thread`'s own folder (`<data>/threads/<thread>`),
/// as the store has the threads now.
pub(crate) fn others_work_in(store: &Store, data: &Path, thread: &ThreadId) -> anyhow::Result<bool> {
    let threads = data.join(THREADS_DIR);
    Ok(store.thread_folders()?.iter().any(|(other, folder)| other != thread && threads_dir_of(&threads, folder).as_deref() == Some(thread.as_str())))
}

/// Take a thread's own folder away: renamed aside under the [`gate`] (so
/// a turn that opens the thread again finds none and makes it anew), then
/// removed. `still` is asked under the gate first. In a dry run, what
/// would go is counted once `still` says so, and nothing is moved.
fn take_dir(threads: &Path, dir: &Path, bytes: u64, mode: SweepMode, still: impl FnOnce() -> bool, swept: &mut Swept) {
    let name = dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let trash = threads.join(format!("{TRASH_PREFIX}{name}-{}", now_ms()));
    {
        let _gate = gate();
        if !still() {
            return;
        }
        if !mode.apply() {
            swept.thread_dirs += 1;
            swept.bytes += bytes;
            return;
        }
        if let Err(err) = std::fs::rename(dir, &trash) {
            tracing::warn!(folder = %dir.display(), error = %err, "a thread's folder could not be taken");
            swept.errors += 1;
            return;
        }
    }
    match remove_path(&trash) {
        Ok(()) => {
            swept.thread_dirs += 1;
            swept.bytes += bytes;
        }
        Err(err) => {
            tracing::warn!(folder = %trash.display(), error = %err, "a thread's folder was set aside but not all removed: the next sweep tries again");
            swept.errors += 1;
        }
    }
}

/// What the node itself makes in a thread's own folder, and makes again
/// when it is gone: the thread's skills (`.pill-skills`,
/// `.pill-hub-skills.json`) and the harnesses' homes made for it
/// (`.pill-overlays`, but for the sessions' brains in it:
/// [`has_overlay_brains`]). Its `.pill` is looked in ([`nodes_pill`]).
const RECREATABLE: [&str; 3] = [crate::harness_tools::HUB_SKILLS_OWN, crate::harness_tools::HUB_RECORD, crate::harness_tools::HUB_OVERLAYS];

/// Whether a thread's own folder holds nothing but what the node makes
/// again ([`RECREATABLE`], [`nodes_pill`]) and no session's brain: one that
/// cannot be read is taken as holding more. Anything else in it (a `.env`, a
/// `.github/`, a note in `.pill`, the member's files) keeps it.
fn recreatable_only(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    for entry in entries {
        let Ok(entry) = entry else { return false };
        let name = entry.file_name();
        let nodes = if name == ".pill" { nodes_pill(dir) } else { RECREATABLE.iter().any(|kept| name == *kept) };
        if !nodes {
            return false;
        }
    }
    !has_overlay_brains(dir)
}

/// Whether the `.pill` in a thread's own folder `dir`
/// (`<data>/threads/<thread>`) is a folder holding nothing but what the
/// node put there: the copy of a past session the thread goes on from
/// ([`crate::sessions::placed_for`]), as in a worktree's; the copies of the
/// hub's files its turns named ([`crate::staging::only_staged`]); and what a
/// pack from before left ([`pack_file`]). Anything else, by whatever name,
/// is the member's.
fn nodes_pill(dir: &Path) -> bool {
    let (Some(thread), Some(data)) = (dir.file_name().and_then(|name| name.to_str()), dir.ancestors().nth(2)) else { return false };
    let pill = dir.join(".pill");
    if !pill.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return false;
    }
    let staged = dir.join(crate::staging::STAGED_DIR);
    let Ok(mut entries) = std::fs::read_dir(&pill) else { return false };
    entries.all(|entry| {
        let Ok(entry) = entry else { return false };
        let at = entry.path();
        if at == staged {
            return crate::staging::only_staged(&at);
        }
        let pack = || pack_file(&entry.file_name().to_string_lossy()).is_some() && entry.file_type().is_ok_and(|kind| kind.is_file());
        pack() || crate::sessions::placed_for(data, thread, &at)
    })
}

/// Whether the harness's home made in a thread's own folder holds any
/// session's brain ([`crate::harness_tools::overlay_brains`]): those are
/// the thread's own sessions, taken only by [`sweep_overlay_brains`]
/// (never one a thread would resume, and its usage read first). A brains
/// folder that cannot be read, or is not a folder, counts as holding one.
fn has_overlay_brains(dir: &Path) -> bool {
    let brains = dir.join(crate::harness_tools::overlay_brains());
    match brains.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Ok(meta) if meta.is_dir() => match std::fs::read_dir(&brains) {
            Ok(mut entries) => entries.next().is_some(),
            Err(_) => true,
        },
        _ => true,
    }
}

/// Folders an earlier sweep set aside and could not finish removing: of
/// threads (in [`THREADS_DIR`]) and of sessions ([`SESSION_TRASH_DIR`]).
fn empty_trash(data: &Path, mode: SweepMode, swept: &mut Swept) {
    empty_session_trash(data, mode, swept);
    empty_thread_trash(data, mode, swept);
}

/// What [`take_released_unit`] set aside and could not finish removing,
/// once settled (a removal may be under way).
fn empty_session_trash(data: &Path, mode: SweepMode, swept: &mut Swept) {
    let Some(trash) = real_dir(data, SESSION_TRASH_DIR) else { return };
    let Ok(entries) = std::fs::read_dir(&trash) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let set_aside = name.split('-').next().and_then(|at| at.parse::<i64>().ok()).unwrap_or(0);
        if now_ms().saturating_sub(set_aside) < TRASH_SETTLE_MS {
            continue;
        }
        let path = entry.path();
        let bytes = measure(&path).bytes;
        if !mode.apply() {
            swept.bytes += bytes;
            continue;
        }
        match remove_path(&path) {
            Ok(()) => swept.bytes += bytes,
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "a session set aside could not be removed");
                swept.errors += 1;
            }
        }
    }
}

fn empty_thread_trash(data: &Path, mode: SweepMode, swept: &mut Swept) {
    let Some(threads) = real_dir(data, THREADS_DIR) else { return };
    let Ok(entries) = std::fs::read_dir(&threads) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(TRASH_PREFIX) {
            continue;
        }
        // One set aside within the last minute may be a removal under way.
        let set_aside = name.rsplit_once('-').and_then(|(_, at)| at.parse::<i64>().ok()).unwrap_or(0);
        if now_ms().saturating_sub(set_aside) < TRASH_SETTLE_MS {
            continue;
        }
        let path = entry.path();
        if path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            let bytes = measure(&path).bytes;
            if !mode.apply() {
                swept.bytes += bytes;
                continue;
            }
            match remove_path(&path) {
                Ok(()) => swept.bytes += bytes,
                Err(err) => {
                    tracing::warn!(folder = %path.display(), error = %err, "a folder set aside could not be removed");
                    swept.errors += 1;
                }
            }
        }
    }
}

fn sweep_thread_dirs(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    let Some(threads) = real_dir(host.data(), THREADS_DIR) else { return };
    let rows = match host.store().lifecycle_dirs() {
        Ok(rows) => rows,
        Err(err) => {
            tracing::warn!(error = %err, "the threads could not be read: no thread's folder is taken");
            swept.errors += 1;
            return;
        }
    };
    // When each was archived (none: open) and whether it is followed.
    let by_id: HashMap<&ThreadId, (Option<i64>, bool)> = rows.iter().map(|row| (&row.thread, (row.archived_at, row.live))).collect();
    // When each open one last had a turn.
    let idle_at: HashMap<&ThreadId, i64> = rows.iter().map(|row| (&row.thread, row.last_active_at.unwrap_or(0))).collect();
    let folders: HashMap<&ThreadId, &str> = rows.iter().map(|row| (&row.thread, row.folder.as_str())).collect();
    let users = folder_users(&host.data().join(THREADS_DIR), &rows);
    let Ok(entries) = std::fs::read_dir(&threads) else { return };
    let mut tally = TreeTally::default();
    let mut looks = VmLooks::default();
    // Those removed whose worktrees could not go with them.
    let removed = host.store().deferred_worktree_removals().unwrap_or_else(|err| {
        tracing::warn!(error = %err, "which removed threads' worktrees wait to go could not be read: they go only where nothing in them is lost");
        Vec::new()
    });
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(thread) = ThreadId::parse(&name) else { continue };
        let dir = entry.path();
        if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let known = by_id.get(&thread).copied();
        // A followed thread's folder, one archived too lately for either
        // keep, and one another thread works in are never looked in: the
        // cheap checks first. An open thread's goes by its own keeps
        // ([`sweep_open_thread_dir`]).
        match known {
            Some((_, true)) => continue,
            Some((None, _)) => {
                if !worked_in_by_other(&users, &name, &thread) {
                    let idle_at = idle_at.get(&thread).copied().unwrap_or(0);
                    sweep_open_thread_dir(host, config, now, mode, &threads, &thread, &dir, idle_at, folders.get(&thread).copied(), &mut tally, &mut looks, swept);
                }
                continue;
            }
            Some((Some(at), _)) if millis_age(now, at) < config.empty_dir_keep.min(config.thread_dir_keep).min(config.worktree_keep) => continue,
            _ => {}
        }
        if worked_in_by_other(&users, &name, &thread) {
            continue;
        }
        // Its worktree first, then (as before) its folder: one whose
        // worktree stays holds a repository, and is kept.
        let owner = match known {
            Some((Some(at), _)) => TreeOwner::Archived(at),
            _ => TreeOwner::Gone,
        };
        let before = (swept.worktrees, tally.passed_over);
        reap_worktree(host, config, now, mode, &thread, &dir, owner, folders.get(&thread).copied(), &mut tally, &mut looks, swept);
        if owner == TreeOwner::Gone && removed.contains(&thread) {
            // (Not one a dry run just counted, nor one git was not asked of for
            // want of room in this round: it may take that with its branch.)
            if (swept.worktrees, tally.passed_over) == before {
                take_removed_worktree(host, mode, &thread, &dir, &mut looks, swept);
            }
            // While it is there, its folder does not go from around it.
            if !dir.join("tree").symlink_metadata().is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound) {
                continue;
            }
        }
        // Archived for less than its keep for a folder with files: only one
        // holding nothing but what the node makes again can go yet, and one
        // look at the folder says, without walking it.
        let recreatable = recreatable_only(&dir);
        if let Some((Some(at), _)) = known
            && millis_age(now, at) < config.thread_dir_keep
            && !recreatable
        {
            continue;
        }
        // A session's brain in it goes first, by itself, as its session
        // may ([`sweep_overlay_brains`]); the folder after.
        if has_overlay_brains(&dir) {
            continue;
        }
        let measured = measure_dir(&dir);
        if measured.git || age(now, measured.newest) < config.active_grace {
            continue;
        }
        let due = match known {
            None => age(now, measured.newest) >= config.empty_dir_keep,
            Some((Some(at), _)) => {
                let keep = if recreatable { config.empty_dir_keep } else { config.thread_dir_keep };
                millis_age(now, at) >= keep
            }
            Some(_) => false,
        };
        if !due {
            continue;
        }
        let store = host.store();
        let still = || match store.thread(&thread) {
            // No thread came to have it since.
            Ok(None) => known.is_none(),
            Ok(Some(row)) => known.is_some() && archived_still_due(host, config, &row, &dir, now),
            Err(_) => false,
        };
        take_dir(&threads, &dir, measured.bytes, mode, still, swept);
    }
    if mode.apply() {
        settle_removed_worktrees(host, &threads, &removed);
    }
}

/// Of the `removed` threads whose worktrees waited to go, those whose worktree
/// is gone by now, however it went, wait no more. One here again is not removed.
fn settle_removed_worktrees(host: &impl Host, threads: &Path, removed: &[ThreadId]) {
    let store = host.store();
    for thread in removed {
        let gone = threads.join(thread.as_str()).join("tree").symlink_metadata().is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
        if gone
            && matches!(store.thread(thread), Ok(None))
            && let Err(err) = store.settle_deferred_worktree_removal(thread)
        {
            tracing::warn!(%thread, error = %err, "that a removed thread's worktree is gone could not be noted: it is looked for again");
        }
    }
}

/// The worktree (`<dir>/tree`) of a thread its member removed, which could not
/// go with it ([`Store::defer_worktree_removal`]) and which git does not take
/// either ([`reap_worktree`]): taken away whatever is in it, as the member asked,
/// and with no git, once no Isolated VM writes in it and no other thread works
/// there. Its repository, and the thread's branch in it, stay as they are.
fn take_removed_worktree(host: &impl Host, mode: SweepMode, thread: &ThreadId, dir: &Path, looks: &mut VmLooks, swept: &mut Swept) {
    let tree = dir.join("tree");
    if tree.symlink_metadata().is_err() {
        return;
    }
    let mut walled = || !look_at_vms(host, looks, &tree) || looks.thread_in_a_vm(thread) || looks.overlaps_sync(host.data(), &tree) != Reach::Safe;
    let stays = || tracing::debug!(%thread, tree = %tree.display(), "a removed thread's worktree stays for now: an Isolated VM writes in it, or may");
    if walled() {
        return stays();
    }
    let bytes = measure(&tree).bytes;
    if !mode.apply() {
        swept.worktrees += 1;
        swept.bytes += bytes;
        return;
    }
    let lock = worktree_lock(thread);
    let _worktree = lock.blocking_lock();
    // As it is now, under the lock. The VMs first, as where the thread is removed: looking at
    // them may wait a while, and what comes meanwhile is seen by the rest. (Never under the
    // gate, which that takes.)
    if walled() {
        return stays();
    }
    let here = {
        let _gate = gate();
        !matches!(host.store().thread(thread), Ok(None))
    };
    if here || others_work_in(host.store(), host.data(), thread).unwrap_or(true) || real_dir(host.data(), &format!("{THREADS_DIR}/{thread}")).is_none() {
        return;
    }
    match crate::git::remove_path(&tree) {
        Ok(()) => {
            tracing::info!(%thread, tree = %tree.display(), bytes, "a removed thread's worktree was taken, with no git run: its branch stays");
            kept_worktrees().remove(&tree);
            swept.worktrees += 1;
            swept.bytes += bytes;
        }
        Err(why) => {
            tracing::warn!(%thread, %why, "a removed thread's worktree could not be taken: the next sweep tries again");
            swept.errors += 1;
        }
    }
}

/// Whether the own folder `dir` of an archived thread is still due, looked at
/// again under the [`gate`] (its caller's): archived, for as long now as what
/// is in the folder now needs, and settled. Opened and archived again since
/// the sweep's first look, its keep starts over; a file put there since that
/// look ([`recreatable_only`]) needs the keep of a folder with files.
fn archived_still_due(host: &impl Host, config: &Config, row: &ThreadRow, dir: &Path, now: SystemTime) -> bool {
    let Some(at) = host.store().archived_at(&row.thread).ok().flatten() else { return false };
    if !settled(host, row) {
        return false;
    }
    let archived = millis_age(now, at);
    archived >= config.thread_dir_keep || (archived >= config.empty_dir_keep && recreatable_only(dir))
}

/// Whether the open thread is still idle for `keep`, looked at again under
/// the [`gate`] (its caller's): here, open, settled (not followed, nothing
/// running, nothing waiting for the hub), draining no slot, kept by no
/// warm consult session, and with no turn within `keep` (a turn's
/// [`Store::touch_active`] is made under the gate before it runs).
fn open_still_idle(host: &impl Host, thread: &ThreadId, keep: Duration, now: SystemTime) -> bool {
    let store = host.store();
    let Ok(Some(row)) = store.thread(thread) else { return false };
    if !matches!(store.archived_at(thread), Ok(None)) || !settled(host, &row) || host.is_warm_chat(&row.chat) {
        return false;
    }
    if !store.draining_slots(thread).is_ok_and(|slots| slots.is_empty()) {
        return false;
    }
    store.last_active_at(thread).is_ok_and(|at| at.is_some_and(|at| millis_age(now, at) >= keep))
}

/// An open thread's own folder (not followed, worked in by no other
/// thread): its clean worktree goes once the thread had no turn, and
/// nothing in the worktree was written, for [`Config::open_worktree_keep`]
/// ([`reap_worktree`]); the folder itself only when it holds nothing but what the node
/// makes again ([`recreatable_only`]), the thread and the folder idle for
/// [`Config::open_empty_dir_keep`]. A folder holding anything else is
/// never taken while its thread is open: the member's files may be in it.
/// Each is looked at again under the [`gate`] ([`open_still_idle`]); the
/// thread's next turn makes again what went (`crate::drive::reopen_in`).
#[allow(clippy::too_many_arguments)]
fn sweep_open_thread_dir(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, threads: &Path, thread: &ThreadId, dir: &Path, idle_at: i64, folder: Option<&str>, tally: &mut TreeTally, looks: &mut VmLooks, swept: &mut Swept) {
    let idle = millis_age(now, idle_at);
    // A thread followed now (its follower's word, not yet the store's).
    if host.followed(thread) {
        return;
    }
    let tree_keep = config.open_worktree_keep;
    if !tree_keep.is_zero() && idle >= tree_keep {
        reap_worktree(host, config, now, mode, thread, dir, TreeOwner::OpenIdle(tree_keep), folder, tally, looks, swept);
    }
    let dir_keep = config.open_empty_dir_keep;
    if dir_keep.is_zero() || idle < dir_keep || !recreatable_only(dir) {
        return;
    }
    let measured = measure_dir(dir);
    if measured.git || age(now, measured.newest) < dir_keep {
        return;
    }
    let still = || recreatable_only(dir) && open_still_idle(host, thread, dir_keep, now);
    take_dir(threads, dir, measured.bytes, mode, still, swept);
}

/// How long a worktree the sweep kept for what is in it (work not
/// committed, another repository, a folder it cannot remove, git failing)
/// is left unlooked at, unless its index or its folder changes first.
const KEPT_WORKTREE_BACKOFF: Duration = Duration::from_secs(6 * HOUR);
/// The most worktrees kept in mind at once ([`KEPT_WORKTREES`]).
const KEPT_WORKTREES_MOST: usize = 4096;
/// The most worktrees git is asked of in one dry run where a sweep has no
/// limit ([`Config::worktree_reap_limit`] of 0).
const DRY_RUN_ASKS: usize = 64;

/// The worktrees one round took, and those a dry run asked git of.
#[derive(Clone, Copy, Debug, Default)]
struct TreeTally {
    taken: usize,
    asked: usize,
    /// Those git was not asked of because the round took, or asked of, as many
    /// as it may.
    passed_over: usize,
}

impl TreeTally {
    /// Whether the round may take one more ([`Config::worktree_reap_limit`],
    /// `0` being no limit).
    fn may_take(self, config: &Config) -> bool {
        config.worktree_reap_limit == 0 || self.taken < config.worktree_reap_limit
    }

    /// Whether git may be asked of one more. A sweep asks of all it may
    /// take; a dry run, made while someone waits for the figures and with
    /// every other sweep waiting on it ([`single_flight`]), of no more than
    /// a sweep takes in a round (each several calls, each let run for up to
    /// 20 s). Those it finds kept are not asked of again for a while, so the
    /// next goes on to the rest; with no node running (`Host::offline`)
    /// nothing is kept in mind and no one waits, so all are asked of.
    fn may_ask(self, host: &impl Host, config: &Config, mode: SweepMode) -> bool {
        let most = if config.worktree_reap_limit == 0 { DRY_RUN_ASKS } else { config.worktree_reap_limit };
        mode.apply() || host.offline() || self.asked < most
    }
}

/// A worktree the sweep kept for what is in it, and how it was then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeptMark {
    checked_at: SystemTime,
    index_mtime: Option<SystemTime>,
    tree_mtime: Option<SystemTime>,
    /// Kept by a sweep, not only found so by a dry run.
    by_sweep: bool,
}

/// Worktrees kept for what is in them, by their path: not walked, nor git
/// asked of them, again within [`KEPT_WORKTREE_BACKOFF`] while unchanged.
static KEPT_WORKTREES: LazyLock<Mutex<HashMap<PathBuf, KeptMark>>> = LazyLock::new(Default::default);

fn kept_worktrees() -> MutexGuard<'static, HashMap<PathBuf, KeptMark>> {
    KEPT_WORKTREES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn mtime(path: &Path) -> Option<SystemTime> {
    path.symlink_metadata().ok().and_then(|meta| meta.modified().ok())
}

/// How the worktree at `tree`, its git folder `admin`, is now.
fn kept_mark(tree: &Path, admin: &Path, now: SystemTime, mode: SweepMode) -> KeptMark {
    KeptMark { checked_at: now, index_mtime: mtime(&admin.join("index")), tree_mtime: mtime(tree), by_sweep: mode.apply() }
}

/// Whether the worktree was kept for what is in it lately and is as it
/// was then. A sweep goes by what a sweep found alone: a look at the
/// figures never puts off what the member then asks to be cleaned up.
fn kept_lately(tree: &Path, admin: &Path, now: SystemTime, mode: SweepMode) -> bool {
    let Some(mark) = kept_worktrees().get(tree).copied().filter(|mark| mark.by_sweep || !mode.apply()) else { return false };
    let fresh = now.duration_since(mark.checked_at).is_ok_and(|since| since < KEPT_WORKTREE_BACKOFF);
    fresh && mark.index_mtime == mtime(&admin.join("index")) && mark.tree_mtime == mtime(tree)
}

/// The worktree kept for what is in it, kept in mind; those whose folder
/// went are let go, and all once there are too many.
fn keep_in_mind(tree: &Path, mark: KeptMark) {
    let mut kept = kept_worktrees();
    if kept.len() >= KEPT_WORKTREES_MOST {
        kept.retain(|tree, _| tree.symlink_metadata().is_ok());
        if kept.len() >= KEPT_WORKTREES_MOST {
            kept.clear();
        }
    }
    kept.insert(tree.to_path_buf(), mark);
}

/// Whose a thread's own folder's worktree is, for [`reap_worktree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TreeOwner {
    /// No thread here has the folder.
    Gone,
    /// A thread archived at this time (ms).
    Archived(i64),
    /// An open thread, to be idle this long (and nothing in its worktree
    /// written as long) before its worktree goes.
    OpenIdle(Duration),
}

/// Whether the thread kept in an Isolated VM as `key` has none that writes, now
/// or before its next turn: archived, which ended its VM, with nothing under way
/// or waiting ([`settled`]) nor draining, and not among those with one now
/// (`live`, asked before). A turn that opens it again says so under the [`gate`]
/// before it is given a VM. Never said with no node running, nor of a thread
/// gone, nor where any of it cannot be read. Whether anything of that VM outlived
/// its end is another matter ([`Host::left_vm_keys`]).
fn vm_is_over(host: &impl Host, live: &HashSet<String>, key: &str) -> bool {
    if host.offline() || live.contains(key) {
        return false;
    }
    let Ok(thread) = ThreadId::parse(key) else { return false };
    let store = host.store();
    let _gate = gate();
    matches!(store.archived_at(&thread), Ok(Some(_)))
        && store.thread(&thread).is_ok_and(|row| row.is_some_and(|row| settled(host, &row)))
        && store.draining_slots(&thread).is_ok_and(|slots| slots.is_empty())
}

/// Looks at where Isolated VMs write, as the threads stand now, for `place`:
/// whether that could be told. Not under the [`gate`], which it takes.
fn look_at_vms(host: &impl Host, looks: &mut VmLooks, place: &Path) -> bool {
    let live = host.live_vm_keys();
    looks.look_sync(host.data(), host.store(), &live, |key| vm_is_over(host, &live, key), || host.left_vm_keys(), place)
}

/// An Isolated VM writes where git would run, or may ([`outside_vms`]).
struct Walled;

/// Whether git may run for `thread`'s worktree at `tree`. Not where the thread,
/// here or gone, is in an Isolated VM or under one, nor where one writes the
/// worktree, its repository, the one it was made from as `stored`, the folder
/// there it was made from, or the one noted beside it
/// ([`crate::git::pinned_common`]); nor where any of that cannot be told, or a
/// repository is not there to be, while a VM is. If so, the folder it was made
/// from, for git to look at too ([`crate::git::ReapClaim::reopen_source`]): none
/// where that is not there, which holds nothing back, so that git is not run in
/// what is made there since.
fn outside_vms(host: &impl Host, looks: &mut VmLooks, thread: &ThreadId, tree: &Path, stored: Option<&ThreadWorktree>) -> Result<Option<PathBuf>, Walled> {
    let data = host.data();
    if !look_at_vms(host, looks, tree) || looks.thread_in_a_vm(thread) {
        return Err(Walled);
    }
    let mut places = vec![tree.to_path_buf()];
    places.extend(stored.map(|stored| crate::sessions::expand(&stored.repo_root)));
    places.extend(crate::git::pinned_common(tree).map_err(|_| Walled)?);
    if places.iter().any(|place| looks.reach_sync(data, place) != Reach::Safe) {
        return Err(Walled);
    }
    let Some(source) = stored.map(|stored| crate::sessions::expand(&stored.source)) else { return Ok(None) };
    match looks.reach_sync(data, &source) {
        Reach::Safe => Ok(Some(source)),
        Reach::Missing => Ok(None),
        Reach::Protected => Err(Walled),
    }
}

/// A thread's worktree (`<dir>/tree`) taken, when it is the thread's own
/// and its thread was archived for [`Config::worktree_keep`] (no thread
/// here: untouched as long; an open one: idle, and nothing in the worktree
/// written, for its [`TreeOwner::OpenIdle`] keep), it holds no other
/// repository nor anything the node cannot remove, and nothing in it
/// changed within the grace: under the thread's [`worktree_lock`], looked
/// at again under the [`gate`] (then let go), and removed by git
/// ([`crate::git::reap_managed_worktree`]) only with nothing in it lost.
/// Where to make it again from is noted for a thread here first. Its files
/// are looked at before it is walked or git is run, and one kept for what
/// is in it is not looked at again for a while ([`KEPT_WORKTREE_BACKOFF`])
/// unless it changes. No git runs where an Isolated VM writes
/// ([`outside_vms`]): such a one stays, uncounted, and is looked at again
/// by the next sweep, for the VM may be gone by then. One taken (in a dry run:
/// that would be, by the same looks, git's too) is counted in the round's
/// `tally`, which says how many more may be, and counts those passed over for
/// that.
#[allow(clippy::too_many_arguments)]
fn reap_worktree(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, thread: &ThreadId, dir: &Path, owner: TreeOwner, folder: Option<&str>, tally: &mut TreeTally, looks: &mut VmLooks, swept: &mut Swept) {
    let tree = dir.join("tree");
    if !tree.symlink_metadata().is_ok_and(|meta| meta.is_dir()) || !tree.join(".git").symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return;
    }
    if !tally.may_take(config) {
        tally.passed_over += 1;
        return;
    }
    if let TreeOwner::Archived(at) = owner
        && millis_age(now, at) < config.worktree_keep
    {
        return;
    }
    let known = owner != TreeOwner::Gone;
    let store = host.store();
    let branch = crate::drive::worktree_branch(thread);
    let subpath = folder.and_then(|folder| crate::drive::tree_subpath(dir, folder));
    let read_stored = || known.then(|| store.worktree(thread)).transpose().map(Option::flatten);
    let stored = match read_stored() {
        Ok(stored) => stored,
        Err(err) => {
            tracing::warn!(%thread, error = %err, "where a thread's worktree was made from could not be read: it is kept");
            swept.errors += 1;
            return;
        }
    };
    let claim_of = |stored: &Option<ThreadWorktree>, reopen_source: Option<PathBuf>| crate::git::ReapClaim {
        known_thread: known,
        folder_under_tree: subpath.is_some(),
        has_stored_worktree: stored.is_some(),
        reopen_source,
    };
    // Its files first: no walk and no git for one that cannot be taken.
    let Some(admin) = crate::git::reap_precheck(&tree, &branch, &claim_of(&stored, None)) else { return };
    if kept_lately(&tree, &admin, now, mode) {
        return;
    }
    if !tally.may_ask(host, config, mode) {
        tally.passed_over += 1;
        return;
    }
    let walled = || tracing::debug!(%thread, tree = %tree.display(), "a thread's worktree stays for now: an Isolated VM writes it or its repository, or may");
    // Not walked for nothing (looked at in full before git is run).
    if !look_at_vms(host, looks, &tree) || looks.thread_in_a_vm(thread) {
        return walled();
    }
    let measured = measure_worktree(&tree);
    if measured.nested_git || measured.unremovable {
        keep_in_mind(&tree, kept_mark(&tree, &admin, now, mode));
        return;
    }
    let untouched_for = match owner {
        TreeOwner::Gone => config.worktree_keep,
        TreeOwner::Archived(_) => config.active_grace,
        // Written lately (the member's editor, a build): kept as a turn
        // would keep it.
        TreeOwner::OpenIdle(keep) => keep,
    };
    if age(now, measured.newest) < config.active_grace.max(untouched_for) {
        return;
    }
    // Looked at again: still archived for its keep and settled, still of
    // no thread here, or still open, settled and idle. Never held across
    // git.
    let still = || {
        let _gate = gate();
        match (store.thread(thread), owner) {
            (Ok(None), TreeOwner::Gone) => true,
            (Ok(Some(row)), TreeOwner::Archived(_)) => store.archived_at(thread).ok().flatten().is_some_and(|at| millis_age(now, at) >= config.worktree_keep) && settled(host, &row),
            (Ok(Some(_)), TreeOwner::OpenIdle(keep)) => open_still_idle(host, thread, keep, now),
            _ => false,
        }
    };
    if !mode.apply() {
        if !still() {
            return;
        }
        let Ok(source) = outside_vms(host, looks, thread, &tree, stored.as_ref()) else { return walled() };
        tally.asked += 1;
        let mark = kept_mark(&tree, &admin, now, mode);
        match crate::git::would_reap_managed_worktree(&tree, &branch, &claim_of(&stored, source)) {
            Ok(true) => {
                tally.taken += 1;
                swept.worktrees += 1;
                swept.bytes += measured.bytes;
            }
            Ok(false) => keep_in_mind(&tree, mark),
            Err(why) => {
                tracing::debug!(%thread, tree = %tree.display(), %why, "whether a thread's worktree could go could not be told: not counted");
                keep_in_mind(&tree, mark);
                swept.errors += 1;
            }
        }
        return;
    }
    let lock = worktree_lock(thread);
    let _worktree = lock.blocking_lock();
    if !still() {
        return;
    }
    // As it is now, under the lock.
    let stored = match read_stored() {
        Ok(stored) => stored,
        Err(err) => {
            tracing::warn!(%thread, error = %err, "where a thread's worktree was made from could not be read: it is kept");
            swept.errors += 1;
            return;
        }
    };
    let Ok(source) = outside_vms(host, looks, thread, &tree, stored.as_ref()) else { return walled() };
    let claim = claim_of(&stored, source);
    let mark = kept_mark(&tree, &admin, now, mode);
    let before_remove = |repo_root: &Path, branch: Option<String>| -> Result<(), String> {
        if !known {
            return Ok(());
        }
        // Where it was made from as noted, else (a thread from before that
        // was noted) the same folder in the repository.
        let source = match &stored {
            Some(stored) => stored.source.clone(),
            None => match subpath.as_deref().filter(|subpath| !subpath.as_os_str().is_empty()) {
                Some(subpath) => repo_root.join(subpath).to_string_lossy().into_owned(),
                None => repo_root.to_string_lossy().into_owned(),
            },
        };
        let worktree = ThreadWorktree { source, repo_root: repo_root.to_string_lossy().into_owned(), branch };
        store.set_worktree(thread, &worktree).map_err(|err| format!("where the worktree was made from could not be noted: {err}"))
    };
    let whose = if matches!(owner, TreeOwner::OpenIdle(_)) { "an idle open thread's" } else { "an archived thread's" };
    match crate::git::reap_managed_worktree(&tree, &branch, &claim, before_remove) {
        Ok(crate::git::ReapOutcome::Reaped) => {
            tracing::info!(%thread, tree = %tree.display(), bytes = measured.bytes, "{whose} worktree was taken; a turn makes it again from its branch");
            kept_worktrees().remove(&tree);
            tally.taken += 1;
            swept.worktrees += 1;
            swept.bytes += measured.bytes;
        }
        Ok(crate::git::ReapOutcome::Kept) => keep_in_mind(&tree, mark),
        Err(why) => {
            tracing::warn!(%thread, tree = %tree.display(), %why, "{whose} worktree could not be taken: it is kept");
            keep_in_mind(&tree, mark);
            swept.errors += 1;
        }
    }
}

// --- archives packed for sandboxes -------------------------------------------

/// How long an archive packed for a thread's sandbox is kept once left
/// behind, as a pack itself keeps one
/// ([`pill_proto::sandbox_jobs::PACK_STALE_MINUTES`]): well past what a
/// pack and its pull take.
const PACK_KEEP: Duration = Duration::from_secs(pill_proto::sandbox_jobs::PACK_STALE_MINUTES * 60);

/// How long what a pack wrote its folder down in is kept past its last use
/// ([`pill_proto::sandbox_jobs::PACK_MANIFEST_STALE_MINUTES`]): as the thread's
/// next pack would keep it, were there one.
const PACK_MANIFEST_KEEP: Duration = Duration::from_secs(pill_proto::sandbox_jobs::PACK_MANIFEST_STALE_MINUTES * 60);

/// What a pack writes beside its archive, by what comes after the archive's
/// name (`pill_proto::sandbox_jobs::pack_line_with_sync`): the list it is made
/// from, what that list is made with, and how the pack was made.
const BESIDE_PACK: [&str; 10] = [".list", ".list.nul", ".list.err", ".list.bad", ".list.drop", ".list.lerr", ".list.look", ".list.tree", ".list.sum", ".mode"];

/// How long a file a pack or a pull writes is kept, by its name. None for any
/// other, however like one of these it begins (`sandbox-job_<id>.tgz.bak`):
///
/// - a pack's archive (`sandbox-job_<id>.tgz`) and what is written beside it
///   ([`BESIDE_PACK`]);
/// - a pull's archive (`sandbox-job_<id>.pull.tgz`), its pieces (`.<n>.part`,
///   each written first as `.<n>.<pid>.part`) and its lists (`.files`,
///   `.lower`);
/// - what the folder was, written down (`pack-manifest-<id>.bin`, written
///   first as `pack-manifest-<id>.<pid>.part`).
///
/// (`<id>` is the job's, and of its second archive on `-<n>` after it.)
fn pack_file(name: &str) -> Option<Duration> {
    use pill_proto::sandbox_jobs::{PACK_MANIFEST_PREFIX, is_pack_sync_id};
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = name.strip_prefix(PACK_MANIFEST_PREFIX) {
        let part = || rest.strip_suffix(".part")?.rsplit_once('.').filter(|(_, pid)| number(pid)).map(|(id, _)| id);
        let id = rest.strip_suffix(".bin").or_else(part)?;
        return is_pack_sync_id(id).then_some(PACK_MANIFEST_KEEP);
    }
    let (id, rest) = name.strip_prefix("sandbox-job_")?.split_once('.')?;
    let ours = if let Some(beside) = rest.strip_prefix("pull.tgz") {
        let piece = || beside.strip_prefix('.')?.strip_suffix(".part").map(|of| of.split_once('.').map_or(number(of), |(n, pid)| number(n) && number(pid)));
        matches!(beside, "" | ".files" | ".lower") || piece().unwrap_or(false)
    } else {
        rest.strip_prefix("tgz").is_some_and(|beside| beside.is_empty() || BESIDE_PACK.contains(&beside))
    };
    (ours && is_pack_sync_id(id)).then_some(PACK_KEEP)
}

/// Archives packed for threads' sandboxes that their pack, pull or the
/// hub's clean-up left behind (a pack stopped by a signal it could not
/// answer, a machine too busy to run the clean-up): each untouched for
/// [`PACK_KEEP`] (what it wrote its folder down in, [`PACK_MANIFEST_KEEP`]), and never within [`Config::active_grace`], goes, in each thread's own folder for them
/// (`sandbox-packs/<thread>`) and in `.pill` of each thread's own folder,
/// where packs from before wrote them. A folder for archives of a thread
/// the node no longer has goes whole once untouched as long: no job runs
/// for a thread the node does not have. Never through a link, and nothing
/// else in those folders.
fn sweep_packs(data: &Path, store: &Store, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    let keep = PACK_KEEP.max(config.active_grace);
    if let Some(packs) = real_dir(data, pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR)
        && let Ok(entries) = std::fs::read_dir(&packs)
    {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let gone = ThreadId::parse(&name).is_ok_and(|thread| matches!(store.thread(&thread), Ok(None)));
            if gone {
                let measured = measure(&dir);
                if age(now, measured.newest) < keep || age(now, dir.symlink_metadata().and_then(|m| m.modified()).unwrap_or(now)) < keep {
                    continue;
                }
                if !mode.apply() {
                    swept.packs += 1;
                    swept.bytes += measured.bytes;
                    continue;
                }
                match std::fs::remove_dir_all(&dir) {
                    Ok(()) => {
                        swept.packs += 1;
                        swept.bytes += measured.bytes;
                    }
                    Err(err) => {
                        tracing::warn!(folder = %dir.display(), error = %err, "a gone thread's folder of archives could not be removed");
                        swept.errors += 1;
                    }
                }
                continue;
            }
            sweep_pack_files(&dir, keep, now, mode, swept);
        }
    }
    // Where packs from before wrote them: `.pill` in each thread's own folder.
    if let Some(threads) = real_dir(data, THREADS_DIR)
        && let Ok(entries) = std::fs::read_dir(&threads)
    {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(TRASH_PREFIX) {
                continue;
            }
            if let Some(dir) = real_dir(&threads, &format!("{name}/.pill")) {
                sweep_pack_files(&dir, keep, now, mode, swept);
            }
        }
    }
}

/// The files a pack wrote in `dir` untouched for `keep`, or as long as each is
/// kept ([`pack_file`]) where that is longer: removed as files
/// (a link as a link, never followed).
fn sweep_pack_files(dir: &Path, keep: Duration, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(keep) = pack_file(&name).map(|its| its.max(keep)) else { continue };
        let path = entry.path();
        let Ok(meta) = path.symlink_metadata() else { continue };
        if meta.is_dir() || age(now, meta.modified().unwrap_or(now)) < keep {
            continue;
        }
        if !mode.apply() {
            if name.ends_with(".tgz") {
                swept.packs += 1;
            }
            swept.bytes += meta.len();
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                if name.ends_with(".tgz") {
                    swept.packs += 1;
                }
                swept.bytes += meta.len();
            }
            Err(err) => {
                tracing::warn!(file = %path.display(), error = %err, "an archive left behind could not be removed");
                swept.errors += 1;
            }
        }
    }
}

// --- isolated threads' sessions ----------------------------------------------

/// The harness sessions kept of an isolated thread while it has no VM
/// (`crate::vm::sessions`), a folder for each: gone once kept for
/// [`Config::harness_keep`], as a session untouched is, where the thread is not here any
/// more, or keeps no session to resume: archived for
/// [`Config::archived_session_keep`], or open and idle for
/// [`Config::open_session_keep`]. Looked at again under the [`gate`], and set
/// aside there: a turn that gives them to a new VM comes before or finds none.
/// What is in them is the guest's: measured and removed, never followed or read.
fn sweep_vm_sessions(host: &impl Host, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    let Some(kept) = real_dir(host.data(), &format!("vm/{}", crate::vm::SESSIONS_DIR)) else { return };
    let Ok(entries) = std::fs::read_dir(&kept) else { return };
    let store = host.store();
    let let_go = |thread: &ThreadId| match store.thread(thread) {
        Ok(None) => true,
        Ok(Some(row)) => match store.archived_at(thread) {
            Ok(Some(at)) => millis_age(now, at) >= config.archived_session_keep && !host.followed(thread) && settled(host, &row),
            Ok(None) => !config.open_session_keep.is_zero() && open_still_idle(host, thread, config.open_session_keep, now),
            Err(_) => false,
        },
        Err(_) => false,
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(thread) = ThreadId::parse(&entry.file_name().to_string_lossy()) else { continue };
        if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) || !let_go(&thread) {
            continue;
        }
        let measured = measure(&dir);
        // By when they were put there, the folder's own time: those in it are the
        // guest's to set.
        let kept_at = dir.symlink_metadata().and_then(|meta| meta.modified()).unwrap_or(now);
        if age(now, kept_at) < config.harness_keep.max(config.active_grace) {
            continue;
        }
        let aside = {
            let _gate = gate();
            if !let_go(&thread) {
                continue;
            }
            if !mode.apply() {
                swept.sessions += 1;
                swept.bytes += measured.bytes;
                continue;
            }
            session_trash(host.data()).and_then(|trash| {
                let aside = trash.join(trash_name(&entry.file_name()));
                rename_path(&dir, &aside).map(|()| aside)
            })
        };
        match aside.and_then(|aside| remove_path(&aside)) {
            Ok(()) => {
                swept.sessions += 1;
                swept.bytes += measured.bytes;
            }
            Err(err) => {
                tracing::warn!(%thread, error = %err, "the harness sessions kept of an isolated thread could not be removed: the next sweep tries again");
                swept.errors += 1;
            }
        }
    }
}

// --- harnesses' own logs -----------------------------------------------------

/// The folders, under `homes/`, where a harness writes logs of its own: one
/// file per process, named for no session (google's CLI's
/// `acp-server-<time>-<pid>.log`, which holds the prompts' text). Nothing
/// takes them but [`sweep_harness_logs`] and a thread's purge
/// ([`purge_harness_logs`]); everything in them is a log. Codex's and Codex
/// Security's (`log/`, linked from every mode's home to the shared one's:
/// `codex-tui.log`, which every process of theirs appends to) as well.
pub const HARNESS_LOGS: [&str; 3] = ["antigravity/.gemini/antigravity-cli/log", "codex/log", "codex-security/log"];

// --- Codex's scratch ---------------------------------------------------------

/// The homes, under `homes/`, of the harnesses that keep Codex's scratch
/// ([`sweep_codex_scratch`]).
const CODEX_HOMES: [&str; 2] = ["codex", "codex-security"];

/// What Codex leaves in its homes beside its sessions and logs, kept
/// bounded: its snapshots of the shell's environment
/// (`shell_snapshots/<session>.*`, in the shared home every mode's home
/// links), and each mode's own scratch (`.modes/<mode>/tmp/*`, with each
/// process's `tmp/arg0/<folder>` one by one).
///
/// A shell snapshot goes once untouched for [`Config::harness_keep`] (as a
/// session does), never one named for a session a thread here would resume
/// (`resumable`; none goes when that is not known). A scratch entry goes
/// once nothing in it was written for [`Config::empty_dir_keep`] and no
/// process holds the lock Codex keeps in it (`.lock`, as its own clean-up
/// asks). Never within [`Config::active_grace`], never through a link (a
/// link in one is removed as a link), and nothing else in those homes: not
/// their settings, sign-ins, databases or sessions.
fn sweep_codex_scratch(data: &Path, config: &Config, now: SystemTime, mode: SweepMode, resumable: Option<&HashSet<String>>, swept: &mut Swept) {
    let homes = crate::harness_tools::HOMES;
    let snapshot_keep = config.harness_keep.max(config.active_grace);
    let scratch_keep = config.empty_dir_keep.max(config.active_grace);
    for home in CODEX_HOMES {
        if let Some(resumable) = resumable
            && let Some(dir) = real_dir(data, &format!("{homes}/{home}/shell_snapshots"))
            && let Ok(entries) = std::fs::read_dir(&dir)
        {
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = path.symlink_metadata() else { continue };
                if meta.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if session_of(&name).is_some_and(|session| resumable.contains(session)) || age(now, meta.modified().unwrap_or(now)) < snapshot_keep {
                    continue;
                }
                take_scratch(&path, meta.len(), mode, swept);
            }
        }
        let Some(modes) = real_dir(data, &format!("{homes}/{home}/{}", crate::settings::MODE_HOMES)) else { continue };
        let Ok(modes) = std::fs::read_dir(&modes) else { continue };
        for run_mode in modes.flatten() {
            // A mode's home reached through a link is not looked in.
            if !run_mode.path().symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                continue;
            }
            let Some(tmp) = real_dir(&run_mode.path(), "tmp") else { continue };
            let Ok(entries) = std::fs::read_dir(&tmp) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                // Each process's own folder in `arg0`, one by one.
                if entry.file_name() == "arg0" && path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                    let Ok(inside) = std::fs::read_dir(&path) else { continue };
                    for one in inside.flatten() {
                        take_scratch_if_quiet(&one.path(), scratch_keep, now, mode, swept);
                    }
                    continue;
                }
                take_scratch_if_quiet(&path, scratch_keep, now, mode, swept);
            }
        }
    }
}

/// A scratch entry of Codex's taken once nothing in it was written for
/// `keep` and no process holds its `.lock` ([`lock_held`]).
fn take_scratch_if_quiet(path: &Path, keep: Duration, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    let Ok(meta) = path.symlink_metadata() else { return };
    let measured = measure(path);
    if age(now, measured.newest) < keep {
        return;
    }
    if meta.is_dir() && lock_held(&path.join(".lock")) {
        return;
    }
    take_scratch(path, measured.bytes, mode, swept);
}

/// A scratch file or folder removed (a link as a link), counted with the
/// harnesses' logs.
fn take_scratch(path: &Path, bytes: u64, mode: SweepMode, swept: &mut Swept) {
    if !mode.apply() {
        swept.logs += 1;
        swept.bytes += bytes;
        return;
    }
    match remove_path(path) {
        Ok(()) => {
            swept.logs += 1;
            swept.bytes += bytes;
        }
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "Codex's scratch could not be removed");
            swept.errors += 1;
        }
    }
}

/// Whether a process holds the lock on the file at `path` (one that is not
/// there is held by none; one that cannot be opened or asked is held).
/// The lock is the one Codex takes, [`std::fs::File::try_lock`].
fn lock_held(path: &Path) -> bool {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return false,
        Err(_) => return true,
    };
    if file.try_lock().is_err() {
        return true;
    }
    let _ = file.unlock();
    false
}

/// Logs a purge ([`purge_harness_logs`]) found written within the grace by a
/// process that may still be running, or failed to remove: the sweep takes
/// each as soon as it is unwritten for [`Config::active_grace`], whatever
/// its age or the cap. Kept
/// for this run of the node alone: after a restart, the keep and the cap
/// bound them as any other log.
static PURGED_LOGS: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

fn purged_logs() -> MutexGuard<'static, HashSet<PathBuf>> {
    PURGED_LOGS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The logs in a harness's log folder, with their bytes and when each was
/// last written, and the folders found in it. A log is a file, or a link
/// (removed as a link, never followed); never a folder, a pipe, a socket or
/// a device, whatever its name.
fn list_logs(dir: &Path, now: SystemTime) -> (Vec<(PathBuf, u64, SystemTime)>, Vec<PathBuf>) {
    let (mut logs, mut folders) = (Vec::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(dir) else { return (logs, folders) };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = path.symlink_metadata() else { continue };
        if meta.is_file() || meta.file_type().is_symlink() {
            logs.push((path, meta.len(), meta.modified().unwrap_or(now)));
        } else if meta.is_dir() {
            folders.push(path);
        }
    }
    (logs, folders)
}

/// Whether `path` was written within `grace` of `now`, looked at again.
fn written_within(path: &Path, grace: Duration, now: SystemTime) -> bool {
    path.symlink_metadata().ok().and_then(|meta| meta.modified().ok()).is_some_and(|at| age(now, at) < grace)
}

/// Each harness's own logs ([`HARNESS_LOGS`]): every file untouched for
/// [`Config::harness_log_keep`] goes, then the oldest while the folder is
/// past [`Config::harness_log_max_bytes`], and any a purge noted
/// ([`PURGED_LOGS`]) once untouched for the grace. Never a file written within
/// [`Config::active_grace`] (a process still writing it), never a folder in
/// it (each said in [`Swept::log_folders`]), never a pipe, socket or device,
/// and never through a link: a folder reached through one is not looked
/// in, and a link in it goes as a link. A folder left past its cap is said
/// in [`Swept::logs_over_cap`].
fn sweep_harness_logs(data: &Path, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept) {
    sweep_harness_logs_with(data, config, now, mode, swept, &mut |_| {});
}

/// [`sweep_harness_logs`], with `between` run on each log it would take
/// after the folder is listed and before the log is looked at again and
/// removed: a test's seam for a log written, or removed, meanwhile.
fn sweep_harness_logs_with(data: &Path, config: &Config, now: SystemTime, mode: SweepMode, swept: &mut Swept, between: &mut dyn FnMut(&Path)) {
    let homes = crate::harness_tools::HOMES;
    let capped = config.harness_log_max_bytes > 0;
    for rel in HARNESS_LOGS {
        let Some(dir) = real_dir(data, &format!("{homes}/{rel}")) else { continue };
        let (mut logs, folders) = list_logs(&dir, now);
        swept.log_folders.extend(folders);
        let mut total: u64 = logs.iter().map(|(_, bytes, _)| bytes).sum();
        // Oldest first: the cap takes from the front.
        logs.sort_by_key(|(_, _, at)| *at);
        let (mut recent, mut left) = (0u64, 0u64);
        for (path, bytes, at) in logs {
            let old = age(now, at);
            if old < config.active_grace {
                recent += bytes;
                continue;
            }
            let purged = purged_logs().contains(&path);
            if !purged && old < config.harness_log_keep && !(capped && total > config.harness_log_max_bytes) {
                continue;
            }
            between(&path);
            // Written since it was looked at: kept.
            if written_within(&path, config.active_grace, now) {
                recent += bytes;
                continue;
            }
            if !mode.apply() {
                total = total.saturating_sub(bytes);
                swept.logs += 1;
                swept.bytes += bytes;
                continue;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    total = total.saturating_sub(bytes);
                    swept.logs += 1;
                    swept.bytes += bytes;
                }
                // Gone meanwhile: no longer counts against the cap.
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => total = total.saturating_sub(bytes),
                Err(err) => {
                    tracing::warn!(file = %path.display(), error = %err, "a harness's log could not be removed");
                    swept.errors += 1;
                    left += bytes;
                    continue;
                }
            }
            purged_logs().remove(&path);
        }
        if capped && total > config.harness_log_max_bytes {
            swept.logs_over_cap.push(LogsOverCap { folder: rel, total_bytes: total, over_bytes: total - config.harness_log_max_bytes, recent_bytes: recent, left_bytes: left });
        }
    }
    if mode.apply() {
        purged_logs().retain(|path| path.symlink_metadata().is_ok());
    }
}

/// The process a harness's log is named for: google's CLI's
/// `acp-server-<time>-<pid>.log`. None for any other name.
fn log_pid(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    let (time, pid) = name.strip_prefix("acp-server-")?.strip_suffix(".log")?.rsplit_once('-')?;
    if time.is_empty() || !pid.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    pid.parse().ok().filter(|pid| *pid > 0)
}

/// Whether a process `pid` runs on this machine (one not ours counts); one
/// that cannot be told does.
#[cfg(unix)]
fn process_running(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else { return true };
    // SAFETY: signal 0 only asks whether the process is there.
    (unsafe { libc::kill(pid, 0) == 0 }) || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

#[cfg(not(unix))]
fn process_running(_pid: u32) -> bool {
    true
}

/// A purge's share of the harnesses' own logs ([`HARNESS_LOGS`]). They are
/// named for a process, never for a thread or a session, so which hold the
/// purged thread's prompts cannot be told: what can go of all of them goes.
///
/// The invariant: a log goes only once unwritten for the grace, or named
/// for a process that no longer runs. One not written within `grace` goes now, whatever its age or the cap (the
/// sweep's own test of a log no process writes). One written within it goes
/// now only if named for a process (`acp-server-<time>-<pid>.log`) that no
/// longer runs (`running`), as the purged thread's own does once its
/// processes are ended ([`purge_one`]); the CLI is the node's own child, so
/// its pid is the node's to look up, and a pid running again (reused), or
/// that cannot be told, keeps the log. Any other is never touched now:
/// noted ([`PURGED_LOGS`]), the sweep takes it once unwritten for the grace,
/// so another thread's process writing its log is never disturbed. Never a
/// folder, a pipe, a socket or a device, and never through a link.
fn purge_harness_logs(data: &Path, grace: Duration, now: SystemTime, swept: &mut Swept, running: &dyn Fn(u32) -> bool) {
    let homes = crate::harness_tools::HOMES;
    for rel in HARNESS_LOGS {
        let Some(dir) = real_dir(data, &format!("{homes}/{rel}")) else { continue };
        let (logs, _) = list_logs(&dir, now);
        for (path, bytes, at) in logs {
            let quiet = age(now, at) >= grace && !written_within(&path, grace, now);
            if !quiet && log_pid(&path).is_none_or(running) {
                purged_logs().insert(path);
                continue;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    swept.logs += 1;
                    swept.bytes += bytes;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    tracing::warn!(file = %path.display(), error = %err, "a harness's log could not be removed for a retention purge: the sweep takes it");
                    swept.errors += 1;
                    purged_logs().insert(path);
                    continue;
                }
            }
            purged_logs().remove(&path);
        }
    }
}

/// A removed thread's folder of archives packed for its sandboxes, whole:
/// nothing in it is anything but those.
fn remove_packs(data: &Path, thread: &ThreadId, swept: &mut Swept) {
    let Some(dir) = real_dir(data, &format!("{}/{}", pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR, thread.as_str())) else { return };
    let bytes = measure(&dir).bytes;
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => swept.bytes += bytes,
        Err(err) => {
            tracing::warn!(%thread, folder = %dir.display(), error = %err, "a removed thread's folder of archives could not be removed: the sweep tries again");
            swept.errors += 1;
        }
    }
}

// --- a removed thread --------------------------------------------------------

/// Take at once what a removed thread leaves: its harness sessions no other
/// thread shares (what they used read first), its chat in the engine with
/// its journal, the pictures stored for its chats, its own folder (only when `tree_gone`: its worktree went,
/// or it had none; never one holding a repository or worked in by another
/// thread), and its rows here. Its processes are ended before. Done again
/// for a thread already removed, it takes whatever is left. One removal at
/// a time ([`REMOVE_LOCK`]).
pub fn remove_thread(host: &impl Host, thread: &ThreadId, row: Option<&ThreadRow>, tree_gone: bool) -> Swept {
    // Before the gate, never under it (see [`REMOVE_LOCK`]).
    let _one_at_a_time = remove_lock();
    let mut swept = Swept::default();
    let store = host.store();
    let sessions = store.sessions_of_thread(thread).unwrap_or_else(|err| {
        tracing::warn!(%thread, error = %err, "a removed thread's sessions could not be read: they are left for the sweep");
        swept.errors += 1;
        Vec::new()
    });
    if !sessions.is_empty() {
        // Another thread here that would resume one of them (it went on
        // from it) keeps it.
        let others: HashSet<String> = match store.thread_chats() {
            Ok(rows) => rows.iter().filter(|(other, _)| other != thread).filter_map(|(_, chat)| host.resume_session(chat)).collect(),
            Err(err) => {
                tracing::warn!(%thread, error = %err, "the other threads could not be read: a removed thread's sessions are left for the sweep");
                swept.errors += 1;
                return finish_removal(host, thread, row, tree_gone, swept);
            }
        };
        let placed = host.placed();
        let mut flushed: HashMap<String, bool> = HashMap::new();
        for (harness, session) in sessions {
            if others.contains(&session) {
                continue;
            }
            let units: Vec<Unit> = session_units(host.data(), &harness, &session).into_iter().filter(|unit| !unit.linked && !is_placed(unit, &placed)).collect();
            if units.is_empty() {
                continue;
            }
            if !*flushed.entry(harness.clone()).or_insert_with(|| host.flush_usage(&harness)) {
                tracing::warn!(%thread, %harness, "usage could not be read: a removed thread's sessions are left for the sweep");
                swept.errors += 1;
                continue;
            }
            for unit in &units {
                remove_unit(unit, &mut swept);
            }
        }
    }
    finish_removal(host, thread, row, tree_gone, swept)
}

/// Remove the pictures (and visuals) the engine stored for `thread`'s chats:
/// its own, each of its slots' (a draining slot, NH-3, runs in one of its
/// own) and those it has left since ([`Store::chats_of_thread`]). Under
/// [`gate`] (its caller's), before the thread's rows go, and before the doc
/// of any of these chats does: a file stored before its name had its chat is
/// found by the doc alone. The docs and journals of the chats go too, but
/// for `row`'s own in a purge ([`BusyChat::Leave`]), its caller's to take,
/// and for all of them in a removal ([`BusyChat::Take`]), whose caller
/// deletes the chats this says no other thread uses. `busy` and the rest:
/// see [`take_images`].
fn purge_thread_images(host: &impl Host, thread: &ThreadId, row: Option<&ThreadRow>, busy: BusyChat, swept: &mut Swept) -> BTreeSet<String> {
    let store = host.store();
    // What the caller takes the doc of whatever becomes of its pictures.
    let own = row.map(|row| row.chat.as_str()).filter(|_| busy == BusyChat::Leave);
    let mut chats: BTreeSet<String> = row.map(|row| row.chat.clone()).into_iter().collect();
    match store.harness_sessions(thread) {
        Ok(slots) => chats.extend(slots.into_iter().map(|slot| slot.chat_id)),
        Err(err) => {
            tracing::warn!(%thread, error = %err, "a thread's slots could not be read: their chats are looked for among those it has run in");
            swept.errors += 1;
        }
    }
    match store.chats_of_thread(thread) {
        Ok(ran_in) => chats.extend(ran_in),
        Err(err) => {
            // Which they are is not known: all are owed, but for those
            // found all the same and taken below.
            tracing::warn!(%thread, error = %err, "the chats a thread has run in could not be read: what is kept of them is tried again later");
            swept.errors += 1;
            if let Err(err) = store.owe_thread_purge(thread, own) {
                tracing::warn!(%thread, error = %err, "what is still to go of a thread's chats could not be noted: it is left");
                swept.errors += 1;
            }
        }
    }
    let wanted = chats
        .into_iter()
        .filter(|chat| !chat.is_empty())
        .map(|chat| {
            let what = if own == Some(chat.as_str()) { Store::OWED_IMAGES } else { Store::OWED_ALL };
            (thread.clone(), chat, what)
        })
        .collect();
    take_images(host, wanted, busy, swept)
}

/// What [`take_images`] does with a chat still at work. It is owed either
/// way: it may store more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BusyChat {
    /// Leaves all of it until it is done: its thread goes on.
    Leave,
    /// Takes the pictures there are now, and leaves the docs and journals to
    /// its caller: its thread is removed, and its processes were to have
    /// ended before.
    Take,
}

/// Remove what is asked ([`Store::OWED_IMAGES`], [`Store::OWED_DOC`]) of
/// each chat of `wanted`, for the thread beside it: its pictures first, with
/// one look through the engine's folder, then its doc and journal
/// ([`BusyChat`]). Never those of a chat another thread here runs or ran in:
/// at work or not, `thread` owes nothing of it any more, and they go with
/// the other's, which `thread` no longer holds back once it has left the
/// chat ([`Store::leave_images_to_others`]). One that cannot be told apart
/// from that, whose pictures could not all be removed, or that is still at
/// work (`busy`) is noted as owed, for [`retry_owed_images`]. So is one
/// asked for its doc that a follower still reads ([`held_for_follow`]), with
/// nothing of it taken: its thread goes on in it, and each try would take
/// what it stored since. Pictures that fail never hold the doc back: the
/// files it alone names are kept for the retry first
/// ([`Store::remember_untagged_media`]). One that no thread or slot runs in
/// any more ([`none_runs_in`]) is deleted from the engine whole before its
/// row here goes, though its pictures alone were asked: the thread's removal
/// would no longer find it. The chats no other thread uses that were taken.
/// Under [`gate`].
fn take_images(host: &impl Host, wanted: Vec<(ThreadId, String, u8)>, busy: BusyChat, swept: &mut Swept) -> BTreeSet<String> {
    let store = host.store();
    let mut free: BTreeMap<String, Vec<(ThreadId, u8)>> = BTreeMap::new();
    let mut at_work: BTreeSet<String> = BTreeSet::new();
    let mut owed: Vec<(ThreadId, String, u8)> = Vec::new();
    for (thread, chat, what) in wanted {
        match store.other_thread_uses_chat(&thread, &chat) {
            Ok(false) => {
                // Asked once, before anything is taken, for all of it: one
                // done by then stores no more, and one done only since keeps
                // its doc for the files it alone names.
                if host.busy(&chat) {
                    match busy {
                        BusyChat::Leave => {
                            tracing::info!(%thread, %chat, "a thread's chat is at work: what is kept of it goes once it is not");
                            owed.push((thread, chat, what));
                            continue;
                        }
                        BusyChat::Take => {
                            tracing::info!(%thread, %chat, "a removed thread's chat is at work: its pictures go now, and any it stores yet once it is not");
                            at_work.insert(chat.clone());
                        }
                    }
                }
                free.entry(chat).or_default().push((thread, what));
            }
            Ok(true) => {
                tracing::info!(%thread, %chat, "another thread runs in a thread's chat: what is kept of it is left");
                if let Err(err) = store.leave_images_to_others(&thread, &chat) {
                    tracing::warn!(%thread, %chat, error = %err, "that a shared chat's pictures are not a thread's to take could not be noted");
                    swept.errors += 1;
                }
            }
            Err(err) => {
                tracing::warn!(%thread, %chat, error = %err, "whether another thread runs in a chat could not be read: what is kept of it is left for now");
                swept.errors += 1;
                owed.push((thread, chat, what));
            }
        }
    }
    if busy == BusyChat::Leave {
        free.retain(|chat, threads| {
            let doc_asked = threads.iter().any(|(_, what)| what & Store::OWED_DOC != 0);
            let held = doc_asked && held_for_follow(host, chat, threads);
            if held {
                owed.extend(threads.drain(..).map(|(thread, what)| (thread, chat.clone(), what)));
            }
            !held
        });
    }
    let taken: BTreeSet<String> = free.keys().cloned().collect();
    let purged = if free.is_empty() { BTreeMap::new() } else { host.purge_chats_images(&free.keys().map(String::as_str).collect::<Vec<_>>()) };
    for (chat, threads) in free {
        let went = purged.get(&chat).copied().unwrap_or_default();
        swept.images += went.files;
        swept.bytes += went.bytes;
        swept.errors += went.errors;
        // Its doc may go though its pictures did not, here or by the caller,
        // and though the look below fails: what it alone names is kept for
        // the retry first.
        if went.errors != 0
            && let Err(err) = store.remember_untagged_media(&chat, &host.doc_untagged_media(&chat))
        {
            tracing::warn!(%chat, error = %err, "the files a chat's doc alone names could not be kept for the retry");
            swept.errors += 1;
        }
        // Looked at as late as can be. A removal's caller deletes it anyway.
        let left = match busy {
            BusyChat::Take => true,
            BusyChat::Leave => match none_runs_in(store, &chat, &threads) {
                Ok(left) => left,
                Err(err) => {
                    tracing::warn!(%chat, error = %err, "whether a thread still runs in a chat could not be read: the rest of it is left for now");
                    swept.errors += 1;
                    owed.extend(threads.into_iter().map(|(thread, what)| (thread, chat.clone(), what)));
                    continue;
                }
            },
        };
        let doc_asked = threads.iter().any(|(_, what)| what & Store::OWED_DOC != 0);
        if busy == BusyChat::Leave && (doc_asked || (left && went.errors == 0)) {
            take_doc(host, &chat, left, swept);
        }
        // What its dropped docs named is gone with the rest.
        if went.errors == 0
            && !at_work.contains(&chat)
            && let Err(err) = store.forget_untagged_media(&chat)
        {
            tracing::warn!(%chat, error = %err, "the list of a chat's files that went could not be let go of");
            swept.errors += 1;
        }
        for (thread, what) in threads {
            if at_work.contains(&chat) {
                owed.push((thread, chat.clone(), what));
                continue;
            }
            let noted = if went.errors == 0 && left {
                store.images_purged(&thread, &chat)
            } else if went.errors == 0 {
                // Its row stays though the thread leaves the chat only now:
                // the engine's is there still, for a later purge or removal.
                store.clear_owed(&thread, &chat, Store::OWED_ALL)
            } else {
                // Its doc went, or goes next by the caller: never again for
                // the pictures' sake, which would take what came since.
                swept.images_owed += 1;
                store.owe_images(&thread, &chat).and_then(|()| store.clear_owed_doc(&thread, &chat))
            };
            if let Err(err) = noted {
                tracing::warn!(%thread, %chat, error = %err, "what went of a chat, and what is still to go, could not be noted");
                swept.errors += 1;
            }
        }
    }
    for (thread, chat, what) in &owed {
        let noted = if what & Store::OWED_DOC != 0 { store.owe_chat_purge(thread, chat) } else { store.owe_images(thread, chat) };
        if let Err(err) = noted {
            tracing::warn!(%thread, %chat, error = %err, "what is still to go of a chat could not be noted: it is left");
            swept.errors += 1;
        }
    }
    swept.images_owed += owed.len();
    taken
}

/// Whether one of `threads` runs in `chat` now with a follower still reading
/// its journal for the hub (it was taken up again since it was owed). Under
/// [`gate`], which a follower takes as it starts: none does until it is let
/// go.
fn held_for_follow(host: &impl Host, chat: &str, threads: &[(ThreadId, u8)]) -> bool {
    threads.iter().any(|(thread, _)| {
        // One whose row cannot be read may run in it.
        let may_run_in_it = match host.store().thread(thread) {
            Ok(Some(row)) => row.chat == chat,
            Ok(None) => false,
            Err(_) => true,
        };
        let held = may_run_in_it && host.followed(thread);
        if held {
            tracing::info!(%thread, %chat, "a chat's journal is still read for the hub: what is owed of it goes once it is not");
        }
        held
    })
}

/// Whether `chat`, which `threads` and no other thread ran in, is done with:
/// all of them are removed (a removal that could not tell whose it was left
/// it), or none runs in it any more, in its own chat or a slot's. A thread
/// never goes back to such a chat: it moves only to a new one, or to one a
/// slot of its names.
fn none_runs_in(store: &Store, chat: &str, threads: &[(ThreadId, u8)]) -> anyhow::Result<bool> {
    Ok(threads.iter().all(|(thread, _)| matches!(store.thread(thread), Ok(None))) || !store.has_thread_or_slot_chat(chat)?)
}

/// Take the engine's doc and the journal of an idle chat no other thread
/// ran in, held by no follower ([`held_for_follow`]). One `left` for good
/// ([`none_runs_in`]) goes from the engine whole, its row too, which keeps
/// its title, its session and the start of its last message. Of any other
/// the row stays, that start of a message taken off it. Under [`gate`].
fn take_doc(host: &impl Host, chat: &str, left: bool, swept: &mut Swept) {
    let had_journal = host.journals().is_some_and(|dir| dir.join(format!("{chat}.jsonl")).symlink_metadata().is_ok());
    if left {
        host.delete_chat(chat);
    } else {
        host.purge_chat_doc(chat);
        host.forget_message_preview(chat);
        host.discard_journal(chat);
    }
    if had_journal {
        swept.journals += 1;
    }
}

/// Try again at what a purge or a removal could not take of a chat, its
/// pictures or all of it ([`Store::owed_chats`]): `thread`'s, or every
/// thread's. Those of a chat at work, or that fail again, stay owed; those
/// of a chat another thread runs in are left to it, owed no longer. Takes
/// the [`gate`], only when any are owed. How many chats it took from,
/// pictures there or not.
pub fn retry_owed_images(host: &impl Host, thread: Option<&ThreadId>, swept: &mut Swept) -> usize {
    let owed = || host.store().owed_chats(thread);
    let looked = match owed() {
        Ok(owed) if owed.is_empty() => return 0,
        Ok(_) => {
            let _gate = gate();
            // Again under it: a purge may have taken them meanwhile.
            owed().map(|owed| take_images(host, owed, BusyChat::Leave, swept).len())
        }
        Err(err) => Err(err),
    };
    looked.unwrap_or_else(|err| {
        tracing::warn!(error = %err, "what is still to go of threads' chats could not be read: tried again later");
        swept.errors += 1;
        0
    })
}

/// [`retry_owed_images`] on this node, said in its log when it came to
/// anything. It reads and removes files: never on the async runtime.
pub fn retry_owed_images_on(node: &Arc<Node>, thread: Option<&ThreadId>) -> Swept {
    let mut swept = Swept::default();
    let chats = retry_owed_images(&NodeHost(node.clone()), thread, &mut swept);
    // A chat with no picture left may still have lost its doc and journal.
    if chats > 0 || swept.errors > 0 {
        tracing::info!(thread = thread.map(ThreadId::as_str), chats, journals = swept.journals, images = swept.images, images_owed = owed_if_any(&swept), bytes = swept.bytes, errors = swept.errors, "what a purge had left of chats was tried again");
    }
    swept
}

/// The chats still owed their pictures' removal, for a log line: none said
/// when there are none.
pub(crate) fn owed_if_any(swept: &Swept) -> Option<usize> {
    (swept.images_owed > 0).then_some(swept.images_owed)
}

/// The threads whose owed pictures a watcher tries again
/// ([`defer_images`]); true once asked for again since its last try began.
static IMAGES_DEFERRED: LazyLock<Mutex<HashMap<ThreadId, bool>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn images_deferred() -> MutexGuard<'static, HashMap<ThreadId, bool>> {
    IMAGES_DEFERRED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`defer_images`], when any of `thread`'s are owed (or that cannot be
/// read).
pub(crate) fn defer_owed_images(node: &Arc<Node>, thread: &ThreadId) {
    if !node.store().images_owed(Some(thread)).is_ok_and(|owed| owed.is_empty()) {
        defer_images(node, thread);
    }
}

/// Tries again at `thread`'s owed pictures until none is left to try, every
/// [`IMAGES_LOOK_EVERY`] while a chat of its is at work, after a [`Backoff`]
/// when a try fails, for at most [`DEFER_FOR`]: one watcher a thread. What is
/// left then (or by the node stopping) is each sweep's
/// ([`sweep_with_mode`]).
fn defer_images(node: &Arc<Node>, thread: &ThreadId) {
    if let Some(again) = images_deferred().insert(thread.clone(), true) {
        // Watched already: that watcher tries once more for this.
        tracing::debug!(%thread, again, "a thread's pictures are tried again already");
        return;
    }
    let (node, thread) = (node.clone(), thread.clone());
    tokio::spawn(async move {
        let until = tokio::time::Instant::now() + DEFER_FOR;
        let mut backoff = Backoff::default();
        let mut wait = IMAGES_LOOK_EVERY;
        loop {
            tokio::time::sleep(wait).await;
            if let Some(again) = images_deferred().get_mut(&thread) {
                *again = false;
            }
            let (on, of) = (node.clone(), thread.clone());
            let tried = tokio::task::spawn_blocking(move || retry_owed_images_on(&on, Some(&of))).await;
            let failed = !tried.as_ref().is_ok_and(|swept| swept.errors == 0);
            let done = tried.is_ok_and(|swept| swept.errors == 0 && swept.images_owed == 0);
            let late = tokio::time::Instant::now() >= until;
            {
                let mut deferred = images_deferred();
                if late || (done && !deferred.get(&thread).copied().unwrap_or_default()) {
                    deferred.remove(&thread);
                    if !done {
                        tracing::warn!(%thread, "a thread's pictures could not go for a day: left to the sweep");
                    }
                    return;
                }
            }
            wait = if failed {
                backoff.wait()
            } else {
                backoff.reset();
                IMAGES_LOOK_EVERY
            };
        }
    });
}

/// The engine leaves the pictures of a deleted chat to the node when a
/// thread here runs or ran in it (or that cannot be read): they go by
/// [`take_images`]'s rules, never as the engine sees the chat deleted.
pub fn keep_threads_pictures(node: &Arc<Node>) {
    let of = Arc::downgrade(node);
    node.engine.keep_pictures(move |chat| of.upgrade().is_none_or(|node| node.store().names_chat(chat).unwrap_or(true)));
}

/// The rest of [`remove_thread`]: its chats, its own folder, its rows.
fn finish_removal(host: &impl Host, thread: &ThreadId, row: Option<&ThreadRow>, tree_gone: bool, mut swept: Swept) -> Swept {
    let store = host.store();
    // Its pictures first, while the docs that name some of them are there.
    // Whose chats they are is looked at, and they are taken, in one hold.
    // One still at work (its stop failed) is owed what it stores yet.
    let chats = {
        let _gate = gate();
        purge_thread_images(host, thread, row, BusyChat::Take, &mut swept)
    };
    // Then every chat it ran in that no other thread uses, its slots' (a
    // draining slot, NH-3, runs in one of its own) and those it has left
    // since too, before its rows are forgotten below.
    for chat in &chats {
        let had_journal = host.journals().is_some_and(|dir| dir.join(format!("{chat}.jsonl")).symlink_metadata().is_ok());
        host.delete_chat(chat);
        if had_journal {
            swept.journals += 1;
        }
    }
    remove_packs(host.data(), thread, &mut swept);
    if tree_gone && let Some(threads) = real_dir(host.data(), THREADS_DIR) {
        let dir = threads.join(thread.as_str());
        let is_dir = dir.symlink_metadata().is_ok_and(|meta| meta.is_dir());
        // Another thread working in it or under it keeps it. When the
        // threads cannot be read it is kept too: no row names it once this
        // removal ends, so the sweep takes it later if no thread does.
        let worked_in = is_dir
            && others_work_in(store, host.data(), thread).unwrap_or_else(|err| {
                tracing::warn!(%thread, error = %err, "the other threads could not be read: a removed thread's folder is left for the sweep");
                swept.errors += 1;
                true
            });
        if is_dir && !worked_in {
            let measured = measure_dir(&dir);
            if measured.git {
                tracing::info!(%thread, folder = %dir.display(), "a removed thread's folder holds a repository, or a folder that cannot be read: kept");
            } else {
                take_dir(&threads, &dir, measured.bytes, SweepMode::Apply, || true, &mut swept);
            }
        }
    }
    if let Err(err) = store.forget_thread(thread) {
        tracing::warn!(%thread, error = %err, "a removed thread's rows could not be forgotten");
        swept.errors += 1;
    }
    swept
}

// --- a retention purge ------------------------------------------------------

/// What a thread's purge did ([`purge_sessions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purge {
    /// Its harness sessions and run journal are gone, or it had none here.
    Done,
    /// A turn or live work is running: nothing was taken.
    Busy,
}

/// Threads whose purge waits for their turn or live work to end, each
/// with a watcher of its own ([`purge_thread_sessions`]), by its
/// generation: a rotation that purged it first supersedes it
/// ([`purge_before_rotation`]), and a watcher of a generation gone never
/// purges (it would take the fresh session the hub was told of).
static DEFERRED: LazyLock<Mutex<HashMap<ThreadId, u64>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static DEFERRED_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Whether `thread` waits for a deferred purge.
pub fn is_deferred(thread: &ThreadId) -> bool {
    DEFERRED.lock().unwrap_or_else(PoisonError::into_inner).contains_key(thread)
}

/// Whether the deferred purge of `thread` of `generation` still stands.
pub fn deferred_stands(thread: &ThreadId, generation: u64) -> bool {
    DEFERRED.lock().unwrap_or_else(PoisonError::into_inner).get(thread) == Some(&generation)
}

/// A purge deferred for `thread`, by a new watcher: its generation, or
/// none when one already watches it.
pub(crate) fn defer_entry(thread: &ThreadId) -> Option<u64> {
    let mut deferred = DEFERRED.lock().unwrap_or_else(PoisonError::into_inner);
    if deferred.contains_key(thread) {
        return None;
    }
    let generation = DEFERRED_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    deferred.insert(thread.clone(), generation);
    Some(generation)
}

/// What a deferred purge came to as its thread's session rotated
/// ([`purge_before_rotation`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotationPurge {
    /// A turn or live work runs: nothing taken, the rotation waits (the
    /// hub sends its fresh session again).
    Busy,
    /// Its sessions, the engine's copy and the pieces kept to send again
    /// are gone, and the deferred purge is done. `journal_owed`: a
    /// follower still reads its journal for the hub, so the journal goes
    /// once it is done ([`defer_journal`]).
    Done { journal_owed: bool },
}

/// The hub starts `thread` on a fresh session ([`crate::drive::rotate_session`])
/// while a purge of it is deferred: its old sessions are purged here, on
/// its line, under [`gate`], before the fresh one starts, and the deferred
/// purge is done (its watcher stops, and never takes the new session).
/// Only live work holds it back ([`RotationPurge::Busy`]): a follower still
/// reading the journal of the turn just ended never does (the fresh
/// session must not wait on it, or a turn would run on the old one); the
/// journal alone is left to it and goes once it is done. None when no
/// purge is deferred.
pub fn purge_before_rotation(host: &impl Host, thread: &ThreadId, row: &ThreadRow) -> Option<RotationPurge> {
    if !is_deferred(thread) {
        return None;
    }
    let _gate = gate();
    if host.busy(&row.chat) {
        return Some(RotationPurge::Busy);
    }
    let (swept, pieces) = take_sessions(host, thread, row);
    let journal_owed = host.followed(thread);
    if !journal_owed {
        host.discard_journal(&row.chat);
    }
    DEFERRED.lock().unwrap_or_else(PoisonError::into_inner).remove(thread);
    tracing::info!(%thread, sessions = swept.sessions, logs = swept.logs, images = swept.images, images_owed = owed_if_any(&swept), bytes = swept.bytes, errors = swept.errors, pieces, journal_owed, "a deferred retention purge was done as its session rotated");
    Some(RotationPurge::Done { journal_owed })
}

/// [`purge_before_rotation`] on this node: a journal still followed goes
/// once it is not ([`defer_journal`]), and pictures still owed are tried
/// again ([`defer_images`]).
pub(crate) fn purge_before_rotation_on(node: &Arc<Node>, row: &ThreadRow) -> Option<RotationPurge> {
    let done = purge_before_rotation(&NodeHost(node.clone()), &row.thread, row);
    if done == Some(RotationPurge::Done { journal_owed: true }) {
        defer_journal(node, row.thread.clone());
    }
    if matches!(done, Some(RotationPurge::Done { .. })) {
        defer_owed_images(node, &row.thread);
    }
    done
}

/// Discards `thread`'s journal once no turn or live work runs and no
/// follower reads it ([`purge_before_rotation`]): the journal alone, never
/// its sessions, the engine's copy or a fresh session, so nothing the hub
/// was told of its opening changes. Looked at every [`DEFER_LOOK_EVERY`],
/// for at most [`DEFER_FOR`].
fn defer_journal(node: &Arc<Node>, thread: ThreadId) {
    let node = node.clone();
    tokio::spawn(async move {
        let host = NodeHost(node.clone());
        let until = tokio::time::Instant::now() + DEFER_FOR;
        while tokio::time::Instant::now() < until {
            let chat = match node.store().thread(&thread) {
                Ok(Some(row)) => row.chat,
                Ok(None) => return,
                Err(_) => {
                    tokio::time::sleep(DEFER_LOOK_EVERY).await;
                    continue;
                }
            };
            {
                let _gate = gate();
                if !host.busy(&chat) && !host.followed(&thread) {
                    host.discard_journal(&chat);
                    tracing::info!(%thread, "a purged thread's journal went once its follower was done");
                    return;
                }
            }
            tokio::time::sleep(DEFER_LOOK_EVERY).await;
        }
        tracing::warn!(%thread, "a purged thread's journal was followed for a day: left");
    });
}

/// How long a deferred purge ([`defer`]) waits for its thread to go idle
/// before it leaves the purge to the hub's fresh session.
const DEFER_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// How often a deferred purge looks again whatever the engine says: a
/// background shell's end, say, wakes no watcher of its state.
const DEFER_LOOK_EVERY: Duration = Duration::from_secs(30);
/// How often a thread's owed pictures are tried again ([`defer_images`]):
/// [`DEFER_LOOK_EVERY`], but soon in this crate's tests, which wait for it.
const IMAGES_LOOK_EVERY: Duration = if cfg!(test) { Duration::from_millis(100) } else { DEFER_LOOK_EVERY };
/// How long a purge waits for its thread's line of orders
/// ([`crate::drive::purge_on_line`]) before it is answered deferred: the
/// hub waits a minute at most for the answer to the whole of
/// `IntegrationOp::PurgeThreadSessions`.
const LINE_WAIT: Duration = Duration::from_secs(20);

/// The waits between a deferred purge's tries that failed: from
/// [`Backoff::FIRST`], doubled each time, never past [`Backoff::MOST`];
/// back to the first once a try gets through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff(Duration);

impl Default for Backoff {
    fn default() -> Self {
        Backoff(Self::FIRST)
    }
}

impl Backoff {
    pub const FIRST: Duration = Duration::from_secs(5);
    pub const MOST: Duration = Duration::from_secs(5 * 60);

    /// The wait before the next try, the one after it doubled.
    pub fn wait(&mut self) -> Duration {
        let now = self.0;
        self.0 = (self.0 * 2).min(Self::MOST);
        now
    }

    pub fn reset(&mut self) {
        self.0 = Self::FIRST;
    }
}

/// Takes at once what `thread` has said to its harnesses, for a
/// retention-bound integration whose data must go: its harness sessions no
/// other thread here would resume (what they used read first), its run
/// journal, the engine's own copy of its conversation (each tool call's
/// input and output summary in it, which the engine would otherwise replay
/// into the fresh session), the pictures stored for its chats
/// ([`purge_thread_images`]), the same copy and journal of each other chat
/// it ran in (a slot's; one it has left goes whole), the pieces the hub
/// acknowledged that the node keeps to send again, and the notes of ended
/// background work its next turn and the node's next start were to tell
/// ([`Store::forget_retained`]). Its row, its
/// folder and its worktree stay, and so does its chat's row in the engine,
/// without the start of its last message ([`Host::forget_message_preview`]):
/// its next run starts a fresh session ([`purge_thread_sessions`] tells the
/// engine). Never while a turn or live work runs, nor while a follower
/// still reads its journal for the hub ([`Purge::Busy`]); under [`gate`],
/// which a follower takes as it starts, so none starts between the look
/// and the purge. A slot of its still at work never holds it back: its
/// pictures, doc and journal are owed, and go once it is done
/// ([`retry_owed_images`]).
pub fn purge_sessions(host: &impl Host, thread: &ThreadId, row: &ThreadRow) -> Purge {
    let _gate = gate();
    if host.busy(&row.chat) || host.followed(thread) {
        return Purge::Busy;
    }
    let (swept, pieces) = take_sessions(host, thread, row);
    host.discard_journal(&row.chat);
    tracing::info!(%thread, sessions = swept.sessions, logs = swept.logs, images = swept.images, images_owed = owed_if_any(&swept), bytes = swept.bytes, errors = swept.errors, pieces, "a thread's harness sessions were purged for an integration's retention policy");
    Purge::Done
}

/// What a purge takes of `thread` beside its own chat's journal, under
/// [`gate`] (its caller's): its harness sessions no other thread here would
/// resume (what they used read first), the pictures stored for its chats and
/// all that is kept of the others it ran in ([`purge_thread_images`]), then
/// the engine's own copy of its conversation, the harnesses' own logs that may hold its prompts ([`purge_harness_logs`]),
/// and the pieces the hub acknowledged that the node keeps to send again, with
/// the notes of ended background work still to be told. What
/// it swept, and how many pieces.
fn take_sessions(host: &impl Host, thread: &ThreadId, row: &ThreadRow) -> (Swept, usize) {
    let store = host.store();
    let sessions = store.sessions_of_thread(thread).unwrap_or_else(|err| {
        tracing::warn!(%thread, error = %err, "a purged thread's sessions could not be read");
        Vec::new()
    });
    let others: HashSet<String> = store.thread_chats().map(|rows| rows.iter().filter(|(other, _)| other != thread).filter_map(|(_, chat)| host.resume_session(chat)).collect()).unwrap_or_default();
    let placed = host.placed();
    let mut swept = Swept::default();
    let mut flushed: HashMap<String, bool> = HashMap::new();
    for (harness, session) in sessions {
        if others.contains(&session) {
            continue;
        }
        let units: Vec<Unit> = session_units(host.data(), &harness, &session).into_iter().filter(|unit| !unit.linked && !is_placed(unit, &placed)).collect();
        if units.is_empty() {
            continue;
        }
        // What it used is read before its files go; read or not, they go:
        // the provider's terms come first.
        if !*flushed.entry(harness.clone()).or_insert_with(|| host.flush_usage(&harness)) {
            tracing::warn!(%thread, %harness, "usage could not be read before a retention purge");
        }
        for unit in &units {
            remove_unit(unit, &mut swept);
        }
    }
    // The pictures while the docs that name some of them are there.
    let taken = purge_thread_images(host, thread, Some(row), BusyChat::Leave, &mut swept);
    // Its own chat's left for now (another thread's too, not known not to be,
    // or at work since the caller looked): the doc goes all the same, and what
    // it alone names is kept for whoever takes them.
    if !taken.contains(&row.chat)
        && let Err(err) = store.remember_untagged_media(&row.chat, &host.doc_untagged_media(&row.chat))
    {
        tracing::warn!(%thread, chat = %row.chat, error = %err, "the files a purged chat's doc alone names could not be kept for later");
        swept.errors += 1;
    }
    host.purge_chat_doc(&row.chat);
    // Its row stays, but quotes the doc just dropped: that goes with it,
    // whoever else runs there. No later try would: only pictures are owed.
    host.forget_message_preview(&row.chat);
    // Owed since an earlier purge, when a slot was at work in it: done now,
    // so no later try takes what a fresh session says in it.
    if let Err(err) = store.clear_owed_doc(thread, &row.chat) {
        tracing::warn!(%thread, chat = %row.chat, error = %err, "that a chat's doc is gone could not be noted: it is taken again later");
        swept.errors += 1;
    }
    purge_harness_logs(host.data(), Config::from_env().active_grace, SystemTime::now(), &mut swept, &process_running);
    let pieces = store.forget_retained(thread).unwrap_or_else(|err| {
        tracing::warn!(%thread, error = %err, "the pieces kept to send again, and its note of ended background work, could not be let go of for a retention purge");
        0
    });
    (swept, pieces)
}

/// [`IntegrationOp::PurgeThreadSessions`](pill_proto::integrations_exec::IntegrationOp::PurgeThreadSessions):
/// each thread here idle has its processes ended, its sessions and journal
/// purged ([`purge_sessions`]) and its next run started on a fresh session,
/// on its own line of orders, so no turn of it starts meanwhile
/// ([`crate::drive::purge_on_line`]); one busy (or whose line is held past
/// [`LINE_WAIT`]) is left running and purged once it is idle ([`defer`]).
/// A thread this node does not have has nothing here to purge.
pub async fn purge_thread_sessions(node: &Arc<Node>, threads: Vec<ThreadId>) -> pill_proto::integrations_exec::IntegrationResult {
    let (mut purged, mut deferred) = (Vec::new(), Vec::new());
    for thread in threads {
        match tokio::time::timeout(LINE_WAIT, crate::drive::purge_on_line(node, &thread, None)).await {
            Ok(Ok(Purge::Done)) => purged.push(thread),
            Ok(Ok(Purge::Busy)) => {
                defer(node, thread.clone());
                deferred.push(thread);
            }
            Ok(Err(err)) => {
                tracing::warn!(%thread, error = %err, "a thread's sessions could not be purged: deferred");
                defer(node, thread.clone());
                deferred.push(thread);
            }
            Err(_) => {
                tracing::info!(%thread, "a thread's line of orders is busy: its retention purge is deferred");
                defer(node, thread.clone());
                deferred.push(thread);
            }
        }
    }
    pill_proto::integrations_exec::IntegrationResult::ThreadSessionsPurged { purged, deferred }
}

/// Whether `chat` runs a turn or holds live work of any kind (a background
/// shell, an agent of its own, a wake turn due): never purged under it.
fn engine_busy(node: &Node, chat: &str) -> bool {
    node.engine.turn_running(chat) || node.engine.holds_work(chat) || node.engine.holds_model_work(chat)
}

/// One thread's purge, on its line of orders alone
/// ([`crate::drive::purge_on_line`]): every turn of it the hub starts, or
/// a steer begins, is on that line too, so none starts between the look
/// and the fresh session; the engine starts none of its own with no live
/// work. Its processes end first (a warm process parked between turns
/// holds nothing live), then it is looked at again, and under [`gate`]
/// ([`purge_sessions`]): a turn started meanwhile, or a follower still
/// reading its journal for the hub (one lasts a while after its process
/// ends), leaves it [`Purge::Busy`], with no fresh session, for [`defer`]
/// to try again.
pub(crate) async fn purge_one(node: &Arc<Node>, thread: &ThreadId) -> anyhow::Result<Purge> {
    let Some(row) = node.store().thread(thread)? else { return Ok(Purge::Done) };
    if engine_busy(node, &row.chat) {
        return Ok(Purge::Busy);
    }
    node.engine.end_processes(&row.chat).await?;
    crate::grants::forget_started(&row.chat);
    if engine_busy(node, &row.chat) {
        return Ok(Purge::Busy);
    }
    let done = purge_sessions(&NodeHost(node.clone()), thread, &row);
    if done == Purge::Done {
        defer_owed_images(node, thread);
        node.engine.start_fresh(&row.chat, &row.folder, &row.harness)?;
    }
    Ok(done)
}

/// Purges `thread` once its turn and live work end: one watcher a thread.
/// Woken by the engine's word that its state may have changed, and every
/// [`DEFER_LOOK_EVERY`] whatever it says (holding background work changes
/// without a word); a try that fails is tried again after a [`Backoff`].
/// Given up after [`DEFER_FOR`], said in the log: the hub's fresh session
/// is the fallback.
fn defer(node: &Arc<Node>, thread: ThreadId) {
    let Some(generation) = defer_entry(&thread) else { return };
    let node = node.clone();
    tokio::spawn(async move {
        let until = tokio::time::Instant::now() + DEFER_FOR;
        let mut backoff = Backoff::default();
        loop {
            if tokio::time::Instant::now() >= until {
                tracing::warn!(%thread, "a thread stayed busy for a day: its retention purge is left to the hub's fresh session");
                break;
            }
            // Done by a rotation since: the fresh session is never taken.
            if !deferred_stands(&thread, generation) {
                tracing::info!(%thread, "a deferred retention purge was done by its session's rotation");
                break;
            }
            let chat = match node.store().thread(&thread) {
                Ok(Some(row)) => row.chat,
                // Gone: what it had went with it.
                Ok(None) => break,
                Err(err) => {
                    tracing::warn!(%thread, error = %err, "a deferred retention purge could not read its thread: tried again");
                    tokio::time::sleep_until((tokio::time::Instant::now() + backoff.wait()).min(until)).await;
                    continue;
                }
            };
            let mut state = node.engine.watch_state(&chat);
            if !engine_busy(&node, &chat) {
                match crate::drive::purge_on_line(&node, &thread, Some(generation)).await {
                    Ok(Purge::Done) => {
                        tracing::info!(%thread, "a deferred retention purge is done");
                        break;
                    }
                    Ok(Purge::Busy) => backoff.reset(),
                    Err(err) => {
                        tracing::warn!(%thread, error = %err, "a deferred retention purge failed: tried again");
                        tokio::time::sleep_until((tokio::time::Instant::now() + backoff.wait()).min(until)).await;
                        continue;
                    }
                }
            }
            let look = (tokio::time::Instant::now() + DEFER_LOOK_EVERY).min(until);
            tokio::select! {
                changed = state.changed() => {
                    // No one says its state any more: looked at again at the next look.
                    if changed.is_err() {
                        tokio::time::sleep_until(look).await;
                    }
                }
                () = tokio::time::sleep_until(look) => {}
            }
        }
        let mut deferred = DEFERRED.lock().unwrap_or_else(PoisonError::into_inner);
        if deferred.get(&thread) == Some(&generation) {
            deferred.remove(&thread);
        }
    });
}

// --- what the node's folder holds, and a sweep asked for ---------------------

/// One harness's store of sessions ([`STORES`]), as [`measure_storage`]
/// finds it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HarnessStorage {
    pub harness: String,
    pub bytes: u64,
    pub sessions: usize,
    /// [`Config::harness_max_bytes`]; zero: no cap.
    pub cap_bytes: u64,
    pub over_cap_bytes: u64,
    /// Of `bytes`, what no sweep takes, and what one now would
    /// ([`StoreShare`]). None: could not be told (the sessions threads here
    /// would resume could not be read, or the node is stopped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaimable_bytes: Option<u64>,
}

/// What the node's folder holds, by kind, and what a sweep now would free
/// ([`measure_storage`]). Bytes are the files' own lengths, links never
/// followed (a placed copy, a hard link, is counted where each name is).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StorageBreakdown {
    /// When it was measured, in ms.
    pub measured_at: i64,
    pub total_bytes: u64,
    /// What a sweep now would free ([`SweepMode::DryRun`]): its bytes and
    /// the engine's docs'.
    pub reclaimable_bytes: u64,
    /// What the disk the folder is on has free for the node's user, and
    /// holds in all; zero where it cannot be told.
    pub disk_free_bytes: u64,
    pub disk_total_bytes: u64,
    /// The threads' own folders (`threads/`), their worktrees aside.
    pub threads_bytes: u64,
    pub thread_dirs: usize,
    /// The threads' worktrees (`threads/<id>/tree`).
    pub worktrees_bytes: u64,
    pub worktrees: usize,
    /// The engine's folder: its journals, docs, adapters and harnesses.
    pub engine_bytes: u64,
    /// The node's own file, with its write-ahead log.
    pub database_bytes: u64,
    /// Everything else: the harnesses' homes beside their sessions, packs
    /// for sandboxes, the homes apart made for threads, the node's own
    /// files.
    pub other_bytes: u64,
    pub harnesses: Vec<HarnessStorage>,
}

/// What a sweep took (or would), in short, to be said outside the node
/// ([`GcReport`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SweptSummary {
    pub journals: usize,
    pub sessions: usize,
    pub thread_dirs: usize,
    pub worktrees: usize,
    pub packs: usize,
    pub logs: usize,
    pub docs_pruned: usize,
    /// What went (or would): files, folders, sessions, worktrees.
    pub bytes: u64,
    /// What the engine's docs that went (or would) held.
    pub docs_bytes: u64,
    pub over_cap_bytes: u64,
    pub inbox_pruned: usize,
    pub pages_reclaimed: u64,
    pub docs_pages_reclaimed: u64,
    pub errors: usize,
}

impl From<&Swept> for SweptSummary {
    fn from(swept: &Swept) -> Self {
        SweptSummary {
            journals: swept.journals,
            sessions: swept.sessions,
            thread_dirs: swept.thread_dirs,
            worktrees: swept.worktrees,
            packs: swept.packs,
            logs: swept.logs,
            docs_pruned: swept.docs_pruned,
            bytes: swept.bytes,
            docs_bytes: swept.docs_bytes,
            over_cap_bytes: swept.over_cap_bytes,
            inbox_pruned: swept.inbox_pruned,
            pages_reclaimed: swept.pages_reclaimed,
            docs_pages_reclaimed: swept.docs_pages_reclaimed,
            errors: swept.errors,
        }
    }
}

/// What a sweep asked for ([`gc`]) came to: the sweep's (or, in a dry run,
/// what it would take), and the node's folder measured after it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GcReport {
    pub dry_run: bool,
    /// What it swept by.
    #[serde(default)]
    pub policy: GcPolicy,
    pub breakdown: StorageBreakdown,
    pub swept: SweptSummary,
    /// How it was done, where that is not by the running node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What a sweep asked for went by ([`GcReport`]): the keeps of its
/// [`Config`], in hours (`0`: off), and where they came from.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GcPolicy {
    /// Where the settings came from: the running node's own, the ones a
    /// stopped node kept ([`RETENTION_CONFIG_KEY`]), or defaults.
    pub source: String,
    /// The sweep runs on its own, on its schedule ([`Config::enabled`]); a
    /// sweep asked for runs either way.
    pub automatic: bool,
    pub harness_keep_hours: u64,
    pub harness_max_mb: u64,
    pub archived_session_keep_hours: u64,
    pub thread_dir_keep_hours: u64,
    pub worktree_keep_hours: u64,
    pub open_worktree_keep_hours: u64,
    pub open_empty_dir_keep_hours: u64,
    pub open_session_keep_hours: u64,
}

impl GcPolicy {
    fn of(config: &Config, source: &str) -> Self {
        GcPolicy {
            source: source.to_owned(),
            automatic: config.enabled,
            harness_keep_hours: keep_hours(config.harness_keep),
            harness_max_mb: config.harness_max_bytes / MIB,
            archived_session_keep_hours: keep_hours(config.archived_session_keep),
            thread_dir_keep_hours: keep_hours(config.thread_dir_keep),
            worktree_keep_hours: keep_hours(config.worktree_keep),
            open_worktree_keep_hours: keep_hours(config.open_worktree_keep),
            open_empty_dir_keep_hours: keep_hours(config.open_empty_dir_keep),
            open_session_keep_hours: keep_hours(config.open_session_keep),
        }
    }
}

/// What the node's folder holds, by kind ([`StorageBreakdown`]), with what
/// a sweep now would free: under [`single_flight`].
pub fn measure_storage(host: &impl Host, config: &Config, now: SystemTime) -> StorageBreakdown {
    let _flight = single_flight();
    measure_with(host, config, now).0
}

/// A sweep the member asked for (`dry_run`: only what it would take), then
/// the node's folder measured: under [`single_flight`], so it never runs
/// beside the sweep on its schedule. Asked of a node that is off
/// ([`Config::enabled`] false), it still runs: the member asked for it.
pub fn gc(host: &impl Host, config: &Config, now: SystemTime, dry_run: bool) -> GcReport {
    let _flight = single_flight();
    let swept = (!dry_run).then(|| sweep_with_mode(host, config, now, SweepMode::Apply));
    let (breakdown, would) = measure_with(host, config, now);
    GcReport { dry_run, policy: GcPolicy::of(config, "the running node's"), breakdown, swept: SweptSummary::from(swept.as_ref().unwrap_or(&would)), note: None }
}

/// [`measure_storage`] with the dry run's [`Swept`], not under the
/// single flight (its callers').
///
/// The engine's adapters (`engine/adapters/<name>/<version>/`) are counted
/// with the engine and never taken: which version its harnesses run is the
/// engine's own pin (the digest its harness crate trusts), not known here,
/// and an older one may be the one a binary rolled back to runs.
fn measure_with(host: &impl Host, config: &Config, now: SystemTime) -> (StorageBreakdown, Swept) {
    let would = sweep_with_mode(host, config, now, SweepMode::DryRun);
    let data = host.data();
    let mut breakdown = StorageBreakdown {
        measured_at: now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64),
        reclaimable_bytes: would.bytes + would.docs_bytes,
        ..StorageBreakdown::default()
    };
    (breakdown.disk_free_bytes, breakdown.disk_total_bytes) = disk_space(data);
    let mut homes_bytes = 0u64;
    let mut other = 0u64;
    if data.metadata().is_ok_and(|meta| meta.is_dir())
        && let Ok(entries) = std::fs::read_dir(data)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = path.symlink_metadata() else { continue };
            if name == THREADS_DIR && meta.is_dir() {
                measure_threads(&path, &mut breakdown);
            } else if name == "engine" && meta.is_dir() {
                breakdown.engine_bytes += measure(&path).bytes;
            } else if name == crate::harness_tools::HOMES && meta.is_dir() {
                homes_bytes += measure(&path).bytes;
            } else if name.starts_with("node.sqlite3") && meta.is_file() {
                breakdown.database_bytes += meta.len();
            } else {
                other += measure(&path).bytes;
            }
        }
    }
    let mut harnesses: BTreeMap<&'static str, HarnessStorage> = BTreeMap::new();
    for store in &STORES {
        let units = units(data, store);
        let held = harnesses.entry(store.harness).or_insert_with(|| HarnessStorage { harness: store.harness.to_owned(), cap_bytes: config.harness_max_bytes, ..HarnessStorage::default() });
        held.bytes += units.iter().map(|unit| unit.bytes).sum::<u64>();
        held.sessions += units.len();
    }
    let mut sessions_bytes = 0u64;
    for held in harnesses.values_mut() {
        if held.cap_bytes > 0 {
            held.over_cap_bytes = held.bytes.saturating_sub(held.cap_bytes);
        }
        // The dry run walked the store a moment before: held to what it
        // holds now, should a session have gone or shrunk between.
        if let Some(share) = would.shares.iter().find(|share| share.harness == held.harness) {
            let pinned = share.pinned_bytes.min(held.bytes);
            held.pinned_bytes = Some(pinned);
            held.reclaimable_bytes = Some(share.reclaimable_bytes.min(held.bytes - pinned));
        }
        sessions_bytes += held.bytes;
    }
    breakdown.harnesses = harnesses.into_values().filter(|held| held.sessions > 0 || held.bytes > 0).collect();
    breakdown.other_bytes = other + homes_bytes.saturating_sub(sessions_bytes);
    breakdown.total_bytes = breakdown.threads_bytes + breakdown.worktrees_bytes + breakdown.engine_bytes + breakdown.database_bytes + homes_bytes + other;
    (breakdown, would)
}

/// The threads' own folders, each thread's worktree (`tree`, a linked
/// worktree's `.git` file in it) counted apart.
fn measure_threads(threads: &Path, breakdown: &mut StorageBreakdown) {
    let Ok(entries) = std::fs::read_dir(threads) else { return };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(meta) = dir.symlink_metadata() else { continue };
        if !meta.is_dir() {
            breakdown.threads_bytes += if meta.is_file() { meta.len() } else { 0 };
            continue;
        }
        if !entry.file_name().to_string_lossy().starts_with(TRASH_PREFIX) {
            breakdown.thread_dirs += 1;
        }
        let Ok(inside) = std::fs::read_dir(&dir) else { continue };
        for one in inside.flatten() {
            let path = one.path();
            let worktree = one.file_name() == "tree" && path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) && path.join(".git").symlink_metadata().is_ok_and(|meta| meta.is_file());
            let bytes = measure(&path).bytes;
            if worktree {
                breakdown.worktrees += 1;
                breakdown.worktrees_bytes += bytes;
            } else {
                breakdown.threads_bytes += bytes;
            }
        }
    }
}

/// What the disk `path` is on has free for this user, and holds in all.
#[cfg(unix)]
fn disk_space(path: &Path) -> (u64, u64) {
    use std::os::unix::ffi::OsStrExt;
    let Ok(at) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return (0, 0) };
    // SAFETY: zeroed is a valid `statvfs` (plain integers), filled below.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `statvfs` reads the nul-ended path and writes only `stat`.
    if unsafe { libc::statvfs(at.as_ptr(), &mut stat) } != 0 {
        return (0, 0);
    }
    #[allow(clippy::useless_conversion)]
    let (block, free, total) = (u64::from(stat.f_frsize), u64::from(stat.f_bavail), u64::from(stat.f_blocks));
    (free.saturating_mul(block), total.saturating_mul(block))
}

#[cfg(not(unix))]
fn disk_space(_path: &Path) -> (u64, u64) {
    (0, 0)
}

/// A [`Host`] with no node running (`pill-node gc` while the node is
/// stopped, or a look beside one that answers no requests): the store
/// alone. Every thread the store says is followed (`live`) is taken as
/// followed; nothing is running, as no node is; there is no engine to ask
/// or to take anything through ([`Host::offline`]).
pub struct OfflineHost {
    data: PathBuf,
    store: Store,
    live: HashSet<ThreadId>,
}

impl OfflineHost {
    pub fn new(data: &Path, store: Store) -> anyhow::Result<Self> {
        let live = store.lifecycle_dirs()?.into_iter().filter(|row| row.live).map(|row| row.thread).collect();
        Ok(OfflineHost { data: data.to_path_buf(), store, live })
    }
}

impl Host for OfflineHost {
    fn data(&self) -> &Path {
        &self.data
    }
    fn journals(&self) -> Option<PathBuf> {
        None
    }
    fn store(&self) -> &Store {
        &self.store
    }
    fn placed(&self) -> HashSet<PathBuf> {
        HashSet::new()
    }
    fn followed(&self, thread: &ThreadId) -> bool {
        self.live.contains(thread)
    }
    fn busy(&self, _chat: &str) -> bool {
        false
    }
    fn discard_journal(&self, _chat: &str) {}
    fn purge_chat_doc(&self, _chat: &str) {}
    fn forget_message_preview(&self, _chat: &str) {}
    fn purge_chats_images(&self, _chats: &[&str]) -> BTreeMap<String, PurgedImages> {
        BTreeMap::new()
    }
    fn delete_chat(&self, _chat: &str) {}
    fn resume_session(&self, _chat: &str) -> Option<String> {
        None
    }
    fn journal_tail(&self, _chat: &str) -> Option<Option<u64>> {
        None
    }
    fn flush_usage(&self, _harness: &str) -> bool {
        false
    }
    fn doc_sizes(&self) -> anyhow::Result<Vec<(String, u64)>> {
        Ok(Vec::new())
    }
    fn doc_saved_at(&self, _doc: &str) -> Option<i64> {
        None
    }
    fn doc_pending_sync(&self, _doc: &str, _include_subagents: bool) -> bool {
        true
    }
    fn purge_chat_doc_if_idle(&self, _doc: &str, _include_subagents: bool) -> bool {
        false
    }
    fn maintain_docs_store(&self, _allow_conversion: bool) -> anyhow::Result<u64> {
        Ok(0)
    }
    fn is_warm_chat(&self, _chat: &str) -> bool {
        false
    }
    fn engine_idle(&self) -> bool {
        false
    }
    fn offline(&self) -> bool {
        true
    }
}

// --- `pill-node gc` ----------------------------------------------------------

/// The socket, in the node's folder, a running node answers `pill-node gc`
/// on ([`serve_gc_socket`]): its user's alone (`0600`, and a peer of
/// another user refused). One line of JSON asks (`{"dry_run": bool}`), one
/// line answers ([`GcReport`], or `{"error": "..."}`).
pub const GC_SOCKET: &str = "gc.sock";

/// What `pill-node gc` asks a running node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GcRequest {
    pub dry_run: bool,
}

/// How long a request's line is waited for, once connected.
#[cfg(unix)]
const GC_REQUEST_WAIT: Duration = Duration::from_secs(10);
/// How long `pill-node gc` waits for a running node's answer: a sweep over
/// a folder of hundreds of GiB walks it all.
#[cfg(unix)]
const GC_ANSWER_WAIT: Duration = Duration::from_secs(6 * HOUR);

pub const GC_USAGE: &str = "pill-node gc [--dry-run] [--json] [--dir <folder>]: takes what the node's threads left on its disk that the retention sweep may take, then says what the node's folder holds and the settings it went by. --dry-run takes nothing and says what would go; it never writes the node's file. --json prints the report as JSON. --dir names the node's folder (default: ${PILL_NODE_DATA:-$HOME/.pill/node}). The running node is asked first (through <folder>/gc.sock), and sweeps by its own settings. With no node answering, a dry run looks at the folder read-only, and a sweep holds the folder (node.lock: a node started meanwhile exits until it is done) and sweeps it here, leaving the journals, harness sessions and engine docs to the node; both go by the settings the node last ran with (kept in its file), with any PILL_NODE_* retention variable set here over them, or, where none were kept, by the defaults with the open-thread cleanup off";

/// The socket the running node answers `pill-node gc` on: made aside,
/// given to its user alone, then put in place (one left by a node before
/// replaced: this node holds the folder). Taken away as the node stops.
#[cfg(unix)]
fn serve_gc_socket(node: &Arc<Node>) {
    let path = node.shared.config.data.join(GC_SOCKET);
    let listener = match bind_gc_socket(&path) {
        Ok(listener) => listener,
        Err(err) => {
            tracing::warn!(socket = %path.display(), error = %err, "the socket `pill-node gc` asks the node on could not be made: `pill-node gc` cannot ask this node");
            return;
        }
    };
    let host = Arc::new(NodeHost(node.clone()));
    tokio::spawn(async move {
        let _socket = SocketFile(path);
        // By the settings the node holds when each request comes: its
        // member's taken over its environment's.
        let live = host.clone();
        serve_gc(listener, host, Arc::new(move || live_config(&live.0))).await;
    });
}

/// The socket at `path`, made aside, `0600`, then renamed into place.
#[cfg(unix)]
pub(crate) fn bind_gc_socket(path: &Path) -> std::io::Result<tokio::net::UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    let aside = path.with_file_name(format!(".{GC_SOCKET}.{}", std::process::id()));
    let _ = std::fs::remove_file(&aside);
    let listener = std::os::unix::net::UnixListener::bind(&aside)?;
    let placed = std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o600)).and_then(|()| std::fs::rename(&aside, path));
    if let Err(err) = placed {
        let _ = std::fs::remove_file(&aside);
        return Err(err);
    }
    listener.set_nonblocking(true)?;
    tokio::net::UnixListener::from_std(listener)
}

/// The socket's file, taken away when dropped.
#[cfg(unix)]
struct SocketFile(PathBuf);

#[cfg(unix)]
impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Answers each request on `listener` ([`answer_gc`]), each on its own:
/// their sweeps go one at a time ([`gc`]'s single flight).
#[cfg(unix)]
pub(crate) async fn serve_gc<H: Host + Send + Sync + 'static>(listener: tokio::net::UnixListener, host: Arc<H>, config: Arc<dyn Fn() -> Config + Send + Sync>) {
    // One request's sweep at a time from the socket: another asked
    // meanwhile is answered at once, never queued behind it.
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let (host, config, busy) = (host.clone(), config.clone(), busy.clone());
                tokio::spawn(async move {
                    if let Err(err) = answer_gc(stream, host, config(), busy).await {
                        tracing::warn!(error = %err, "a `pill-node gc` request could not be answered");
                    }
                });
            }
            Err(err) => {
                tracing::warn!(error = %err, "the `pill-node gc` socket could not take a request");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// One request: from a process of this node's user (or root) alone, one
/// line of [`GcRequest`], answered with one line of [`GcReport`] (or
/// `{"error": ...}`).
#[cfg(unix)]
async fn answer_gc<H: Host + Send + Sync + 'static>(stream: tokio::net::UnixStream, host: Arc<H>, config: Config, busy: Arc<std::sync::atomic::AtomicBool>) -> anyhow::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let peer = stream.peer_cred()?;
    // SAFETY: `geteuid` reads this process's id and cannot fail.
    let me = unsafe { libc::geteuid() };
    anyhow::ensure!(peer.uid() == me || peer.uid() == 0, "a process of another user (uid {}) asked: refused", peer.uid());
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    let mut reader = tokio::io::BufReader::new(read.take(4096));
    tokio::time::timeout(GC_REQUEST_WAIT, reader.read_line(&mut line)).await.map_err(|_| anyhow::anyhow!("no request within {GC_REQUEST_WAIT:?}"))??;
    use std::sync::atomic::Ordering;
    let request = serde_json::from_str::<GcRequest>(line.trim());
    let first = request.is_ok() && busy.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok();
    let release = first.then(|| Release(busy.clone()));
    let reply = match request {
        Ok(_) if !first => serde_json::json!({ "error": "a sweep `pill-node gc` asked for is already running: try again once it is done" }),
        Ok(GcRequest { dry_run }) => match tokio::task::spawn_blocking(move || gc(&*host, &config, SystemTime::now(), dry_run)).await {
            Ok(report) => {
                tracing::info!(dry_run, bytes = report.swept.bytes, worktrees = report.swept.worktrees, sessions = report.swept.sessions, thread_dirs = report.swept.thread_dirs, "a sweep `pill-node gc` asked for is done");
                serde_json::to_value(&report)?
            }
            Err(err) => serde_json::json!({ "error": format!("the sweep stopped: {err}") }),
        },
        Err(err) => serde_json::json!({ "error": format!("not a request `pill-node gc` makes ({{\"dry_run\": bool}}): {err}") }),
    };
    // Before the answer goes: whoever reads it may ask again at once.
    drop(release);

    let mut text = serde_json::to_string(&reply)?;
    text.push('\n');
    write.write_all(text.as_bytes()).await?;
    write.shutdown().await?;
    Ok(())
}

/// Lets the socket take another sweep once dropped ([`serve_gc`]).
#[cfg(unix)]
struct Release(Arc<std::sync::atomic::AtomicBool>);

#[cfg(unix)]
impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Asks the node running on the folder through its socket at `path`.
#[cfg(unix)]
pub fn ask_running_node(path: &Path, dry_run: bool) -> anyhow::Result<GcReport> {
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(path)?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    stream.set_read_timeout(Some(GC_ANSWER_WAIT))?;
    let mut ask = serde_json::to_string(&GcRequest { dry_run })?;
    ask.push('\n');
    stream.write_all(ask.as_bytes())?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    let value: serde_json::Value = serde_json::from_str(answer.trim()).map_err(|err| anyhow::anyhow!("the node's answer could not be read: {err}"))?;
    if let Some(error) = value.get("error").and_then(serde_json::Value::as_str) {
        anyhow::bail!("the node said: {error}");
    }
    Ok(serde_json::from_value(value)?)
}

#[cfg(not(unix))]
pub fn ask_running_node(_path: &Path, _dry_run: bool) -> anyhow::Result<GcReport> {
    anyhow::bail!("a running node is asked through a Unix socket, which this OS lacks")
}

/// `pill-node gc` on the node's folder `data`: the running node asked
/// ([`GC_SOCKET`]); else, the folder held (no node starts meanwhile), the
/// sweep run here ([`OfflineHost`]). A running node that cannot be asked
/// is looked at alone, read-only, for a dry run, and refused for a sweep.
pub fn gc_at(data: &Path, dry_run: bool) -> anyhow::Result<GcReport> {
    let file = data.join("node.sqlite3");
    anyhow::ensure!(file.is_file(), "no node's file at {}: is it the node's folder (--dir, PILL_NODE_DATA)?", file.display());
    // The running node first: it sweeps by its own settings.
    let asked = match ask_running_node(&data.join(GC_SOCKET), dry_run) {
        Ok(report) => return Ok(report),
        Err(err) => err,
    };
    if dry_run {
        // Read-only, and the folder not held: a node may start meanwhile.
        let store = Store::open_read_only(&file).map_err(|err| {
            anyhow::anyhow!("no node answered ({asked}), and its file could not be opened read-only ({err}); a dry run never writes the node's file: start the node and run this again, or run the sweep itself with the node stopped")
        })?;
        let (config, source) = offline_config(&store);
        let host = OfflineHost::new(data, store)?;
        let mut report = gc(&host, &config, SystemTime::now(), true);
        report.policy.source = source.to_owned();
        let running = lock_held(&data.join("node.lock"));
        report.note = Some(if running {
            format!("a node runs here, and could not be asked ({asked}): looked at read-only, without its journals, harness sessions and engine docs")
        } else {
            "the node is stopped: looked at read-only, its journals, harness sessions and engine docs left to it".to_owned()
        });
        return Ok(report);
    }
    let held = crate::process::hold_folder(data).map_err(|why| {
        anyhow::anyhow!("{why}, and it could not be asked to clean up ({asked}): stop pill-node and run this again, update pill-node, or run the cleanup from Settings → Places")
    })?;
    let store = Store::open(&file)?;
    let (config, source) = offline_config(&store);
    let host = OfflineHost::new(data, store)?;
    let mut report = gc(&host, &config, SystemTime::now(), false);
    report.policy.source = source.to_owned();
    report.note = Some("the node is stopped: the folder was held while it was swept (node.lock), its journals, harness sessions and engine docs left to it".to_owned());
    drop(host);
    drop(held);
    Ok(report)
}

/// What a stopped node is swept by: the settings it last ran with
/// ([`RETENTION_CONFIG_KEY`]), else the defaults with every open-thread
/// keep off; either with any retention variable set here over it. With
/// where they came from.
fn offline_config(store: &Store) -> (Config, &'static str) {
    let saved = store.meta(RETENTION_CONFIG_KEY).ok().flatten().and_then(|text| serde_json::from_str::<Config>(&text).ok());
    match saved {
        Some(saved) => (Config::over(saved, |name| std::env::var(name).ok()), "the stopped node's last settings"),
        None => {
            let base = Config { open_worktree_keep: Duration::ZERO, open_empty_dir_keep: Duration::ZERO, open_session_keep: Duration::ZERO, ..Config::default() };
            (Config::over(base, |name| std::env::var(name).ok()), "defaults, open-thread cleanup off (the node kept no settings)")
        }
    }
}

/// `pill-node gc [--dry-run] [--json] [--dir <folder>]` ([`GC_USAGE`]).
pub fn gc_cli(args: impl IntoIterator<Item = String>) -> anyhow::Result<()> {
    let (mut dry_run, mut json, mut dir) = (false, false, None::<PathBuf>);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" | "-n" => dry_run = true,
            "--json" => json = true,
            "--dir" => dir = Some(args.next().ok_or_else(|| anyhow::anyhow!("--dir takes a folder: {GC_USAGE}"))?.into()),
            "-h" | "--help" | "help" => {
                println!("{GC_USAGE}");
                return Ok(());
            }
            other => anyhow::bail!("unknown argument {other}: {GC_USAGE}"),
        }
    }
    let data = match dir {
        Some(dir) => dir,
        None => match std::env::var_os("PILL_NODE_DATA").filter(|data| !data.is_empty()) {
            Some(data) => PathBuf::from(data),
            None => PathBuf::from(std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("neither --dir, PILL_NODE_DATA nor HOME names the node's folder"))?).join(".pill").join("node"),
        },
    };
    // Warnings on standard error, the report alone on standard output.
    crate::stderr_log::warnings("gc");
    let report = gc_at(&data, dry_run)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", gc_summary(&report));
    }
    Ok(())
}

/// A report as `pill-node gc` prints it: one labelled row each.
pub fn gc_summary(report: &GcReport) -> String {
    use std::fmt::Write;
    let b = &report.breakdown;
    let s = &report.swept;
    let mut out = String::new();
    let row = |out: &mut String, label: &str, value: String| {
        let _ = writeln!(out, "{label:<14}{value}");
    };
    row(&mut out, "mode", if report.dry_run { "dry run (nothing taken)".to_owned() } else { "swept".to_owned() });
    let freed = format!(
        "{} · {} worktrees · {} sessions · {} folders · {} journals · {} logs · {} packs · {} docs",
        human_bytes(s.bytes + s.docs_bytes),
        s.worktrees,
        s.sessions,
        s.thread_dirs,
        s.journals,
        s.logs,
        s.packs,
        s.docs_pruned
    );
    row(&mut out, if report.dry_run { "would free" } else { "freed" }, freed);
    let p = &report.policy;
    let keep = |hours: u64| if hours == 0 { "off".to_owned() } else { format!("{hours}h") };
    row(
        &mut out,
        "policy",
        format!(
            "{} · automatic {} · sessions {} cap {} · archived: sessions {} folders {} worktrees {} · open: worktrees {} folders {} sessions {}",
            p.source,
            if p.automatic { "on" } else { "off" },
            keep(p.harness_keep_hours),
            if p.harness_max_mb == 0 { "none".to_owned() } else { format!("{} MiB", p.harness_max_mb) },
            keep(p.archived_session_keep_hours),
            keep(p.thread_dir_keep_hours),
            keep(p.worktree_keep_hours),
            keep(p.open_worktree_keep_hours),
            keep(p.open_empty_dir_keep_hours),
            keep(p.open_session_keep_hours),
        ),
    );
    row(&mut out, "used", human_bytes(b.total_bytes));
    row(&mut out, "reclaimable", human_bytes(b.reclaimable_bytes));
    if b.disk_total_bytes > 0 {
        row(&mut out, "disk free", format!("{} of {}", human_bytes(b.disk_free_bytes), human_bytes(b.disk_total_bytes)));
    }
    row(&mut out, "threads", format!("{} · {} folders", human_bytes(b.threads_bytes), b.thread_dirs));
    row(&mut out, "worktrees", format!("{} · {}", human_bytes(b.worktrees_bytes), b.worktrees));
    row(&mut out, "engine", human_bytes(b.engine_bytes));
    row(&mut out, "database", human_bytes(b.database_bytes));
    for harness in &b.harnesses {
        let cap = if harness.cap_bytes == 0 {
            "no cap".to_owned()
        } else if harness.over_cap_bytes > 0 {
            format!("cap {} · over {}", human_bytes(harness.cap_bytes), human_bytes(harness.over_cap_bytes))
        } else {
            format!("cap {}", human_bytes(harness.cap_bytes))
        };
        row(&mut out, &harness.harness, format!("{} · {} sessions · {cap}", human_bytes(harness.bytes), harness.sessions));
    }
    row(&mut out, "other", human_bytes(b.other_bytes));
    if s.errors > 0 {
        row(&mut out, "errors", s.errors.to_string());
    }
    if let Some(note) = &report.note {
        row(&mut out, "note", note.clone());
    }
    out
}

/// Bytes as people read them: `512 B`, `1.5 KiB`, `12.3 GiB`.
fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pack_tests {
    use super::*;

    fn row(thread: &ThreadId) -> ThreadRow {
        ThreadRow {
            thread: thread.clone(),
            chat: format!("chat-{thread}"),
            title: "t".into(),
            harness: "mock".into(),
            model: None,
            folder: "/w".into(),
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: pill_proto::wire::AskBefore::default(),
            effort: None,
            run_auth: None,
        }
    }

    /// Every name a pack, a pull or a manifest is written under is known, as
    /// the lines that write them name them; one only like them is not.
    #[test]
    fn only_the_names_packs_and_pulls_write_are_theirs() {
        let job = "job_01M97EWDP5QCEZDEZM20FGYDE1";
        let packs = [format!("sandbox-{job}.tgz"), format!("sandbox-{job}-2.tgz")];
        let pulls = [1, 2].map(|k| pill_proto::sandbox_jobs::pull_archive(job, k));
        for pack in &packs {
            for beside in ["", ".list", ".list.nul", ".list.err", ".list.bad", ".list.drop", ".list.lerr", ".list.look", ".list.tree", ".list.sum", ".mode"] {
                assert_eq!(pack_file(&format!("{pack}{beside}")), Some(PACK_KEEP), "{pack}{beside}");
            }
        }
        for pull in &pulls {
            for beside in ["", ".0.part", ".11.part", ".3.4242.part", ".files", ".lower"] {
                assert_eq!(pack_file(&format!("{pull}{beside}")), Some(PACK_KEEP), "{pull}{beside}");
            }
        }
        for manifest in [format!("pack-manifest-{job}-1.bin"), format!("pack-manifest-{job}-2.7.part"), "pack-manifest-p1.bin".to_owned()] {
            assert_eq!(pack_file(&manifest), Some(PACK_MANIFEST_KEEP), "{manifest}");
        }
        for other in [
            "sandbox-job_foo.tgz.bak",
            "sandbox-job_foo.tgz.list.bak",
            "sandbox-job_foo.tgz.0.part",
            "sandbox-job_foo.tgz.files",
            "sandbox-job_foo.tgz~",
            "sandbox-job_foo.pull.tgz.list",
            "sandbox-job_foo.pull.tgz.part",
            "sandbox-job_foo.pull.tgz.x.part",
            "sandbox-job_foo.pull.tgz.1.2.3.part",
            "sandbox-job_foo.pull.tgz.unpack.AbC123",
            "sandbox-job_foo.notes.tgz",
            "sandbox-job_foo notes.tgz",
            "sandbox-job_foo",
            "sandbox-job_.tgz",
            "my-sandbox-job_foo.tgz",
            "pack-manifest-notes.txt",
            "pack-manifest-notes",
            "pack-manifest-.bin",
            "pack-manifest-a.b.bin",
            "pack-manifest-p1.bin.bak",
            "pack-manifest-p1.part",
            "pack-manifest-p1.x.part",
            "notes.txt",
        ] {
            assert_eq!(pack_file(other), None, "{other}");
        }
    }

    /// Archives a pack left behind go once untouched past what a pack and
    /// its pull take, in each thread's own folder for them and where packs
    /// from before wrote them (`threads/<thread>/.pill`); younger ones, and
    /// anything else in those folders, stay. A gone thread's folder of
    /// archives goes whole; a link is never followed.
    #[test]
    fn archives_left_behind_go_after_an_hour() {
        let dir = std::env::temp_dir().join(format!("pill-retention-packs-{}", uuid::Uuid::new_v4()));
        let data = dir.join("node");
        std::fs::create_dir_all(&data).unwrap();
        let store = Store::open(&data.join("node.sqlite3")).unwrap();
        let mut ids = pill_proto::IdGen::new();
        let (mine, gone): (ThreadId, ThreadId) = (ids.id(1_700_000_000_000), ids.id(1_700_000_000_001));
        store.add_thread(&row(&mine)).unwrap();
        let packs = data.join(pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR);
        let write = |rel: String| {
            let at = data.join(rel);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, b"0123456789").unwrap();
            at
        };
        let left = write(format!("sandbox-packs/{mine}/sandbox-job_A.tgz"));
        let list = write(format!("sandbox-packs/{mine}/sandbox-job_A.tgz.list"));
        let other = write(format!("sandbox-packs/{mine}/notes.txt"));
        let like = [write(format!("sandbox-packs/{mine}/sandbox-job_A.tgz.bak")), write(format!("threads/{mine}/.pill/pack-manifest-notes.txt"))];
        let legacy = write(format!("threads/{mine}/.pill/sandbox-job_B.tgz"));
        let legacy_other = write(format!("threads/{mine}/.pill/state.json"));
        let of_gone = write(format!("sandbox-packs/{gone}/sandbox-job_C.tgz"));
        // A link to a folder outside: never followed.
        let outside = write("outside/sandbox-job_D.tgz".to_owned());
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.parent().unwrap(), packs.join("thr_01JD0000000000000000000009")).unwrap();

        // Young: all stay.
        let config = Config::default();
        let mut swept = Swept::default();
        sweep_packs(&data, &store, &config, SystemTime::now(), SweepMode::Apply, &mut swept);
        assert_eq!(swept, Swept::default());
        for kept in [&left, &list, &other, &legacy, &legacy_other, &of_gone, &outside] {
            assert!(kept.exists(), "{}", kept.display());
        }

        // Past the hour: the archives and their lists go, all else stays.
        let later = SystemTime::now() + PACK_KEEP + Duration::from_secs(60);
        // A grace set longer than the hour keeps them all, past the hour too.
        let graced = Config { active_grace: PACK_KEEP * 3, ..Config::default() }.floored();
        let mut swept = Swept::default();
        sweep_packs(&data, &store, &graced, later, SweepMode::Apply, &mut swept);
        assert_eq!(swept, Swept::default());
        for kept in [&left, &list, &other, &legacy, &legacy_other, &of_gone, &outside] {
            assert!(kept.exists(), "within the grace: {}", kept.display());
        }
        let mut swept = Swept::default();
        sweep_packs(&data, &store, &config, later, SweepMode::Apply, &mut swept);
        for taken in [&left, &list, &legacy, &of_gone] {
            assert!(!taken.exists(), "{}", taken.display());
        }
        for kept in [&other, &legacy_other, &outside] {
            assert!(kept.exists(), "{}", kept.display());
        }
        assert!(!packs.join(gone.as_str()).exists(), "a gone thread's folder goes whole");
        assert!(packs.join(mine.as_str()).is_dir(), "a thread's own folder stays");
        assert_eq!((swept.packs, swept.bytes, swept.errors), (3, 40, 0), "{swept:?}");

        // What its packs wrote their folders down in goes past its own time,
        // though the thread never packs again.
        let manifest = write(format!("sandbox-packs/{mine}/pack-manifest-job_A-1.bin"));
        let part = write(format!("sandbox-packs/{mine}/pack-manifest-job_A-2.7.part"));
        let mut swept = Swept::default();
        sweep_packs(&data, &store, &config, later, SweepMode::Apply, &mut swept);
        assert!(manifest.exists() && part.exists() && swept == Swept::default(), "{swept:?}");
        let later = SystemTime::now() + PACK_MANIFEST_KEEP + Duration::from_secs(60);
        sweep_packs(&data, &store, &Config { active_grace: PACK_MANIFEST_KEEP * 2, ..Config::default() }.floored(), later, SweepMode::Apply, &mut swept);
        assert!(manifest.exists() && swept == Swept::default(), "within the grace: {swept:?}");
        sweep_packs(&data, &store, &config, later, SweepMode::Apply, &mut swept);
        assert!(!manifest.exists() && !part.exists() && other.exists());
        assert!(like.iter().all(|at| at.exists()), "only named like a pack's: the member's");
        assert_eq!((swept.packs, swept.bytes, swept.errors), (0, 20, 0), "{swept:?}");

        // A removed thread's folder of archives goes with it.
        write(format!("sandbox-packs/{mine}/sandbox-job_E.tgz"));
        let mut swept = Swept::default();
        remove_packs(&data, &mine, &mut swept);
        assert!(!packs.join(mine.as_str()).exists());
        assert_eq!(swept.bytes, 30);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
