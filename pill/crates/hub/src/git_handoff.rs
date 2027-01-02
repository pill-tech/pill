//! Branch handoffs between a project's threads, wherever each runs (a
//! cloud sandbox, a Mac, a Linux node): `branch_publish`, `branch_fetch`,
//! `branch_list`, `branch_push` and `branch_delete`; and origin itself,
//! reached with the hub's key for threads that hold none: `git_remote_refs`,
//! `git_fetch` and `git_tag`.
//!
//! - **Published on the hub, never on `origin`.** A thread's committed
//!   branch is bundled on its own machine (`<base>..refs/heads/<branch>`,
//!   [`pill_proto::wire::GitBundleExport`]), read here in pieces of at most
//!   1 MiB, checked (its SHA-256, and that it carries the branch at the
//!   commit it says) and kept: `<data>/git_handoffs.sqlite3` describes each,
//!   `<data>/git-handoffs/<project>/<id>.bundle` (only the hub's user's,
//!   written whole then renamed) holds it, for [`TTL_MS`] (swept by
//!   `upkeep`), or less once those of its kind pass their budget:
//!   [`PUBLISHED_BUDGET_BYTES`] for the published ones,
//!   [`CHECKPOINT_BUDGET_BYTES`] for the hub's own checkpoints
//!   ([`Store::enforce_budget_for`]).
//! - **Fetched anywhere.** A handoff is found by its id, by its branch and
//!   commit (a full id or a unique prefix of 7 or more, as a merge note
//!   names one), or by its branch alone (the newest), and fetched onto
//!   `refs/pill/handoffs/<branch>` (or a ref the caller names) of the
//!   caller's own repository, never checked out unless asked: a reader
//!   fetches it safely.
//! - **Bridged for a shallow checkout.** A `--depth=1` sandbox whose
//!   history moved past a handoff's base lacks the base, and one cloned at
//!   the base lacks any older commit a merge in the branch needs (each
//!   `-<sha>` of the bundle's header, asked of the receiver). The hub keeps
//!   a bare cache of `origin` (`<data>/git-handoffs/cache/<project>/<hash>.git`)
//!   and sends the receiver a pack of the history up to every commit it
//!   lacks first ([`pill_git_handoff::Git::build_bridge_for`]), so the bundle
//!   verifies and `git diff <base>..<commit>` and `git merge-base` both work
//!   there. Past what one pack carries it is sent as several, to a machine
//!   that takes them ([`pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE`]).
//!   A base on a branch beside the checkout's, further from where they meet
//!   than a bridge carries, comes alone: the diff works, and a warning says
//!   the two histories are not joined. One joined to a side shallow root
//!   and not to the checkout's HEAD is warned of too.
//! - **Stacked on handoffs never pushed.** A handoff built on another of
//!   its project's and repository's that origin lacks (a fix round's delta)
//!   is bridged, pushed and tagged with those under it, down to origin
//!   ([`Store::stack_under`]: live ones alone, each bundle still the one
//!   published, at most [`HANDOFF_CHAIN_MOST`]), and a push or a tag names
//!   them (`stacked_on`). A fetch joins them to the
//!   cache in a private repository removed after
//!   ([`pill_git_handoff::Git::join_bundles`]), never in the cache itself.
//! - **Keys stay on the hub.** The cache is fetched, and `branch_push`
//!   pushes, with the project's Git account's key, through the one-shot
//!   askpass of [`pill_git_handoff`], for an address on that account's own
//!   forge alone (`crate::sandbox_git::same_origin`, through
//!   [`crate::sandbox_git::seeds_of`]). The address a thread's repository
//!   says is never fetched: it only picks one of the project's own. No key
//!   is ever sent to a machine or a sandbox, and every error is redacted.
//! - **Walls.** Every handoff is its project's: a thread sees, fetches and
//!   lists only its own project's, so none crosses a project or a sealed
//!   compartment. `branch_push` is the member's or the project's Hive's
//!   to any branch; every other thread of the project's that writes pushes
//!   a `wip/<slug>` branch (named as `pill/scripts/wip-push.sh` names one)
//!   or another unprotected branch it makes or its own line of work pushed
//!   through Pill (below; [`PushPolicy`], [`push_target`]). A Hive carrying
//!   a live routine's provenance (a routine's turn began or turns it) is
//!   held to the same; a routine's own thread and every thread under it,
//!   one held by a routine or on its turn, and one a routine under test
//!   began or turns push nothing. A worker's push is a fast-forward alone,
//!   never forced (a leased replace aside, below), and never over a branch
//!   another line of work pushed (the push ledger, [`Store::last_push`]).
//!   Its own line is the thread that pushed it, one it started or that
//!   started it (by origin, or as a helper or handoff), or work on its item
//!   held now; or, with a commit built on its last push (checked in the
//!   cache), work whose own item waits on its item once that closed, or
//!   the follow-up under the same outcome of its item once that closed
//!   (`continuation`), or, for a worker's push alone, work whose own
//!   item is tied to the same open pull request (`PrTie`: the head branch
//!   the forge read of it, or a finished item the Hive linked to the same
//!   PR thing), never while the item it was for is still owed. A thread
//!   holding no claim that moves on its own last push (a relay once its
//!   item closed) keeps that push's item in the ledger (`own_last_item`),
//!   so the item's follow-up or a takeover still finds its line; never the
//!   uncapped Hive or the member, nor a push that makes the branch again.
//!   A repository whose project set `no_ai_attribution`
//!   ([`pill_proto::RepoLink`]) takes no push (to any branch, by anyone)
//!   whose own commits carry an AI trailer, author or committer
//!   ([`pill_git_handoff::Git::no_ai_attribution`]): refused with each named
//!   and how to rewrite them, nothing pushed and nothing kept.
//! - **Never a history origin has replaced.** The cache keeps the commits
//!   of branches origin dropped or rewrote. So a handoff pushed or tagged is
//!   built on commits origin's branches reach now, every other one carried by
//!   itself or by the live handoffs it is stacked on, each held to the same
//!   and none bringing back a commit the cache holds and origin does not
//!   ([`pill_git_handoff::Git::import_bundle_chain`]), and shares its
//!   default branch's history, with no other joined to it by a merge
//!   ([`pill_git_handoff::Git::check_shares_history_with_default`]), whoever
//!   asks, a leased replace too; and a commit tagged by its id is on one of
//!   those branches ([`pill_git_handoff::Git::is_on_origin`]).
//! - **Any branch but a protected one.** A worker ([`PushPolicy::WipOnly`])
//!   pushes `wip/<slug>` and any other unprotected branch (`feat/*`,
//!   `fix/*`, ...): one it makes, or one its own line of work pushed
//!   through Pill (a worker's push of it followed as a `wip/<slug>`'s is,
//!   and a pull request an item it holds is tied to, built on its last
//!   push alone: `PrTie`); never one the Hive pushed last (uncapped), one
//!   from before the ledger kept who pushed but its own, one that is on
//!   origin already from elsewhere, nor `main`, a release, or origin's
//!   default branch (asked of origin,
//!   [`pill_git_handoff::is_protected_branch`]). The Hive pushes any branch,
//!   a protected one as a fast-forward alone.
//! - **Replaced or deleted: never a protected branch.** `branch_push` with
//!   `force_with_lease` replaces a rewritten branch, and `branch_delete`
//!   deletes one or a batch of up to [`DELETE_BATCH_MOST`]
//!   ([`rewrite_target`]): never `main`, a release, or origin's default
//!   branch (read from origin first, refused when it cannot be), the Hive's
//!   own call too; a batch with one such branch deletes nothing. Each is
//!   leased to the commit origin is at (`--force-with-lease=<ref>:<sha>`,
//!   checked by origin itself), never a bare force. A worker replaces or
//!   deletes only a branch its own line of work last pushed through Pill (a
//!   live ledger row, `owned_live`): never one pushed from elsewhere, nor
//!   one deleted since. Its lease is the commit it names, or else that
//!   push's own (a follow-up names that one, in full, or is refused), and
//!   stands on that push: the very commit or one built on it
//!   (`lease_on`). A deletion is kept in the ledger as a push to the
//!   all-zero commit ([`ZERO_OID`]), so the name is free for a fresh push
//!   again; so is a branch Pill sees gone from origin, pruned outside it (a
//!   deletion finding it absent, or `git_remote_refs` listing branches
//!   without it: [`forget_gone`]), so the line of work that pushed it never
//!   replaces or deletes one made again under its name.
//! - **Origin read, fetched and tagged.** `git_remote_refs` lists origin's
//!   default branch, branches and tags (a reader too); `git_fetch` brings a
//!   branch, tag or commit (by its full id) of origin into the thread's
//!   repository, bundled from the hub's cache and bridged as a handoff is,
//!   onto `refs/remotes/origin/<branch>`, `refs/tags/<tag>` or
//!   `refs/pill/handoffs/commits/<its first 12 hex>` (a node from before
//!   [`pill_proto::wire::GIT_FETCH_REFS_FEATURE`]: a branch onto
//!   `refs/pill/handoffs/origin/<branch>`, never a tag), never checked out
//!   for a reader; `git_tag` lists tags for a project's threads, and pushes
//!   (never over one origin has) or deletes (leased) one for the Hive alone,
//!   a repository's `no_ai_attribution` held on the commit and the message.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures_util::stream::{FuturesOrdered, FuturesUnordered, StreamExt as _};
use pill_git_handoff::{bridge_disk_said, check_lease, is_local_origin_url, is_past_bridge_bytes, is_protected_branch, is_protected_tag, named_branch, named_tag, origin_branch, pushable_tag, release_tag_refused, remove_packs_dir, sha256_file, unique_name, Auth, BaseCheck, BridgeLimits, BundleImport, Git, Joined, PushOptions, Remote, UnjoinedBridge, BRIDGE_COMMITS_MOST, DELETE_BATCH_MOST, DROPPED_PIN_TTL, JOINED_PREFIX, UNSHALLOW_COMMITS_MOST, ZERO_OID};
use pill_proto::wire::{
    check_commit_prefix, check_commit_sha, check_git_ref_name, check_handoff_target_ref, check_sha256_hex, git_url_without_credentials, needs_git_fetch_refs, GitBridge, GitBundleApply, GitBundleCheckBase, GitBundleExport, GitBundleReadPiece, GitBundleStagePiece, GitCheckpointBranch, GitCheckpointBranches, GitExportInfo, GitPayload, GitStageKind, HubFrame,
    NodeFrame, ToolSpec, ATTACHMENT_PIECE_MOST, GIT_CHECKPOINT_BRANCHES_MOST, GIT_CHECKPOINT_OMITTED_MOST, GIT_HANDOFF_BRIDGE_MOST, GIT_HANDOFF_BRIDGE_SINGLE_MOST, GIT_HANDOFF_BRIDGE_TOTAL_MOST, GIT_HANDOFF_BUNDLE_MOST, GIT_HANDOFF_INLINE_MOST, GIT_HANDOFF_KNOWN_COMMITS_MOST, GIT_HANDOFF_LEGACY_BUNDLE_MOST, GIT_HANDOFF_PREREQUISITES_MOST, GIT_HANDOFF_REF_PREFIX, GIT_HANDOFF_SHALLOW_ROOTS_MOST,
    GIT_STAGED_MOST_REFUSAL,
};
use pill_proto::{Actor, ItemId, NodeId, ProjectId, ThreadId};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use tokio::sync::Semaphore;

use crate::way_in::WayIn;

pub const PUBLISH: &str = "branch_publish";
pub const FETCH: &str = "branch_fetch";
pub const LIST: &str = "branch_list";
pub const PUSH: &str = "branch_push";
pub const DELETE: &str = "branch_delete";
pub const REMOTE_REFS: &str = "git_remote_refs";
pub const GIT_FETCH: &str = "git_fetch";
pub const GIT_TAG: &str = "git_tag";
/// The handoff and origin tools, as a thread is offered them.
pub const TOOLS: [&str; 8] = [PUBLISH, FETCH, LIST, PUSH, DELETE, REMOTE_REFS, GIT_FETCH, GIT_TAG];

/// The handoffs' database, in the hub's folder.
pub const DB_FILE: &str = "git_handoffs.sqlite3";
/// How long a handoff is kept: 14 days.
pub const TTL_MS: i64 = 14 * 24 * 60 * 60 * 1000;
// What origin drops is known for longer than any handoff kept by then is.
const _: () = assert!(DROPPED_PIN_TTL.as_millis() > TTL_MS as u128);
/// The most the published handoffs' bundles take on the hub's disk together:
/// 8 GiB. Past it, some go before their time ([`Store::enforce_budget_for`]),
/// never to make room for a checkpoint.
pub const PUBLISHED_BUDGET_BYTES: u64 = 8 << 30;
/// The most the hub's own checkpoints' bundles ([`Handoff::auto`]) take
/// together: 4 GiB of their own, never taken from the published ones.
pub const CHECKPOINT_BUDGET_BYTES: u64 = 4 << 30;
/// The most every kept bundle takes on the hub's disk together: 12 GiB.
pub const STORE_BUDGET_BYTES: u64 = PUBLISHED_BUDGET_BYTES + CHECKPOINT_BUDGET_BYTES;
const _: () = assert!(GIT_HANDOFF_BUNDLE_MOST <= PUBLISHED_BUDGET_BYTES);
const _: () = assert!(CHECKPOINT_BUNDLE_MOST <= CHECKPOINT_BUDGET_BYTES);
const _: () = assert!(STORE_BUDGET_BYTES == PUBLISHED_BUDGET_BYTES + CHECKPOINT_BUDGET_BYTES);
/// How long what a transfer or a git run left behind is kept: as long as a
/// node keeps what it is sent (its `STAGED_TTL`), for the packs of a bridge
/// still on their way.
const STALE: Duration = Duration::from_secs(2 * 60 * 60);
/// The most the hub's own copies of what it sends and reads take on disk
/// together ([`ScratchRoom`]): no bridge is split into several packs past it.
/// Two of the largest bridges (each asks for up to twice what it carries),
/// with two of the largest bundles beside them: a handoff's being published,
/// or the one commit a `git_fetch` carries, up to as much on a machine with
/// [`pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE`] ([`fetch_bundle_most`]).
const SCRATCH_MOST: u64 = 6 << 30;
const _: () = assert!(SCRATCH_MOST >= 2 * (2 * GIT_HANDOFF_BRIDGE_TOTAL_MOST + GIT_HANDOFF_BUNDLE_MOST));
/// How long a bridge about to be split waits for that room: its
/// repository's cache is held meanwhile.
const SCRATCH_WAIT: Duration = Duration::from_secs(60);
/// How often kept handoffs are swept.
pub const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);
/// How often a clean-up of a cache looks for a call that wants the cache
/// ([`clean_cache_up`]).
const CLEAN_UP_YIELDS: Duration = Duration::from_millis(50);
/// How long a machine may take to bundle, check or fetch a handoff.
const NODE_WAIT: Duration = Duration::from_secs(300);
/// A machine lets go of a bundle's piece its line did not take by then.
const _: () = assert!(NODE_WAIT.as_nanos() <= pill_proto::wire::GIT_BUNDLE_TTL.as_nanos(), "NODE_WAIT must not outlast GIT_BUNDLE_TTL");
/// How long a call that asks a machine (a publish, a fetch) is held at most,
/// under the 630 s a node waits for its answer (its `GIT_HANDOFF_WAIT` and
/// grace); less for a caller whose harness gives up on a tool sooner
/// ([`crate::call_hold`]: Antigravity, held 165 s). Counted from before its
/// caller is looked up, which has no limit of its own. One not done by then
/// is answered as still going on, and goes on ([`machine_flow`]).
const FLOW_WAIT: Duration = Duration::from_secs(570);
/// The largest file sent to a machine within the order that uses it: past
/// it, in pieces sized to its line ([`next_piece`]). Under
/// [`GIT_HANDOFF_INLINE_MOST`], which a node takes: an order holds up
/// whatever comes after it on the line until it is through.
const SEND_INLINE_MOST: u64 = 128 << 10;
const _: () = assert!(SEND_INLINE_MOST <= GIT_HANDOFF_INLINE_MOST);
/// The first piece of a file sent to a machine, and the smallest any is cut
/// to; the largest is [`ATTACHMENT_PIECE_MOST`].
const SEND_PIECE_FIRST: u64 = 128 << 10;
const SEND_PIECE_LEAST: u64 = 64 << 10;
/// A piece answered within the first is followed by one twice its size, one
/// that took longer than the second by one of half.
const SEND_PIECE_QUICK: Duration = Duration::from_secs(1);
const SEND_PIECE_SLOW: Duration = Duration::from_secs(2);
/// How long a machine may take to say whose checkout a folder is
/// ([`checkout_repo`]): a guess that only saves naming `repo`, so a machine
/// that does not answer never holds up the refusal that asks for it.
const ORIGIN_WAIT: Duration = Duration::from_secs(20);
/// How many pieces of a staged bundle are asked for at once
/// ([`read_pieces`]): up to 8 MiB on the way, whatever the bundle's size.
const READ_PIECES_WINDOW: usize = 8;
/// How many files of one fetch (a bridge's packs, and the bundle) are sent
/// to a machine at once ([`send_files`]), a piece of each on the way: up to
/// 4 MiB, whatever they add up to. Only once the line carries pieces of
/// [`ATTACHMENT_PIECE_MOST`]: a smaller one goes alone ([`send_file`]).
const SEND_FILES_AT_ONCE: u32 = 4;
/// How long a machine is given to let go of a bundle the hub gave up on.
const RELEASE_WAIT: Duration = Duration::from_secs(5);
/// How long the hub's git may take for one command (a first fetch of a
/// large `origin` into the cache).
const HUB_GIT_WAIT: Duration = Duration::from_secs(600);
/// How long one try at listing origin's refs may take: one small answer,
/// past the 15 s curl gives a stalled connection.
const REMOTE_REFS_ATTEMPT_WAIT: Duration = Duration::from_secs(20);
/// The most a listing of origin's refs takes with its tries again: with a
/// CLI's token waited on first (`git::TOKEN_WAIT`) and the push ledger's
/// `busy_timeout` twice, still under the 90 s the node waits for it (its
/// `GIT_REMOTE_REFS_WAIT` and grace), so the hub always answers first.
const REMOTE_REFS_TOTAL_WAIT: Duration = Duration::from_secs(45);
/// How often a listing that found no cache yet looks for one again while
/// another call holds that cache.
const COLD_CACHE_POLL: Duration = Duration::from_millis(50);
/// The most handoffs never pushed that one may be stacked on
/// ([`Store::stack_under`]).
pub const HANDOFF_CHAIN_MOST: usize = 16;
/// The most live handoffs looked at for one commit: those at it, and then
/// those of the branch that may carry it below their tip.
const HANDOFF_CHAIN_LOOKED_MOST: usize = 8;

/// How far [`Store::stack_under`] goes, the hub's cache held while it does:
/// refused past any of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StackLimits {
    /// The handoffs of one stack ([`HANDOFF_CHAIN_MOST`]), and what their
    /// bundles take together.
    pub handoffs: usize,
    pub bytes: u64,
    /// The bundles read to find it, whatever comes of them.
    pub read: usize,
    /// The commits looked for, one looked for again counted again: handoffs
    /// that need one another in a ring name each other in more ways than
    /// could ever be tried.
    pub sought: usize,
    /// How long bundles may be read and looked into.
    pub wait: Duration,
}

impl StackLimits {
    /// (A test's machine may be slow; what a test says of `wait` it gives.)
    const HUB: StackLimits = StackLimits { handoffs: HANDOFF_CHAIN_MOST, bytes: GIT_HANDOFF_BRIDGE_MOST, read: 64, sought: 1024, wait: Duration::from_secs(if cfg!(test) { 120 } else { 5 }) };
}

/// How many handoffs a list gives by default, and at most.
const LIST_DEFAULT: usize = 20;
const LIST_MOST: usize = 100;
/// How many of origin's refs `git_remote_refs` and `git_tag` list by
/// default, and at most.
const REFS_DEFAULT: usize = 200;
const REFS_MOST: usize = 1000;

/// Why a thread that is not its project's Hive is refused `branch_push`.
pub const PUSH_REFUSED: &str = "branch_push is for a project's threads: this thread may push no branch";
/// Why a thread that may push nothing is refused `branch_delete`.
pub const DELETE_REFUSED: &str = "branch_delete is for a project's threads: this thread may delete no branch";
/// Why a project's thread other than its Hive is refused a protected
/// branch.
pub const WIP_ONLY: &str = "this thread pushes wip/<slug> and other unprotected branches alone; main, master, trunk, develop, gh-pages, release branches and origin's default branch are the Hive's";
/// Why a thread that may push nothing is refused a tag's push or deletion,
/// and a thread other than the Hive too.
pub const TAG_REFUSED: &str = "git_tag pushes and deletes tags for the project's Hive alone";
/// Why a thread that may push nothing is refused a tag list.
pub const TAG_LIST_REFUSED: &str = "git_tag lists tags for a project's threads that push: this thread may push no branch, so it reads origin's tags with git_remote_refs (kind: tags)";
/// Why a contact's conversation is refused origin's refs.
const READ_REFUSED: &str = "origin's refs are read for a project's threads: never a contact's conversation";

// ------------------------------------------------------------------ store

/// One kept handoff.
#[derive(Clone, Debug, PartialEq)]
pub struct Handoff {
    pub id: String,
    pub project: String,
    pub repo: String,
    pub branch: String,
    pub commit: String,
    pub base_commit: String,
    pub base_ref: String,
    pub origin_url: Option<String>,
    pub source_thread: String,
    pub item: Option<String>,
    pub note: Option<String>,
    pub commit_count: u64,
    pub subjects: Vec<String>,
    pub files: Vec<String>,
    pub dirty: bool,
    pub bundle_bytes: u64,
    pub bundle_sha256: String,
    pub created_at: i64,
    pub expires_at: i64,
    /// Kept by the hub on its own, as a cloud sandbox slept or was let go
    /// ([`checkpoint_folder`]), not published by its thread: fetched by
    /// its id alone, never found by its branch or commit, and listed only
    /// when asked ([`Filter::include_auto`]).
    pub auto: bool,
}

impl Handoff {
    /// As a tool answers with it: the thread that published it and the item
    /// it is for named only when the caller sees each (`source_thread_seen`,
    /// `item_seen`, as [`Seen`] has them), else null.
    pub fn json(&self, source_thread_seen: bool, item_seen: bool) -> Value {
        json!({
            "handoff": self.id,
            "repo": self.repo,
            "branch": self.branch,
            "commit": self.commit,
            "base_commit": self.base_commit,
            "base_ref": self.base_ref,
            "commit_count": self.commit_count,
            "subjects": self.subjects,
            "files_changed": self.files,
            "dirty": self.dirty,
            "bundle_bytes": self.bundle_bytes,
            "source_thread": source_thread_seen.then_some(&self.source_thread),
            "item": self.item.as_deref().filter(|_| item_seen),
            "note": self.note,
            "created_at": self.created_at,
            "expires_at": self.expires_at,
            "auto": self.auto,
        })
    }
}

/// What a list is narrowed to.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub item: Option<String>,
    pub repo: Option<String>,
    /// Only those published (or checkpointed) by this thread.
    pub thread: Option<String>,
    pub limit: usize,
    /// The hub's own checkpoints too ([`Handoff::auto`]): left out unless
    /// asked.
    pub include_auto: bool,
}

/// The hub's kept handoffs: the database and the bundles' folder.
pub struct Store {
    db: Mutex<Connection>,
    root: PathBuf,
    room: Arc<ScratchRoom>,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS git_handoffs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    repo TEXT NOT NULL,
    branch TEXT NOT NULL,
    commit_sha TEXT NOT NULL,
    base_commit TEXT NOT NULL,
    base_ref TEXT NOT NULL,
    origin_url TEXT,
    source_thread TEXT NOT NULL,
    item_id TEXT,
    note TEXT,
    commit_count INTEGER NOT NULL,
    subjects_json TEXT NOT NULL,
    files_json TEXT NOT NULL,
    dirty INTEGER NOT NULL DEFAULT 0,
    bundle_bytes INTEGER NOT NULL,
    bundle_sha256 TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    auto INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS git_handoffs_branch ON git_handoffs(project_id, branch, created_at);
CREATE INDEX IF NOT EXISTS git_handoffs_commit ON git_handoffs(project_id, commit_sha);
CREATE INDEX IF NOT EXISTS git_handoffs_expiry ON git_handoffs(expires_at);
CREATE INDEX IF NOT EXISTS git_handoffs_thread ON git_handoffs(project_id, source_thread, created_at);
CREATE INDEX IF NOT EXISTS git_handoffs_source ON git_handoffs(source_thread);
CREATE INDEX IF NOT EXISTS git_handoffs_item ON git_handoffs(project_id, item_id, created_at);
CREATE INDEX IF NOT EXISTS git_handoffs_base ON git_handoffs(project_id, base_commit);
CREATE TABLE IF NOT EXISTS git_handoff_pushes (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    thread TEXT NOT NULL,
    parent_thread TEXT,
    item_id TEXT,
    handoff_id TEXT NOT NULL,
    repo TEXT NOT NULL,
    remote_ref TEXT NOT NULL,
    old_sha TEXT,
    new_sha TEXT NOT NULL,
    pushed_at INTEGER NOT NULL,
    any_branch INTEGER
);
CREATE INDEX IF NOT EXISTS git_handoff_pushes_ref ON git_handoff_pushes(project_id, repo, remote_ref, pushed_at);
CREATE INDEX IF NOT EXISTS git_handoff_pushes_handoff ON git_handoff_pushes(project_id, handoff_id);
";

/// What the handoffs of one kind (`auto` ?1) take together.
const KEPT_BYTES: &str = "SELECT COALESCE(SUM(bundle_bytes), 0) FROM git_handoffs WHERE auto = ?1";

/// The published handoffs (`auto` ?1, 0) but `id` ?2, in the order they go
/// at the time ?3: past their time; pushed to origin (to an id other than
/// ?4, the zero one of a deletion); replaced by a later live one of their
/// branch, with no live handoff made on top of them (in its repository,
/// case aside, as [`Store::stackable`] finds them); then the rest. The
/// oldest first in each.
const PUBLISHED_EVICTION: &str = "
SELECT project_id, id, bundle_bytes, expires_at FROM git_handoffs WHERE auto = ?1 AND id != ?2
ORDER BY CASE WHEN expires_at <= ?3 THEN 0 ELSE 1 END ASC,
CASE
    WHEN EXISTS (SELECT 1 FROM git_handoff_pushes p WHERE p.project_id = git_handoffs.project_id AND p.handoff_id = git_handoffs.id AND p.new_sha != ?4) THEN 0
    WHEN EXISTS (SELECT 1 FROM git_handoffs newer WHERE newer.project_id = git_handoffs.project_id AND newer.repo = git_handoffs.repo AND newer.branch = git_handoffs.branch AND newer.auto = 0 AND newer.expires_at > ?3 AND (newer.created_at > git_handoffs.created_at OR (newer.created_at = git_handoffs.created_at AND newer.rowid > git_handoffs.rowid)))
        AND NOT EXISTS (SELECT 1 FROM git_handoffs child WHERE child.project_id = git_handoffs.project_id AND lower(child.repo) = lower(git_handoffs.repo) AND child.expires_at > ?3 AND child.id != git_handoffs.id AND child.base_commit = git_handoffs.commit_sha) THEN 1
    ELSE 2
END ASC,
created_at ASC, rowid ASC";

/// The hub's own checkpoints (`auto` ?1, 1) but `id` ?2, in the order they
/// go at the time ?3: past their time; replaced by a later live one of the
/// same thread and branch, with no live handoff made on top of them (in its
/// repository, case aside); then the rest. The oldest first in each. Each
/// with whether it was replaced so (`tier` 0) or is of the rest (1).
const CHECKPOINT_EVICTION: &str = "
SELECT project_id, id, bundle_bytes, expires_at, CASE
    WHEN EXISTS (SELECT 1 FROM git_handoffs newer WHERE newer.project_id = git_handoffs.project_id AND newer.source_thread = git_handoffs.source_thread AND newer.repo = git_handoffs.repo AND newer.branch = git_handoffs.branch AND newer.auto = 1 AND newer.expires_at > ?3 AND (newer.created_at > git_handoffs.created_at OR (newer.created_at = git_handoffs.created_at AND newer.rowid > git_handoffs.rowid)))
        AND NOT EXISTS (SELECT 1 FROM git_handoffs child WHERE child.project_id = git_handoffs.project_id AND lower(child.repo) = lower(git_handoffs.repo) AND child.expires_at > ?3 AND child.id != git_handoffs.id AND child.base_commit = git_handoffs.commit_sha) THEN 0
    ELSE 1
END AS tier FROM git_handoffs WHERE auto = ?1 AND id != ?2
ORDER BY CASE WHEN expires_at <= ?3 THEN 0 ELSE 1 END ASC, tier ASC, created_at ASC, rowid ASC";

const COLUMNS: &str = "id, project_id, repo, branch, commit_sha, base_commit, base_ref, origin_url, source_thread, item_id, note, commit_count, subjects_json, files_json, dirty, bundle_bytes, bundle_sha256, created_at, expires_at, auto";

fn row_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Handoff> {
    let subjects: String = row.get(12)?;
    let files: String = row.get(13)?;
    Ok(Handoff {
        id: row.get(0)?,
        project: row.get(1)?,
        repo: row.get(2)?,
        branch: row.get(3)?,
        commit: row.get(4)?,
        base_commit: row.get(5)?,
        base_ref: row.get(6)?,
        origin_url: row.get(7)?,
        source_thread: row.get(8)?,
        item: row.get(9)?,
        note: row.get(10)?,
        commit_count: row.get::<_, i64>(11)?.max(0) as u64,
        subjects: serde_json::from_str(&subjects).unwrap_or_default(),
        files: serde_json::from_str(&files).unwrap_or_default(),
        dirty: row.get::<_, i64>(14)? != 0,
        bundle_bytes: row.get::<_, i64>(15)?.max(0) as u64,
        bundle_sha256: row.get(16)?,
        created_at: row.get(17)?,
        expires_at: row.get(18)?,
        auto: row.get::<_, i64>(19)? != 0,
    })
}

fn db_err(err: rusqlite::Error) -> String {
    format!("the hub's handoffs: {err}")
}

impl Store {
    /// Opens (making them) the database and the bundles' folder under the
    /// hub's `data`.
    pub fn open(data: &Path) -> Result<Store, String> {
        let root = data.join("git-handoffs");
        pill_git_handoff::private_dir(&root)?;
        let db = Connection::open(data.join(DB_FILE)).map_err(db_err)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(db_err)?;
        db.execute_batch(SCHEMA).map_err(db_err)?;
        // A ledger from before it kept who pushed: the column added, its
        // rows' left unknown (NULL).
        let has_any_branch: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('git_handoff_pushes') WHERE name = 'any_branch'", [], |row| row.get::<_, i64>(0)).map_err(db_err)? > 0;
        if !has_any_branch {
            db.execute_batch("ALTER TABLE git_handoff_pushes ADD COLUMN any_branch INTEGER").map_err(db_err)?;
        }
        // A file from before the hub kept checkpoints of its own: every
        // handoff in it was published.
        let has_auto: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('git_handoffs') WHERE name = 'auto'", [], |row| row.get::<_, i64>(0)).map_err(db_err)? > 0;
        if !has_auto {
            db.execute_batch("ALTER TABLE git_handoffs ADD COLUMN auto INTEGER NOT NULL DEFAULT 0").map_err(db_err)?;
        }
        // Not in `SCHEMA`: such a file has no such column until now.
        db.execute_batch("CREATE INDEX IF NOT EXISTS git_handoffs_auto ON git_handoffs(auto, bundle_bytes)").map_err(db_err)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(data.join(DB_FILE), std::fs::Permissions::from_mode(0o600));
        }
        Ok(Store { db: Mutex::new(db), root, room: ScratchRoom::of(SCRATCH_MOST, SCRATCH_WAIT) })
    }

    /// The store of the hub whose folder is `data`: one per folder, kept.
    pub fn of(data: &Path) -> Result<Arc<Store>, String> {
        static STORES: OnceLock<Mutex<HashMap<PathBuf, Arc<Store>>>> = OnceLock::new();
        let mut stores = STORES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(store) = stores.get(data) {
            return Ok(store.clone());
        }
        let store = Arc::new(Store::open(data)?);
        stores.insert(data.to_path_buf(), store.clone());
        Ok(store)
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Where a handoff's bundle is kept.
    pub fn bundle_path(&self, project: &str, id: &str) -> PathBuf {
        self.root.join(safe_part(project)).join(format!("{}.bundle", safe_part(id)))
    }

    /// Where the hub's cache of a project's `origin` is kept.
    pub fn cache_path(&self, project: &str, url: &str) -> PathBuf {
        use sha2::Digest as _;
        let hash = pill_git_handoff::hex(&sha2::Sha256::digest(normal_url(url).as_bytes()))[..16].to_owned();
        self.root.join("cache").join(safe_part(project)).join(format!("{hash}.git"))
    }

    /// A folder for what is made on the way (bundles read in, bridge
    /// packs), only the hub's user's.
    pub fn scratch(&self) -> Result<PathBuf, String> {
        let dir = self.root.join("tmp");
        pill_git_handoff::private_dir(&dir)?;
        Ok(dir)
    }

    /// Keeps a handoff whose bundle is at `bundle` (moved into place,
    /// atomically), then holds those of its kind to their budget
    /// ([`PUBLISHED_BUDGET_BYTES`], [`CHECKPOINT_BUDGET_BYTES`]), never at
    /// this one's cost.
    pub fn insert(&self, handoff: &Handoff, bundle: &Path) -> Result<(), String> {
        self.insert_unless_given_up(handoff, bundle, None)
    }

    /// [`Store::insert`], for a caller that may give up on it meanwhile, as
    /// its `state` says ([`insert_or_undo`]). Whether it did is looked at
    /// and the row put in as one step, the store and `state` held (always in
    /// that order): once given up no one ever finds the row, and once it is
    /// in its caller knows to take it out.
    fn insert_unless_given_up(&self, handoff: &Handoff, bundle: &Path, state: Option<&Mutex<InsertState>>) -> Result<(), String> {
        let at = self.bundle_path(&handoff.project, &handoff.id);
        if let Some(parent) = at.parent() {
            pill_git_handoff::private_dir(parent)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(bundle, std::fs::Permissions::from_mode(0o600)).map_err(|e| format!("the bundle: {e}"))?;
        }
        std::fs::rename(bundle, &at).map_err(|e| format!("the bundle could not be kept: {e}"))?;
        let db = self.db();
        let mut state = state.map(|state| state.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        if state.as_deref() == Some(&InsertState::GivenUp) {
            let _ = std::fs::remove_file(&at);
            return Err("it was given up before it was kept".into());
        }
        let done = db.execute(
            &format!("INSERT INTO git_handoffs ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)"),
            params![
                handoff.id,
                handoff.project,
                handoff.repo,
                handoff.branch,
                handoff.commit,
                handoff.base_commit,
                handoff.base_ref,
                handoff.origin_url,
                handoff.source_thread,
                handoff.item,
                handoff.note,
                handoff.commit_count as i64,
                serde_json::to_string(&handoff.subjects).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(&handoff.files).unwrap_or_else(|_| "[]".into()),
                handoff.dirty as i64,
                handoff.bundle_bytes as i64,
                handoff.bundle_sha256,
                handoff.created_at,
                handoff.expires_at,
                handoff.auto as i64,
            ],
        );
        if let Err(err) = done {
            let _ = std::fs::remove_file(&at);
            return Err(db_err(err));
        }
        if let Some(state) = state.as_deref_mut() {
            *state = InsertState::Inserted;
        }
        // Let go of both first: making room locks the store again.
        drop(state);
        drop(db);
        // It is kept by now: room that could not be made is said here and
        // tried again by the next sweep, never as this one's failure (its
        // publisher would publish it twice).
        let budget = if handoff.auto { CHECKPOINT_BUDGET_BYTES } else { PUBLISHED_BUDGET_BYTES };
        if let Err(why) = self.enforce_budget_for(handoff.auto, &handoff.id, handoff.created_at, budget) {
            eprintln!("pill-hub: git handoff budget eviction failed after keeping {}: {why}", handoff.id);
        }
        Ok(())
    }

    /// Takes out kept handoffs of one kind, and their bundles, until those
    /// left of it take at most `budget` bytes: the hub's own checkpoints
    /// ([`Handoff::auto`]) when `auto`, the published ones when not, and
    /// never one of the other kind. First go the ones past their time, then
    /// (published alone) those pushed to origin, which was given their
    /// commits, then those a later one of their branch replaced, unless a
    /// live handoff is made on top of them, and last the newest of each
    /// branch and what others are made on. The oldest first in each. Never
    /// `keep_id` (the one just kept), even alone past `budget`, and never a
    /// row of the push ledger, which says who may continue a branch. How
    /// many went.
    pub fn enforce_budget_for(&self, auto: bool, keep_id: &str, now: i64, budget: u64) -> Result<usize, String> {
        let (evicted, missed) = self.make_room(auto, keep_id, now, budget)?;
        if missed > 0 {
            let kind = if auto { "latest or stacked-on checkpoint" } else { "published" };
            eprintln!("pill-hub: evicted {missed} live {kind} git handoff(s) to stay within their {} MiB budget", budget >> 20);
        }
        Ok(evicted)
    }

    /// [`Store::enforce_budget_for`], unsaid: how many went, and how many of
    /// those someone may miss. Those are the live ones, but for a checkpoint
    /// a later one replaced: once the budget is full, one such goes for about
    /// every one kept, which says nothing of how short the room is.
    fn make_room(&self, auto: bool, keep_id: &str, now: i64, budget: u64) -> Result<(usize, usize), String> {
        let mut missed = 0usize;
        let evicted: Vec<(String, String)> = {
            let mut db = self.db();
            let kept: i64 = db.query_row(KEPT_BYTES, params![auto], |row| row.get(0)).map_err(db_err)?;
            let mut kept = kept.max(0) as u64;
            if kept <= budget {
                return Ok((0, 0));
            }
            let tx = db.transaction().map_err(db_err)?;
            let mut evicted = Vec::new();
            {
                let mut statement = tx.prepare(if auto { CHECKPOINT_EVICTION } else { PUBLISHED_EVICTION }).map_err(db_err)?;
                let rows = if auto { statement.query(params![auto, keep_id, now]) } else { statement.query(params![auto, keep_id, now, ZERO_OID]) };
                let mut rows = rows.map_err(db_err)?;
                while kept > budget {
                    let Some(row) = rows.next().map_err(db_err)? else { break };
                    kept = kept.saturating_sub(row.get::<_, i64>(2).map_err(db_err)?.max(0) as u64);
                    let live = row.get::<_, i64>(3).map_err(db_err)? > now;
                    if live && (!auto || row.get::<_, i64>(4).map_err(db_err)? > 0) {
                        missed += 1;
                    }
                    evicted.push((row.get(0).map_err(db_err)?, row.get(1).map_err(db_err)?));
                }
            }
            for (_, id) in &evicted {
                tx.execute("DELETE FROM git_handoffs WHERE id = ?1", params![id]).map_err(db_err)?;
            }
            tx.commit().map_err(db_err)?;
            evicted
        };
        for (project, id) in &evicted {
            let _ = std::fs::remove_file(self.bundle_path(project, id));
        }
        Ok((evicted.len(), missed))
    }

    /// A handoff of `project` by its id; none for another project's.
    pub fn get(&self, project: &str, id: &str, now: i64) -> Result<Option<Handoff>, String> {
        self.db()
            .query_row(&format!("SELECT {COLUMNS} FROM git_handoffs WHERE id = ?1 AND project_id = ?2 AND expires_at > ?3"), params![id, project, now], row_of)
            .optional()
            .map_err(db_err)
    }

    /// The live handoff `source_thread` of `project` made of `branch` at
    /// `commit` on `base_commit` in `repo`, its bundle still on disk: what
    /// a sleep's checkpoint reuses rather than keeping the same commits
    /// twice. One the thread published first, else the newest.
    #[allow(clippy::too_many_arguments)]
    pub fn find_for_thread_commit(&self, project: &str, source_thread: &str, repo: &str, branch: &str, commit: &str, base_commit: &str, now: i64) -> Result<Option<Handoff>, String> {
        let found = self
            .db()
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM git_handoffs WHERE project_id = ?1 AND source_thread = ?2 AND repo = ?3 AND branch = ?4 AND commit_sha = ?5 AND base_commit = ?6 AND expires_at > ?7 ORDER BY auto ASC, created_at DESC, id DESC LIMIT 1"
                ),
                params![project, source_thread, repo, branch, commit, base_commit, now],
                row_of,
            )
            .optional()
            .map_err(db_err)?;
        Ok(found.filter(|h| self.bundle_path(&h.project, &h.id).is_file()))
    }

    /// Takes out a checkpoint the hub kept on its own ([`Handoff::auto`])
    /// and its bundle, once nothing needs it: never a published handoff,
    /// nor one ever pushed. Whether it did.
    pub fn delete_auto_if_unpushed(&self, project: &str, id: &str) -> Result<bool, String> {
        let gone = self
            .db()
            .execute(
                "DELETE FROM git_handoffs WHERE id = ?1 AND project_id = ?2 AND auto = 1 AND NOT EXISTS (SELECT 1 FROM git_handoff_pushes WHERE handoff_id = ?1)",
                params![id, project],
            )
            .map_err(db_err)?;
        if gone > 0 {
            let _ = std::fs::remove_file(self.bundle_path(project, id));
        }
        Ok(gone > 0)
    }

    /// [`Store::delete_auto_if_unpushed`], of every checkpoint the hub kept
    /// of `thread` (gone for good), whatever project it was in then. How
    /// many went.
    pub fn delete_auto_for_thread_unpushed(&self, thread: &str) -> Result<usize, String> {
        let kept: Vec<(String, String)> = {
            let db = self.db();
            let mut stmt = db.prepare("SELECT project_id, id FROM git_handoffs WHERE source_thread = ?1 AND auto = 1").map_err(db_err)?;
            let rows = stmt.query_map([thread], |row| Ok((row.get(0)?, row.get(1)?))).map_err(db_err)?;
            rows.collect::<rusqlite::Result<_>>().map_err(db_err)?
        };
        let mut gone = 0;
        for (project, id) in kept {
            gone += usize::from(self.delete_auto_if_unpushed(&project, &id)?);
        }
        Ok(gone)
    }

    /// The bytes of the bundles of those of `ids` the hub kept on its own
    /// ([`Handoff::auto`]), each counted once.
    pub fn auto_bytes_of(&self, ids: &std::collections::HashSet<String>) -> Result<u64, String> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT bundle_bytes FROM git_handoffs WHERE id = ?1 AND auto = 1").map_err(db_err)?;
        let mut all = 0u64;
        for id in ids {
            let bytes: Option<i64> = stmt.query_row([id], |row| row.get(0)).optional().map_err(db_err)?;
            all = all.saturating_add(bytes.unwrap_or(0).max(0) as u64);
        }
        Ok(all)
    }

    /// `project`'s handoffs, newest first, narrowed by `filter`.
    pub fn list(&self, project: &str, filter: &Filter, now: i64) -> Result<Vec<Handoff>, String> {
        let mut sql = format!("SELECT {COLUMNS} FROM git_handoffs WHERE project_id = ?1 AND expires_at > ?2");
        let mut args: Vec<rusqlite::types::Value> = vec![project.to_owned().into(), now.into()];
        if !filter.include_auto {
            sql.push_str(" AND auto = 0");
        }
        if let Some(branch) = &filter.branch {
            args.push(branch.clone().into());
            sql.push_str(&format!(" AND branch = ?{}", args.len()));
        }
        if let Some(commit) = &filter.commit {
            args.push(format!("{}%", commit.to_ascii_lowercase()).into());
            sql.push_str(&format!(" AND commit_sha LIKE ?{}", args.len()));
        }
        if let Some(item) = &filter.item {
            args.push(item.clone().into());
            sql.push_str(&format!(" AND item_id = ?{}", args.len()));
        }
        if let Some(repo) = &filter.repo {
            args.push(format!("%{}%", like_escaped(repo)).into());
            sql.push_str(&format!(" AND repo LIKE ?{} ESCAPE '\\'", args.len()));
        }
        if let Some(thread) = &filter.thread {
            args.push(thread.clone().into());
            sql.push_str(&format!(" AND source_thread = ?{}", args.len()));
        }
        args.push((filter.limit.clamp(1, 1000) as i64).into());
        sql.push_str(&format!(" ORDER BY created_at DESC, id DESC LIMIT ?{}", args.len()));
        let db = self.db();
        let mut statement = db.prepare(&sql).map_err(db_err)?;
        let rows = statement.query_map(rusqlite::params_from_iter(args), row_of).map_err(db_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db_err)
    }

    /// The live handoffs of `project` and `repo` (its case aside) that
    /// `narrowed` (over `?4`) picks, those published before the hub's own
    /// checkpoints, then the newest: at most [`HANDOFF_CHAIN_LOOKED_MOST`].
    fn stackable(&self, project: &str, repo: &str, narrowed: &str, by: &str, now: i64) -> Result<Vec<Handoff>, String> {
        let db = self.db();
        let mut statement = db
            .prepare(&format!(
                "SELECT {COLUMNS} FROM git_handoffs WHERE project_id = ?1 AND lower(repo) = lower(?2) AND expires_at > ?3 AND {narrowed} ORDER BY auto ASC, created_at DESC, id DESC LIMIT {HANDOFF_CHAIN_LOOKED_MOST}"
            ))
            .map_err(db_err)?;
        let rows = statement.query_map(params![project, repo, now, by], row_of).map_err(db_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db_err)
    }

    /// The live handoffs `handoff` is stacked on: those that carry `wanted`
    /// (commits it needs) and, in turn, what each of them needs, but for
    /// what `look.held` says is there already (in the hub's cache, or on
    /// origin). Of its own project and repository alone, each one's bundle
    /// still the one published. The handoff at a commit is taken first;
    /// then, where bundles may be looked into (`look.carried`), one stacked
    /// already that carries it below its tip, whatever its branch; then one
    /// of the branch needing it that does. What was found on the way to one
    /// not taken is let go of again.
    ///
    /// Bounded by `look.limits`, refused past them. What nothing supplies is
    /// said ([`Stack::unresolved`]), never an error, handoffs under
    /// themselves too; the order `wanted` comes in changes neither. A handoff
    /// larger alone than all of a stack may be is passed over for the next:
    /// refused, naming it, only where nothing else supplies the commit it was
    /// looked at for.
    fn stack_under(&self, handoff: &Handoff, wanted: &[String], now: i64, look: Look<'_>) -> Result<Stack, String> {
        let mut found = Stacking {
            store: self,
            project: &handoff.project,
            repo: &handoff.repo,
            now,
            until: Instant::now() + look.limits.wait,
            look,
            stack: Vec::new(),
            under: vec![(handoff.id.clone(), 0, 0)],
            seeking: Vec::new(),
            ring: BTreeSet::new(),
            sought: 0,
            lost: HashMap::new(),
            short: HashMap::new(),
            there: HashMap::new(),
            read: HashMap::new(),
            carries: HashMap::new(),
            too_large: HashMap::new(),
        };
        let unresolved = found.unsupplied(wanted, &handoff.branch)?;
        let unresolved: Vec<Unresolved> = unresolved.into_iter().map(|commit| Unresolved { lacks: found.lacks(&commit), commit }).collect();
        if let Some((id, bytes)) = unresolved.iter().find_map(|lost| found.too_large.get(&lost.lacks)) {
            let mib = |bytes: u64| bytes.div_ceil(1 << 20);
            return Err(past_stack(&format!("handoff {id}, never pushed, which it may be stacked on, is {} MiB, past the {} MiB the hub joins", mib(*bytes), mib(look.limits.bytes))));
        }
        Ok(Stack { handoffs: found.stack, unresolved })
    }

    /// Keeps a push in the ledger, for good.
    pub fn record_push(&self, push: &PushRecord) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT INTO git_handoff_pushes (id, project_id, thread, parent_thread, item_id, handoff_id, repo, remote_ref, old_sha, new_sha, pushed_at, any_branch) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![push.id, push.project, push.thread, push.parent, push.item, push.handoff, push.repo, push.remote_ref, push.old, push.new, push.at, push.any_branch],
            )
            .map(|_| ())
            .map_err(db_err)
    }

    /// The newest push of `remote_ref` in `project`'s `repo`, if any: the
    /// one kept last (pushes of one cache are kept one at a time, under its
    /// lock), never by a clock that two calls could read out of order.
    pub fn last_push(&self, project: &str, repo: &str, remote_ref: &str) -> Result<Option<PushRecord>, String> {
        self.db()
            .query_row(&format!("SELECT {PUSH_COLUMNS} FROM git_handoff_pushes WHERE project_id = ?1 AND repo = ?2 AND remote_ref = ?3 ORDER BY rowid DESC LIMIT 1"), params![project, repo, remote_ref], push_of)
            .optional()
            .map_err(db_err)
    }

    /// Every branch of `project`'s `repo` whose newest push through Pill is
    /// live (a commit, not a deletion): that push, by branch.
    pub fn live_branches(&self, project: &str, repo: &str) -> Result<Vec<PushRecord>, String> {
        let db = self.db();
        let mut statement = db
            .prepare(&format!(
                "SELECT {PUSH_COLUMNS} FROM git_handoff_pushes p WHERE p.project_id = ?1 AND p.repo = ?2 AND p.remote_ref LIKE 'refs/heads/%' AND p.new_sha != ?3 \
                 AND p.rowid = (SELECT MAX(q.rowid) FROM git_handoff_pushes q WHERE q.project_id = p.project_id AND q.repo = p.repo AND q.remote_ref = p.remote_ref) ORDER BY p.remote_ref"
            ))
            .map_err(db_err)?;
        let rows = statement.query_map(params![project, repo, ZERO_OID], push_of).map_err(db_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db_err)
    }

    /// Keeps `gone` (a branch seen gone from origin: a push to the all-zero
    /// commit) only while the newest push of its branch is still `seen`, in
    /// one statement: a push kept since is never written over. Whether it
    /// was kept.
    pub fn record_gone(&self, gone: &PushRecord, seen: &str) -> Result<bool, String> {
        self.db()
            .execute(
                "INSERT INTO git_handoff_pushes (id, project_id, thread, parent_thread, item_id, handoff_id, repo, remote_ref, old_sha, new_sha, pushed_at, any_branch) \
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12 \
                 WHERE (SELECT id FROM git_handoff_pushes WHERE project_id = ?2 AND repo = ?7 AND remote_ref = ?8 ORDER BY rowid DESC LIMIT 1) = ?13",
                params![gone.id, gone.project, gone.thread, gone.parent, gone.item, gone.handoff, gone.repo, gone.remote_ref, gone.old, gone.new, gone.at, gone.any_branch, seen],
            )
            .map(|kept| kept == 1)
            .map_err(db_err)
    }

    /// Room among the hub's own copies for a bridge split into several packs
    /// ([`Git::with_split_room`]), waited for until `wanted` goes.
    fn split_room(&self, wanted: &Wanted) -> Result<Arc<pill_git_handoff::AskRoom>, String> {
        let (room, dir, over) = (self.room.clone(), self.scratch()?, wanted.over.clone());
        Ok(Arc::new(move |bytes| room.take(&dir, bytes, &over).map(|taken| Box::new(taken) as Box<dyn std::any::Any>)))
    }

    /// Takes out every handoff past its time, and its bundle, then holds
    /// what is left of each kind to its budget ([`PUBLISHED_BUDGET_BYTES`],
    /// [`CHECKPOINT_BUDGET_BYTES`]): how many went. And every bundle no
    /// handoff is kept for ([`Store::clear_orphans`]), which are not counted.
    pub fn sweep(&self, now: i64) -> Result<usize, String> {
        let gone: Vec<(String, String)> = {
            let db = self.db();
            let mut statement = db.prepare("SELECT project_id, id FROM git_handoffs WHERE expires_at <= ?1").map_err(db_err)?;
            let rows = statement.query_map(params![now], |row| Ok((row.get(0)?, row.get(1)?))).map_err(db_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(db_err)?
        };
        for (project, id) in &gone {
            let _ = std::fs::remove_file(self.bundle_path(project, id));
        }
        self.db().execute("DELETE FROM git_handoffs WHERE expires_at <= ?1", params![now]).map_err(db_err)?;
        clear_left(&self.root, Some(STALE));
        let orphans = self.clear_orphans(STALE).map(|orphans| {
            if orphans > 0 {
                eprintln!("pill-hub: removed {orphans} git handoff bundle(s) no handoff was kept for");
            }
            0
        });
        // All are tried before any failure is said: one that cannot be done
        // leaves the others done. The first is returned, any other said here.
        let steps = [
            ("bundles no handoff is kept for", orphans),
            ("the published ones' budget", self.enforce_budget_for(false, "", now, PUBLISHED_BUDGET_BYTES)),
            ("the checkpoints' budget", self.enforce_budget_for(true, "", now, CHECKPOINT_BUDGET_BYTES)),
        ];
        let (mut went, mut failed) = (gone.len(), None);
        for (step, done) in steps {
            match done {
                Ok(more) => went += more,
                Err(why) if failed.is_none() => failed = Some(why),
                Err(why) => eprintln!("pill-hub: the git handoff sweep failed at {step} too: {why}"),
            }
        }
        failed.map_or(Ok(went), Err)
    }

    /// Removes every bundle older than `age` that no kept handoff has: what
    /// a hub that stopped between putting a bundle in place and keeping its
    /// row, or between taking a row out and removing its bundle, left behind.
    /// No budget counts it, and nothing else would ever remove it. One whose
    /// row is still to come was only just written, so is never `age` old. How
    /// many went.
    fn clear_orphans(&self, age: Duration) -> Result<usize, String> {
        let old = bundles_older(&self.root, age);
        if old.is_empty() {
            return Ok(0);
        }
        // Held until they are gone: no row is put in meanwhile.
        let db = self.db();
        let mut statement = db.prepare("SELECT project_id, id FROM git_handoffs").map_err(db_err)?;
        let rows = statement.query_map([], |row| Ok(self.bundle_path(&row.get::<_, String>(0)?, &row.get::<_, String>(1)?))).map_err(db_err)?;
        let kept = rows.collect::<Result<BTreeSet<PathBuf>, _>>().map_err(db_err)?;
        Ok(old.iter().filter(|bundle| !kept.contains(*bundle) && std::fs::remove_file(bundle).is_ok()).count())
    }
}

/// The bundles under `root`, where [`Store::bundle_path`] puts them, last
/// written longer than `age` ago: plain files in a project's own folder
/// alone, no link followed.
fn bundles_older(root: &Path, age: Duration) -> Vec<PathBuf> {
    let entries = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    let is = |entry: &std::fs::DirEntry, wanted: fn(&std::fs::FileType) -> bool| entry.file_type().is_ok_and(|kind| wanted(&kind));
    entries(root)
        .filter(|entry| is(entry, std::fs::FileType::is_dir) && entry.file_name() != "tmp" && entry.file_name() != "cache")
        .flat_map(|project| entries(&project.path()))
        .filter(|entry| is(entry, std::fs::FileType::is_file) && Path::new(&entry.file_name()).extension().is_some_and(|extension| extension == "bundle"))
        .filter(|entry| entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|since| since > age))
        .map(|entry| entry.path())
        .collect()
}

/// Removes what was left on the way under `root` (a hub that stopped
/// mid-transfer), and any askpass folder a git run the hub never saw end left
/// behind (with a key in it), or repository handoffs were joined in: each
/// older than `age`, or every one.
fn clear_left(root: &Path, age: Option<Duration>) {
    let old = |entry: &std::fs::DirEntry| age.is_none_or(|most| entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > most));
    if let Ok(entries) = std::fs::read_dir(root.join("tmp")) {
        for entry in entries.flatten().filter(|entry| old(entry)) {
            // A folder: a bridge's packs.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_packs_dir(&entry.path());
            } else {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if let Ok(projects) = std::fs::read_dir(root.join("cache")) {
        for project in projects.flatten() {
            let Ok(entries) = std::fs::read_dir(project.path()) else { continue };
            for entry in entries.flatten().filter(|entry| [".pill-askpass-", JOINED_PREFIX].iter().any(|prefix| entry.file_name().to_string_lossy().starts_with(prefix)) && old(entry)) {
                // Packs may lie in a joined one.
                remove_packs_dir(&entry.path());
            }
        }
    }
}

/// Removes all that a hub which stopped left on the way in `data`, whatever
/// its age. Only as the hub starts, before anything can ask it for a
/// transfer: one under way would lose its key, its packs or its repository.
pub fn clear_left_at_start(data: &Path) {
    clear_left(&data.join("git-handoffs"), None);
}

/// Holds the hub's own copies to a most on disk ([`SCRATCH_MOST`]): what is
/// there, and what bridges being split now may still write.
struct ScratchRoom {
    most: u64,
    wait: Duration,
    asked: Mutex<Asked>,
    freed: std::sync::Condvar,
    /// Told each time one starts to wait.
    #[cfg(test)]
    waits: tokio::sync::Notify,
}

#[derive(Default)]
struct Asked {
    /// Bytes asked for by bridges being split now.
    bytes: u64,
    /// How many were split so far: what each wrote is on disk from then on.
    done: u64,
}

/// Why a bridge found no room in [`ScratchRoom`]: a sync would bring none.
const NO_SCRATCH_ROOM: &str = "the hub has no room just now for a bridge of several packs";

impl ScratchRoom {
    fn of(most: u64, wait: Duration) -> Arc<ScratchRoom> {
        Arc::new(ScratchRoom { most, wait, asked: Mutex::default(), freed: std::sync::Condvar::new(), #[cfg(test)] waits: tokio::sync::Notify::new() })
    }

    /// `bytes` more in `dir`, until what this gives back is dropped (what was
    /// written is then counted as it lies there). Waits for other fetches to
    /// end when they leave too little, but no longer once it is `over`.
    fn take(self: &Arc<Self>, dir: &Path, bytes: u64, over: &AtomicBool) -> Result<ScratchTaken, String> {
        let until = Instant::now() + self.wait;
        let bytes = bytes.min(self.most);
        loop {
            if over.load(Ordering::Acquire) {
                return Err(format!("{NO_SCRATCH_ROOM}, and the fetch it was for was given up"));
            }
            // Looked at with nothing held: others ask, and give back,
            // meanwhile. One that was done since may have written what was
            // not seen, no longer counted as asked for: looked at again.
            let done = self.asked().done;
            let there = bytes_in(dir);
            let mut asked = self.asked();
            let seen = asked.done == done;
            if seen && there.saturating_add(asked.bytes).saturating_add(bytes) <= self.most {
                asked.bytes += bytes;
                return Ok(ScratchTaken { room: self.clone(), bytes });
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("{NO_SCRATCH_ROOM} ({} MiB), beside what it is sending to other threads: fetch again in a few minutes", bytes.div_ceil(1 << 20)));
            }
            // Looked at again now and then: a fetch that ends frees what it
            // kept on disk without a word.
            if seen {
                #[cfg(test)]
                self.waits.notify_one();
                drop(self.freed.wait_timeout(asked, left.min(Duration::from_millis(250))).unwrap_or_else(std::sync::PoisonError::into_inner));
            }
        }
    }

    fn asked(&self) -> std::sync::MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Held by whoever waits for a bridge: once it goes, the bridge waits for no
/// room any more ([`ScratchRoom::take`]).
struct Wanted {
    room: Arc<ScratchRoom>,
    over: Arc<AtomicBool>,
}

impl Wanted {
    fn of(room: &Arc<ScratchRoom>) -> Wanted {
        Wanted { room: room.clone(), over: Arc::default() }
    }
}

impl Drop for Wanted {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Release);
        self.room.freed.notify_all();
    }
}

/// Room [`ScratchRoom::take`] gave.
struct ScratchTaken {
    room: Arc<ScratchRoom>,
    bytes: u64,
}

impl Drop for ScratchTaken {
    fn drop(&mut self) {
        {
            let mut asked = self.room.asked();
            asked.bytes -= self.bytes;
            asked.done += 1;
        }
        self.room.freed.notify_all();
    }
}

/// What the files under `dir` take, no link followed.
fn bytes_in(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .map(|(path, meta)| if meta.is_dir() { bytes_in(&path) } else { meta.len() })
        .fold(0, u64::saturating_add)
}

/// A handoff another is stacked on ([`Store::stack_under`]), and its bundle.
#[derive(Clone, Debug)]
pub(crate) struct Stacked {
    pub handoff: Handoff,
    pub bundle: PathBuf,
    bytes: u64,
}

impl Stacked {
    fn import(&self) -> BundleImport<'_> {
        BundleImport { bundle: &self.bundle, branch: &self.handoff.branch, commit: &self.handoff.commit }
    }
}

/// What [`Store::stack_under`] found.
#[derive(Debug, Default)]
pub(crate) struct Stack {
    /// Each after those it is built on.
    pub handoffs: Vec<Stacked>,
    /// The commits asked for that neither these nor what was held supply.
    pub unresolved: Vec<Unresolved>,
}

/// A commit no stack supplies, and the one it comes down to: itself when no
/// live handoff carries it, else what the handoffs that do need and lack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unresolved {
    pub commit: String,
    pub lacks: String,
}

impl Stack {
    fn imports(&self) -> Vec<BundleImport<'_>> {
        self.handoffs.iter().map(Stacked::import).collect()
    }
}

/// Whether a commit is there already, and no handoff looked for.
type Held<'h> = &'h dyn Fn(&str) -> Result<bool, String>;
/// The commits a bundle carries, given those it is built on.
type Carried<'c> = &'c dyn Fn(&[BundleImport<'_>], &BundleImport<'_>) -> Result<BTreeSet<String>, String>;

/// How [`Store::stack_under`] looks.
#[derive(Clone, Copy)]
struct Look<'l> {
    held: Held<'l>,
    /// None: handoffs are found by their own commits alone, no bundle looked
    /// into.
    carried: Option<Carried<'l>>,
    limits: StackLimits,
}

/// [`Store::stack_under`] on its way.
struct Stacking<'s> {
    store: &'s Store,
    project: &'s str,
    repo: &'s str,
    now: i64,
    look: Look<'s>,
    until: Instant,
    stack: Vec<Stacked>,
    /// The handoffs whose needs are being looked for, the outermost first,
    /// with their bundles' bytes and how many commits were being sought when
    /// they were: one met again among them is a ring.
    under: Vec<(String, u64, usize)>,
    seeking: Vec<String>,
    /// The rings met in the look under way, each by the search it came back
    /// to (its place in `seeking`, from 1): what was not found may be there
    /// once that one is over.
    ring: BTreeSet<usize>,
    sought: usize,
    /// Commits nothing supplies, by the branch that needed them, each with
    /// the searches its rings came back to: as the stack is, so forgotten as
    /// it grows, and as those searches are under way, so forgotten as any of
    /// them ends.
    lost: HashMap<(String, String), BTreeSet<usize>>,
    /// What a handoff at a commit needs and nothing supplied.
    short: HashMap<String, String>,
    /// What [`Look::held`] said.
    there: HashMap<String, bool>,
    /// The bundles read, by handoff: their bytes and needs, none for one
    /// gone, changed or unreadable.
    read: HashMap<String, Option<(u64, Vec<String>)>>,
    /// The commits of those looked into: the bundle's own, whatever is
    /// stacked.
    carries: HashMap<String, BTreeSet<String>>,
    /// The first handoff passed over for its size alone, with its bundle's
    /// bytes, by the commit it was looked at for.
    too_large: HashMap<String, (String, u64)>,
}

impl Stacking<'_> {
    /// Those of `commits` nothing supplies, looked for again while the stack
    /// grows: one may be carried by a handoff only a later one finds.
    fn unsupplied(&mut self, commits: &[String], branch: &str) -> Result<Vec<String>, String> {
        let mut left = commits.to_vec();
        loop {
            let before = self.stack.len();
            let mut still = Vec::new();
            for commit in left {
                if !self.supplied(&commit, branch)? {
                    still.push(commit);
                }
            }
            if still.is_empty() || self.stack.len() == before {
                return Ok(still);
            }
            left = still;
        }
    }

    /// Whether `commit` is held, or the stack now supplies it: `branch` that
    /// of the handoff needing it.
    fn supplied(&mut self, commit: &str, branch: &str) -> Result<bool, String> {
        let known = |s: &Stacked| s.handoff.commit == commit || self.carries.get(&s.handoff.id).is_some_and(|carries| carries.contains(commit));
        if self.stack.iter().any(known) || self.is_there(commit)? {
            return Ok(true);
        }
        let missed = (commit.to_owned(), branch.to_owned());
        if let Some(rings) = self.lost.get(&missed) {
            self.ring.extend(rings);
            return Ok(false);
        }
        if let Some(at) = self.seeking.iter().position(|sought| sought == commit) {
            self.ring.insert(at + 1);
            return Ok(false);
        }
        self.sought += 1;
        if self.sought > self.look.limits.sought {
            return Err(past_stack(&format!("finding the handoffs never pushed it is stacked on takes more than the {} commits the hub looks for", self.look.limits.sought)));
        }
        self.seeking.push(commit.to_owned());
        let outer = std::mem::take(&mut self.ring);
        let found = self.at_tip(commit)? || (self.look.carried.is_some() && (self.in_stack(commit)? || self.below_tip(commit, branch)?));
        let this = self.seeking.len();
        self.seeking.pop();
        let mut rings = std::mem::replace(&mut self.ring, outer);
        self.lost.retain(|_, rings| !rings.contains(&this));
        if !found {
            // Those that came back to this search are over with it, and what
            // the whole search is for (0) is under way throughout.
            rings.retain(|at| (1..this).contains(at));
            self.ring.extend(&rings);
            self.lost.insert(missed, rings);
        }
        Ok(found)
    }

    fn is_there(&mut self, commit: &str) -> Result<bool, String> {
        if let Some(there) = self.there.get(commit) {
            return Ok(*there);
        }
        let there = (self.look.held)(commit)?;
        self.there.insert(commit.to_owned(), there);
        Ok(there)
    }

    fn put(&mut self, stacked: Stacked) {
        self.stack.push(stacked);
        self.lost.clear();
    }

    fn at_tip(&mut self, commit: &str) -> Result<bool, String> {
        for handoff in self.store.stackable(self.project, self.repo, "commit_sha = ?4", commit, self.now)? {
            if let Some(stacked) = self.rooted(handoff)? {
                self.put(stacked);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether one stacked already carries `commit` below its tip: never one
    /// of a single commit, which is not looked into.
    fn in_stack(&mut self, commit: &str) -> Result<bool, String> {
        for at in 0..self.stack.len() {
            if self.stack[at].handoff.commit_count <= 1 {
                continue;
            }
            let stacked = self.stack[at].clone();
            if self.carries(&stacked, at, commit)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether a handoff of `branch` not stacked yet carries `commit` below
    /// its tip, and now is. One whose own needs are being looked for is
    /// passed over as one stacked is, not taken for a ring: a branch's
    /// rounds are each met again here from under every later one, so no miss
    /// among them would be kept ([`Stacking::lost`]) and each would be looked
    /// for once for every way to it. Once it is stacked the misses are
    /// forgotten ([`Stacking::put`]), and what it carries is found.
    fn below_tip(&mut self, commit: &str, branch: &str) -> Result<bool, String> {
        for handoff in self.store.stackable(self.project, self.repo, "branch = ?4 AND commit_count > 1", branch, self.now)? {
            if self.stack.iter().any(|s| s.handoff.id == handoff.id) || self.under.iter().any(|(id, ..)| *id == handoff.id) {
                continue;
            }
            let mark = self.stack.len();
            let Some(stacked) = self.rooted(handoff)? else { continue };
            if self.carries(&stacked, self.stack.len(), commit)? {
                self.put(stacked);
                return Ok(true);
            }
            self.stack.truncate(mark);
        }
        Ok(false)
    }

    /// Whether `stacked`'s own bundle carries `commit`, looked into once,
    /// over the first `under` of the stack (all it is built on among them).
    fn carries(&mut self, stacked: &Stacked, under: usize, commit: &str) -> Result<bool, String> {
        let id = &stacked.handoff.id;
        if !self.carries.contains_key(id) {
            let Some(carried) = self.look.carried else { return Ok(false) };
            self.in_time()?;
            let imports: Vec<BundleImport<'_>> = self.stack[..under].iter().map(Stacked::import).collect();
            let looked = carried(&imports, &stacked.import());
            if looked.is_err() {
                // Ended for its time, it says nothing of the bundle.
                self.in_time()?;
            }
            // One git cannot read carries nothing known.
            self.carries.insert(id.clone(), looked.unwrap_or_default());
        }
        Ok(self.carries[id].contains(commit))
    }

    /// `handoff`, once all it needs is supplied; none when something is not
    /// (nothing found for the rest kept), its bundle is not the one
    /// published or larger alone than a stack may be, or it is under itself.
    fn rooted(&mut self, handoff: Handoff) -> Result<Option<Stacked>, String> {
        if let Some((.., sought)) = self.under.iter().find(|(id, ..)| *id == handoff.id) {
            self.ring.insert(*sought);
            return Ok(None);
        }
        // Never read: it would only be hashed whole to be refused.
        if handoff.bundle_bytes > self.look.limits.bytes {
            if let Some(commit) = self.seeking.last() {
                self.too_large.entry(commit.clone()).or_insert((handoff.id, handoff.bundle_bytes));
            }
            return Ok(None);
        }
        let bundle = self.store.bundle_path(&handoff.project, &handoff.id);
        let Some((bytes, needs)) = self.read(&handoff, &bundle)? else { return Ok(None) };
        let limits = self.look.limits;
        // (`under` counts the one the stack is for.)
        if self.stack.len() + self.under.len() > limits.handoffs {
            return Err(past_stack(&format!("it is stacked on more than {} handoffs never pushed, the most the hub joins", limits.handoffs)));
        }
        let all = self.stack.iter().map(|s| s.bytes).chain(self.under.iter().map(|(_, bytes, _)| *bytes)).fold(bytes, u64::saturating_add);
        if all > limits.bytes {
            return Err(past_stack(&format!("the handoffs never pushed it is stacked on are past the {} MiB the hub joins", limits.bytes.div_ceil(1 << 20))));
        }
        let mark = self.stack.len();
        self.under.push((handoff.id.clone(), bytes, self.seeking.len()));
        let unsupplied = self.unsupplied(&needs, &handoff.branch)?;
        self.under.pop();
        if let Some(need) = unsupplied.first() {
            self.stack.truncate(mark);
            self.short.entry(handoff.commit).or_insert_with(|| need.clone());
            return Ok(None);
        }
        Ok(Some(Stacked { handoff, bundle, bytes }))
    }

    /// A bundle's bytes and needs, read once: none when it is gone, no
    /// longer the one published, or no bundle.
    fn read(&mut self, handoff: &Handoff, bundle: &Path) -> Result<Option<(u64, Vec<String>)>, String> {
        if let Some(read) = self.read.get(&handoff.id) {
            return Ok(read.clone());
        }
        if self.read.len() >= self.look.limits.read {
            return Err(past_stack(&format!("finding the handoffs never pushed it is stacked on takes more than the {} bundles the hub reads", self.look.limits.read)));
        }
        self.in_time()?;
        // Its size first: one that is not as published is never read whole.
        let bytes = std::fs::metadata(bundle).ok().map(|m| m.len()).filter(|bytes| *bytes == handoff.bundle_bytes);
        let sound = bytes.filter(|_| sha256_file(bundle).is_ok_and(|sha| sha == handoff.bundle_sha256));
        let read = sound.zip(prerequisites_of(bundle).ok());
        self.read.insert(handoff.id.clone(), read.clone());
        Ok(read)
    }

    fn in_time(&self) -> Result<(), String> {
        if Instant::now() < self.until {
            return Ok(());
        }
        Err(past_stack(&format!("finding the handoffs never pushed it is stacked on took longer than the {} s the hub gives it", self.look.limits.wait.as_secs())))
    }

    /// The commit an unsupplied one comes down to ([`Unresolved::lacks`]).
    fn lacks(&self, commit: &str) -> String {
        let mut down = vec![commit];
        while let Some(next) = self.short.get(down[down.len() - 1]).filter(|next| !down.contains(&next.as_str())) {
            down.push(next);
        }
        down[down.len() - 1].to_owned()
    }
}

/// Why a handoff whose stack is past what the hub looks through is neither
/// fetched nor pushed.
fn past_stack(why: &str) -> String {
    format!("the handoff's base is not on origin, and {why}: push one of those under it (branch_push), or publish it again from a base on origin")
}

/// Text matched as itself in a `LIKE … ESCAPE '\'`: its `\`, `%` and `_`
/// escaped.
fn like_escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A push ledger row's columns, in the order [`push_of`] reads them.
const PUSH_COLUMNS: &str = "id, project_id, thread, parent_thread, item_id, handoff_id, repo, remote_ref, old_sha, new_sha, pushed_at, any_branch";

/// A push ledger row, read ([`PUSH_COLUMNS`]).
fn push_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<PushRecord> {
    Ok(PushRecord {
        id: row.get(0)?,
        project: row.get(1)?,
        thread: row.get(2)?,
        parent: row.get(3)?,
        item: row.get(4)?,
        handoff: row.get(5)?,
        repo: row.get(6)?,
        remote_ref: row.get(7)?,
        old: row.get(8)?,
        new: row.get(9)?,
        at: row.get(10)?,
        any_branch: row.get(11)?,
        pusher_seen: false,
        item_seen: false,
    })
}

/// One push the hub made: kept so a `wip/<slug>` is only ever moved on by
/// the line of work that pushed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushRecord {
    pub id: String,
    pub project: String,
    pub thread: String,
    /// The thread that started it, when one did.
    pub parent: Option<String>,
    /// The item the push was for, as the record had its pusher holding it.
    pub item: Option<String>,
    pub handoff: String,
    pub repo: String,
    pub remote_ref: String,
    pub old: Option<String>,
    pub new: String,
    pub at: i64,
    /// Whether its pusher pushed any branch ([`PushPolicy::AnyBranch`]: the
    /// Hive uncapped, the member), `Some(true)`, a push that could have
    /// replaced a person's branch; or was held to wip and its own branches,
    /// `Some(false)`: a worker, or a Hive capped to them by a routine
    /// (`ROUTINE_CAP`, under [`PushPolicy::WipOnly`]), a push that never
    /// could. None for a row from before the ledger kept it. A worker never
    /// moves on, replaces or deletes a branch other than a `wip/<slug>`
    /// whose last push was not `Some(false)` (`line_of`).
    pub any_branch: Option<bool>,
    /// Whether the caller it was read for is known to see its pusher
    /// (`live_push`, `sighted`): only then does a refusal name `thread`.
    /// Never kept in the ledger, so false as read from it.
    pub pusher_seen: bool,
    /// Whether that caller is known to see `item` (`sighted`), as
    /// `pusher_seen` is of its pusher: only then does a refusal name it.
    pub item_seen: bool,
}

impl PushRecord {
    /// The item it was for, if any.
    fn for_item(&self) -> Option<&str> {
        self.item.as_deref().filter(|item| !item.is_empty())
    }

    /// Whether it names a thread or an item its caller is not known to see
    /// ([`sighted`] looks them up).
    fn unsighted(&self) -> bool {
        !self.pusher_seen || (self.for_item().is_some() && !self.item_seen)
    }
}

/// Whether a push by `thread` (started by `parent`, holding the claims
/// `claimed` as the record has them) may move a `wip/<slug>` that `prior`
/// pushed: the same thread, one that started the other, or work on the
/// item the push before it was for, held now. Never a sibling for being
/// one, nor an item a caller only names. Anyone else picks another slug.
pub fn may_continue(prior: &PushRecord, thread: &str, parent: Option<&str>, claimed: &[String]) -> bool {
    let lineage = Lineage { parents: parent.map(str::to_owned).into_iter().collect(), ..Lineage::default() };
    continuation(prior, thread, claimed, &lineage) == Continuation::Yes
}

/// How many steps back, and over how many items, a caller's claimed items
/// are followed along what they wait on.
pub(crate) const WAITS_DEPTH_MOST: usize = 16;
pub(crate) const WAITS_ITEMS_MOST: usize = 64;

/// What else the record ties a caller to, besides the items it holds:
/// read once per call, never from what the call says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lineage {
    /// The threads that started it: by its origin, and the one it is a
    /// helper or a handoff of.
    pub parents: Vec<String>,
    /// Its project's items no longer owed (closed or dropped) that an item
    /// it holds waits on, back through what those wait on, open or not (at
    /// most [`WAITS_DEPTH_MOST`] steps and [`WAITS_ITEMS_MOST`] items): a
    /// playbook's Step 1 for its Step 4, once Step 1 closed. Their wip
    /// branch moves on only for a commit built on its last push.
    pub waited_on: Vec<String>,
    /// Its project's items no longer owed (closed or dropped) under an
    /// outcome an item it holds is under: their wip branch moves on only
    /// for a commit built on its last push, as the hub's cache shows. Once
    /// such a wave is merged, its last push is an ancestor of `main`, so a
    /// later commit built on `main` under the same outcome moves its slug
    /// on too.
    pub closed_kin: Vec<String>,
    /// The open pull requests an item it holds is tied to (a `PrLink` of
    /// its project it may see, or a PR `Thing` it is linked to): the head
    /// branch the forge read of it, or, with none read, the finished items
    /// the Hive linked to the same PR `Thing`. A fix round's tie to Step
    /// 1's PR. A worker's branch of that PR moves on only for a commit
    /// built on its last push ([`pr_tie_matches`]), and never while the
    /// item that push was for is still owed, nor, for a push for no item,
    /// while its thread, or the worker that started it directly, holds
    /// other live work ([`Lineage::owed_other_items`],
    /// [`Lineage::active_other_threads`], [`Lineage::active_other_workers`]).
    pub pr_ties: Vec<PrTie>,
    /// Its project's items still owed (open or parked) other than the ones
    /// it, or the thread that started it, holds: another line's work not
    /// done yet, held or between claims, whose pushes a pull request's tie
    /// never opens. Less those suspended on an item it holds itself
    /// ([`waiting_on_own`]: a Step 1 kept open for its merge while its fix
    /// round works), whose pushes still move on by that tie alone. A
    /// worker's alone (`PushPolicy::WipOnly`).
    pub owed_other_items: Vec<String>,
    /// The threads other than it holding the live claim (its lease not run
    /// out) of an open item of its project it does not hold: their pushes
    /// for no item a pull request's tie never opens. A worker's alone.
    pub active_other_threads: Vec<String>,
    /// Those of [`Lineage::active_other_threads`] that are no Hive's seat
    /// (a worker's), or that the record no longer has (read as a worker's:
    /// a wall fails closed): the pushes for no item of the threads they
    /// started directly (recorded with them as its `parent`; chiefly a
    /// helper or handoff holding no claim of its own, but any push for no
    /// item so recorded, a child's that holds its own claim included) a
    /// pull request's tie never opens either. Their direct starter alone:
    /// a helper's helper (its `parent` the helper) is read by its own
    /// starter, never walked further up. The caller's own starter counts
    /// as well: a handoff tied to a pull request never moves a push for no
    /// item by a sibling while the starter they share holds other live
    /// work. Never a Hive's, always at work somewhere. Read only with a tie
    /// to read.
    pub active_other_workers: Vec<String>,
    /// The pull requests a `PrLink` it may see ties an item of its own to,
    /// read or not, open or not: why none of them ties a branch
    /// ([`not_its_line`]), and which are still to be read
    /// ([`unread_ties`]), the newest tied first. They grant nothing:
    /// [`Lineage::pr_ties`] alone does.
    pub own_prs: Vec<OwnPr>,
    /// It holds no item of its own, as the record has it (never so where no
    /// line of work was read).
    pub holds_nothing: bool,
}

/// A pull request a `PrLink` ties an item of the caller's own to, as the
/// caller may see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnPr {
    pub link: pill_proto::PrLinkId,
    /// Its account's forge host ([`forge_host`]).
    pub host: String,
    pub repo: String,
    pub number: u64,
    pub state: pill_proto::PrState,
    /// Whether its forge ever read it.
    pub read: bool,
    /// Its head branch and whether that is a fork's, once read.
    pub branch: Option<String>,
    pub fork: Option<bool>,
}

impl OwnPr {
    /// Whether it is a pull request of the repository at `url`.
    fn of_repo(&self, url: &str) -> bool {
        host_matches(url, &self.host) && repo_matches(url, &self.repo)
    }
}

/// An open pull request a caller's own claimed item is tied to, as the
/// record has it ([`pr_ties_of`]): never what a call says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PrTie {
    /// The forge's host (lowercase, no port): for a tie by its head, of the
    /// account the `PrLink` was read with; for a PR `Thing`'s, of its web
    /// address. The same `owner/name` on another host is another
    /// repository. None for a PR `Thing` named by a key with no host
    /// (`gh:owner/repo#12`, `owner/repo#12`) or by no repository at all.
    pub host: Option<String>,
    /// Canonical lowercase repo path (`owner/name`, or nested GitLab
    /// group/name) when known from a `PrLink` or parsed PR `Thing`.
    pub repo: Option<String>,
    /// Forge-verified head branch (`PrLink.branch`, stripped of
    /// `refs/heads/` if any), read in `repo` itself (`PrLink.fork` is
    /// `Some(false)`: a fork's head is a branch of another repository,
    /// whatever its name). When `Some(b)`, ONLY branch `b` matches this
    /// tie, whatever item it was pushed for; `items` is then empty. None:
    /// a PR `Thing` the forge read no head of, tying `items` alone.
    pub branch: Option<String>,
    /// With no head read: the project's items no longer owed (closed or
    /// dropped), or suspended on the caller's own ([`waiting_on_own`]),
    /// linked to the same open PR `Thing` (`ItemThing`, the Hive's to
    /// make), never the caller's own, and never by a `PrLink` (a worker's
    /// own say) naming it alone. A push for one of them matches.
    pub items: Vec<String>,
}

/// Whether a push may move a `wip/<slug>` another push made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Continuation {
    /// Yes: its own line of work.
    Yes,
    /// Only a commit that descends from the last push's: the follow-up of
    /// a closed item under the same outcome, or of a closed one its own
    /// item waits on. Once that closed wave is merged into `main`, its
    /// last push is an ancestor of `main`, so a commit built on `main`
    /// satisfies this for that finished slug.
    IfBuiltOn,
    /// Never: another line of work.
    No,
}

/// Whether `thread` (holding `claimed`, tied to `lineage`) may move a
/// `wip/<slug>` that `prior` pushed: [`may_continue`]'s ties, the threads
/// that started it however they did; or, for a closed item its own wait
/// on or of an outcome it works under, a commit built on that push. A
/// sibling for being one, an open item (waited on or of the same outcome),
/// or an item of another outcome: never.
pub(crate) fn continuation(prior: &PushRecord, thread: &str, claimed: &[String], lineage: &Lineage) -> Continuation {
    let tied = |items: &[String]| prior.item.as_ref().is_some_and(|item| items.contains(item));
    if prior.thread == thread || lineage.parents.contains(&prior.thread) || prior.parent.as_deref() == Some(thread) || tied(claimed) {
        Continuation::Yes
    } else if tied(&lineage.waited_on) || tied(&lineage.closed_kin) {
        Continuation::IfBuiltOn
    } else {
        Continuation::No
    }
}

/// The items of `project` no longer owed that the `claimed` ones wait on
/// (walked through open and resolved waits, transitively, bounded and
/// cycle-safe, an open item on the way never breaking the chain) and the
/// ones no longer owed under the outcomes the `claimed` ones are under.
/// `claimed` is the caller's own: never what the thread that started it
/// holds.
pub(crate) fn lineage_of(items: &[pill_proto::Item], project: &ProjectId, claimed: &[String], parents: Vec<String>) -> Lineage {
    let ours: HashMap<&str, &pill_proto::Item> = items.iter().filter(|item| item.project.as_ref() == Some(project)).map(|item| (item.id.as_str(), item)).collect();
    let mut seen: std::collections::HashSet<&str> = claimed.iter().map(String::as_str).collect();
    let mut frontier: Vec<&str> = claimed.iter().map(String::as_str).collect();
    let (mut waited_on, mut walked) = (Vec::new(), 0usize);
    'walk: for _ in 0..WAITS_DEPTH_MOST {
        let mut next = Vec::new();
        for id in frontier {
            let Some(item) = ours.get(id) else { continue };
            for wait in &item.waits_on {
                let pill_proto::WaitOn::Item { item: on } = &wait.on else { continue };
                let Some((&on, ancestor)) = ours.get_key_value(on.as_str()) else { continue };
                if seen.insert(on) {
                    if walked >= WAITS_ITEMS_MOST {
                        break 'walk;
                    }
                    walked += 1;
                    // Walked through either way; granted once no longer owed.
                    if !ancestor.state.owed() {
                        waited_on.push(on.to_owned());
                    }
                    next.push(on);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    let outcomes: Vec<&pill_proto::OutcomeId> = claimed.iter().filter_map(|id| ours.get(id.as_str())).filter_map(|item| item.outcome.as_ref()).collect();
    let mut closed_kin: Vec<String> = ours.values().filter(|item| !item.state.owed() && item.outcome.as_ref().is_some_and(|outcome| outcomes.contains(&outcome))).map(|item| item.id.to_string()).collect();
    closed_kin.sort();
    Lineage { parents, waited_on, closed_kin, ..Lineage::default() }
}

/// The other work of `project` a caller (`thread`, holding `claimed`: its
/// own claims and those of the thread that started it) has no say over, at
/// `now`: the items still owed it does not hold
/// ([`Lineage::owed_other_items`]), and the other threads holding the live
/// claim of an open one ([`Lineage::active_other_threads`]).
pub(crate) fn other_work(items: &[pill_proto::Item], project: &ProjectId, thread: &ThreadId, claimed: &[String], now: i64) -> (Vec<String>, Vec<String>) {
    let others = || items.iter().filter(|item| item.project.as_ref() == Some(project) && !claimed.iter().any(|held| held == item.id.as_str()));
    let mut owed: Vec<String> = others().filter(|item| item.state.owed()).map(|item| item.id.to_string()).collect();
    owed.sort();
    let mut threads: Vec<String> = others()
        .filter(|item| item.state == pill_proto::ItemState::Open)
        .filter_map(|item| item.claim.as_ref().filter(|claim| claim.lease_until > now && claim.thread != *thread))
        .map(|claim| claim.thread.to_string())
        .collect();
    threads.sort();
    threads.dedup();
    (owed, threads)
}

/// The items of `project` suspended on the caller's own work at `now`: open
/// (never parked), held by no other thread's live claim, and waiting, by a
/// wait still open, on an item of `own` (what `thread` itself holds) or on
/// another item so suspended (walked back from `own`, at most
/// [`WAITS_DEPTH_MOST`] steps and [`WAITS_ITEMS_MOST`] items, cycle-safe).
/// Never one of `own`. Past either bound an item reads as not suspended, so
/// its pushes stay walled.
///
/// It grants nothing by itself: such an item is not another line at work
/// ([`Lineage::owed_other_items`]), and its branch still moves on only by a
/// pull request's tie, so an item another merely depends on never pushes
/// to that one's branch. Who may say what an item waits on is held to its
/// own line (`WayIn::item_waits_its_own`).
pub(crate) fn waiting_on_own(items: &[pill_proto::Item], project: &ProjectId, own: &[String], thread: &ThreadId, now: i64) -> Vec<String> {
    let idle = |item: &pill_proto::Item| item.state == pill_proto::ItemState::Open && item.claim.as_ref().is_none_or(|claim| claim.lease_until <= now || claim.thread == *thread);
    // Each suspendable item, by the items it waits on.
    let mut waiters: HashMap<&str, Vec<&str>> = HashMap::new();
    for item in items.iter().filter(|item| item.project.as_ref() == Some(project) && idle(item)) {
        for wait in item.waits_on.iter().filter(|wait| wait.open()) {
            if let pill_proto::WaitOn::Item { item: on } = &wait.on {
                waiters.entry(on.as_str()).or_default().push(item.id.as_str());
            }
        }
    }
    let mut seen: std::collections::HashSet<&str> = own.iter().map(String::as_str).collect();
    let mut frontier: Vec<&str> = items.iter().filter(|item| item.project.as_ref() == Some(project)).map(|item| item.id.as_str()).filter(|id| seen.contains(id)).collect();
    let mut waiting = Vec::new();
    'walk: for _ in 0..WAITS_DEPTH_MOST {
        let mut next = Vec::new();
        for on in frontier {
            for waiter in waiters.get(on).into_iter().flatten() {
                if !seen.insert(*waiter) {
                    continue;
                }
                if waiting.len() >= WAITS_ITEMS_MOST {
                    break 'walk;
                }
                waiting.push((*waiter).to_owned());
                next.push(*waiter);
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    waiting.sort();
    waiting
}

/// The pull requests `links` (as the caller may see them) tie its `own`
/// items to in `project` ([`Lineage::own_prs`]), each on the host of the
/// account it is read with, the newest tied first; one of an account
/// unknown is left out.
pub(crate) fn own_prs_of(project: &ProjectId, own: &[String], links: &[pill_proto::PrLink], accounts: &[pill_proto::GitAccount]) -> Vec<OwnPr> {
    let mut links: Vec<&pill_proto::PrLink> = links.iter().filter(|link| link.project.as_ref() == Some(project) && link.item.as_ref().is_some_and(|item| own.iter().any(|held| held == item.as_str()))).collect();
    links.sort_by(|a, b| (b.created_rev, &b.id).cmp(&(a.created_rev, &a.id)));
    links
        .into_iter()
        .filter_map(|link| {
            let host = accounts.iter().find(|account| account.id == link.git_account).and_then(|account| forge_host(&account.host))?;
            Some(OwnPr {
                link: link.id.clone(),
                host,
                repo: normalize_repo_slug(&link.repo),
                number: link.number,
                state: link.state,
                read: link.checked_at.is_some(),
                branch: pr_head_branch(link.branch.as_deref()),
                fork: link.fork,
            })
        })
        .collect()
}

/// A repository path as compared with a pull request's: no surrounding
/// space, no leading or trailing `/`, no `.git`, lowercase.
pub(crate) fn normalize_repo_slug(s: &str) -> String {
    let s = s.trim().trim_end_matches('/').to_ascii_lowercase();
    let s = s.strip_suffix(".git").unwrap_or(&s);
    s.trim_matches('/').to_owned()
}

/// Whether the repository at `url` (a handoff's, as [`normal_url`] has it)
/// is the one a pull request names by `slug` (`owner/name`, or a nested
/// group's path): the whole path of a remote address, never a part of it;
/// a local path (a test's bare origin) by its last segments.
pub(crate) fn repo_matches(url: &str, slug: &str) -> bool {
    let slug = normalize_repo_slug(slug);
    if slug.is_empty() || !slug.contains('/') {
        return false;
    }
    let normal = normal_url(url).to_ascii_lowercase();
    if let Some((_, rest)) = normal.split_once("://") {
        if let Some((host, path)) = rest.split_once('/') {
            if !host.is_empty() && path.trim_matches('/') == slug {
                return true;
            }
        }
    }
    is_local_origin_url(url) && normal.ends_with(&format!("/{slug}"))
}

/// A repository path a pull request may be of: at least `owner/name`, no
/// part empty, no space, no scheme.
fn repo_path_ok(path: &str) -> bool {
    path.contains('/') && !path.contains("://") && !path.chars().any(char::is_whitespace) && path.split('/').all(|part| !part.is_empty())
}

/// A pull request's number: a whole number above zero.
fn pr_number(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok().filter(|n| *n > 0)
}

/// A pull request as `pr_ties_of` tells one from another: the forge's host
/// ([`forge_host`]) when known, its repository's path (lowercase) and its
/// number. The same path and number on two hosts are two pull requests.
pub(crate) type PrKey = (Option<String>, String, u64);

/// The host ([`forge_host`]), repository path (lowercase) and number of a
/// pull request's web address, `[https?://]<host>/<owner>/<repo...>/pull/<n>`
/// (or `/pulls/`, `/-/merge_requests/`, `/merge_requests/`), what follows the
/// number starting with `/`, `?` or `#` if anything does. Anything else:
/// none.
pub(crate) fn parse_pr_url(s: &str) -> Option<PrKey> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")).unwrap_or(&lower);
    if rest.contains("://") || rest.chars().any(char::is_whitespace) {
        return None;
    }
    // What follows the number: its query or fragment, or a page of it.
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let parts: Vec<&str> = rest.split('/').collect();
    // Its host, then the repository's path.
    if parts[0].is_empty() {
        return None;
    }
    for at in 3..parts.len().saturating_sub(1) {
        let marker = parts[at];
        if !matches!(marker, "pull" | "pulls" | "merge_requests") {
            continue;
        }
        let Some(number) = pr_number(parts[at + 1]) else { continue };
        let end = if marker == "merge_requests" && parts[at - 1] == "-" { at - 1 } else { at };
        let repo = parts[1..end].join("/");
        if repo_path_ok(&repo) {
            return Some((Some(forge_host(parts[0])?), repo, number));
        }
    }
    None
}

/// Whether a `Thing`'s kind says it is a pull (or merge) request.
pub(crate) fn is_pr_kind(kind: &str) -> bool {
    matches!(kind.trim().to_ascii_lowercase().as_str(), "pr" | "pull_request" | "pull-request" | "mr" | "merge_request" | "merge-request")
}

/// Whether the last state reported of a `Thing` says it is closed, merged,
/// locked or declined: no longer open, as `git::pr_state` reads a forge's.
fn thing_closed(thing: &pill_proto::Thing) -> bool {
    thing.state.as_deref().is_some_and(|state| matches!(state.trim().to_ascii_lowercase().as_str(), "closed" | "merged" | "locked" | "declined"))
}

/// Whether a `Thing` is an open pull request: never one reported closed or
/// merged; one by its kind, or by a pull request's address (its `url` or
/// its key). An issue, a ticket or anything else: never.
pub(crate) fn is_pr_thing(thing: &pill_proto::Thing) -> bool {
    !thing_closed(thing) && (is_pr_kind(&thing.kind) || thing.url.as_deref().and_then(parse_pr_url).is_some() || parse_pr_url(&thing.key).is_some())
}

/// The pull request a PR `Thing` names: by its address (with its host), or,
/// for a thing whose kind says it is a pull request alone, by a key such as
/// `owner/repo#12` (`gh:`, `gl:` and their kin before it, `!` for `#`),
/// which names no host: such a key never stands for a forge's read of a
/// pull request (`pr_ties_of` ties by it its finished peers alone).
pub(crate) fn parse_pr_ref(thing: &pill_proto::Thing) -> Option<PrKey> {
    if let Some(found) = thing.url.as_deref().and_then(parse_pr_url).or_else(|| parse_pr_url(&thing.key)) {
        return Some(found);
    }
    if !is_pr_kind(&thing.kind) {
        return None;
    }
    let key = thing.key.trim();
    let key = ["gh:", "github:", "gl:", "gitlab:", "gitea:", "pr:", "mr:"].iter().find_map(|prefix| key.strip_prefix(prefix)).unwrap_or(key);
    let (repo, number) = key.split_once(['#', '!'])?;
    let number = pr_number(number.trim())?;
    let repo = repo.trim();
    if !repo_path_ok(repo) {
        return None;
    }
    Some((None, normalize_repo_slug(repo), number))
}

/// A forge account's host as compared with an origin's: lowercase, with no
/// scheme, sign-in, path, port or trailing dot; none when empty.
pub(crate) fn forge_host(host: &str) -> Option<String> {
    let host = host.trim();
    let host = host.split_once("://").map_or(host, |(_, rest)| rest);
    let host = &host[..host.find(['/', '?', '#']).unwrap_or(host.len())];
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Whether the repository at `url` (a handoff's) is on `host` (a
/// [`forge_host`]); a local path (a test's bare origin, never pushed to by
/// a real hub) has none to compare.
pub(crate) fn host_matches(url: &str, host: &str) -> bool {
    if is_local_origin_url(url) {
        return true;
    }
    let normal = normal_url(url);
    normal.split_once("://").and_then(|(_, rest)| forge_host(rest)).is_some_and(|at| at == host)
}

/// A forge's head branch as compared with a branch pushed: no
/// `refs/heads/`, no surrounding space; none when empty.
fn pr_head_branch(branch: Option<&str>) -> Option<String> {
    let branch = branch?.trim();
    let branch = branch.strip_prefix("refs/heads/").unwrap_or(branch);
    (!branch.is_empty()).then(|| branch.to_owned())
}

/// The open pull requests the caller's `own` claimed items are tied to in
/// `project` ([`Lineage::pr_ties`]), by `pr_links` (the project's, as the
/// caller may see them) and by `item_things` linking them to an open PR
/// `Thing`:
///
/// - one tie per head branch the forge read of it (a `PrLink`'s
///   `branch`) in its own repository (the forge said it is no fork's:
///   `PrLink.fork` is `Some(false)`), on the host of the account it was
///   read with (`accounts`), so only that branch of that repository on
///   that host matches, whatever item it was pushed for;
/// - with none read, one tying the project's items no longer owed, or
///   `waiting` on the caller's own ([`waiting_on_own`]), that are
///   linked to the same PR `Thing` (`ItemThing`, the Hive's to make; a PR
///   `Thing` naming no repository and number ties by itself the same way),
///   and only when there are any. A `PrLink` the forge read no head of (a
///   worker's own say: any number, any item or thread it may see) ties
///   nothing, and its item never by that `PrLink` alone.
///
/// A pull request is its host, repository and number ([`PrKey`]): a
/// `PrLink`'s host is its account's, a PR `Thing`'s that of its address, so
/// the same `owner/name` and number on two forges never join. A `PrLink`
/// read with an account unknown ties nothing. A PR `Thing` named by a key
/// with no host (`gh:owner/repo#12`) never joins a `PrLink`'s head: it ties
/// its finished peers alone, those linked to a thing of the same key.
///
/// A pull request the forge or its `Thing` says is closed or merged ties
/// nothing: one closed on its host; one closed by a link of an account
/// unknown, or for a key with no host one closed on any, on every host.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pr_ties_of(
    items: &[pill_proto::Item],
    project: &ProjectId,
    own: &[String],
    waiting: &[String],
    pr_links: &[pill_proto::PrLink],
    item_things: &[pill_proto::ItemThing],
    things: &[pill_proto::Thing],
    accounts: &[pill_proto::GitAccount],
) -> Vec<PrTie> {
    use std::collections::{BTreeMap, BTreeSet, HashSet};
    let ours: HashMap<&str, &pill_proto::Item> = items.iter().filter(|item| item.project.as_ref() == Some(project)).map(|item| (item.id.as_str(), item)).collect();
    let own: HashSet<&str> = own.iter().map(String::as_str).filter(|id| ours.contains_key(id)).collect();
    if own.is_empty() {
        return Vec::new();
    }
    let things: HashMap<&str, &pill_proto::Thing> = things.iter().map(|thing| (thing.id.as_str(), thing)).collect();
    let links: Vec<&pill_proto::PrLink> = pr_links.iter().filter(|pr| pr.project.as_ref() == Some(project)).collect();
    let hosts: HashMap<&str, String> = accounts.iter().filter_map(|account| Some((account.id.as_str(), forge_host(&account.host)?))).collect();
    // A link's pull request, on its account's host; none for an account
    // unknown.
    let key_of = |pr: &pill_proto::PrLink| -> Option<PrKey> { Some((Some(hosts.get(pr.git_account.as_str())?.clone()), normalize_repo_slug(&pr.repo), pr.number)) };
    // Closed: on its host; and, by path and number alone, on any host (for
    // a key with no host, and for a link of an account unknown: everywhere).
    let mut closed: HashSet<PrKey> = HashSet::new();
    let mut closed_any: HashSet<(String, u64)> = HashSet::new();
    let mut closed_everywhere: HashSet<(String, u64)> = HashSet::new();
    for pr in links.iter().copied().filter(|pr| !pr.state.open()) {
        let path = (normalize_repo_slug(&pr.repo), pr.number);
        match key_of(pr) {
            Some(key) => {
                closed.insert(key);
            }
            None => {
                closed_everywhere.insert(path.clone());
            }
        }
        closed_any.insert(path);
    }
    let is_closed = |key: &PrKey| {
        let path = (key.1.clone(), key.2);
        match &key.0 {
            Some(_) => closed.contains(key) || closed_everywhere.contains(&path),
            None => closed_any.contains(&path),
        }
    };
    // The head branches the forge read of each open pull request, each on
    // the host it was read from: only a head in the pull request's own
    // repository (the forge said it is no fork's). A fork's head shares
    // nothing but its name with a branch of this repository; one the
    // forge has not said of yet, or read with an account unknown, ties
    // nothing.
    let mut heads: BTreeMap<PrKey, BTreeSet<String>> = BTreeMap::new();
    for pr in links.iter().copied().filter(|pr| pr.state.open()) {
        let Some(key) = key_of(pr) else { continue };
        let heads = heads.entry(key).or_default();
        if pr.fork == Some(false) {
            heads.extend(pr_head_branch(pr.branch.as_deref()));
        }
    }
    // The open PR things each item of the project is linked to.
    let pr_things: Vec<(&str, &pill_proto::Thing)> =
        item_things.iter().filter(|link| ours.contains_key(link.item.as_str())).filter_map(|link| things.get(link.thing.as_str()).filter(|thing| is_pr_thing(thing)).map(|thing| (link.item.as_str(), *thing))).collect();
    // A peer of a tie with no head read: an item no longer owed, or
    // suspended on the caller's own, never the caller's own.
    let finished = |item: &str| !own.contains(item) && ours.get(item).is_some_and(|row| !row.state.owed() || waiting.iter().any(|waits| waits == item));

    // The caller's own pull requests: by its PrLinks (of an account known),
    // by its PR things (those naming no repository and number, by the
    // thing alone).
    let mut keys: BTreeMap<PrKey, bool> = BTreeMap::new();
    let mut bare: BTreeSet<&str> = BTreeSet::new();
    for pr in links.iter().copied().filter(|pr| pr.state.open() && pr.item.as_ref().is_some_and(|item| own.contains(item.as_str()))) {
        if let Some(key) = key_of(pr) {
            keys.entry(key).or_insert(false);
        }
    }
    for (_, thing) in pr_things.iter().filter(|(item, _)| own.contains(item)) {
        match parse_pr_ref(thing) {
            // Tied by a PR thing on its own item: the Hive's link.
            Some(key) => {
                keys.insert(key, true);
            }
            None => {
                bare.insert(thing.id.as_str());
            }
        }
    }

    let mut ties = Vec::new();
    for (key, by_thing) in keys {
        if is_closed(&key) {
            continue;
        }
        // A key with no host has no forge's read of it: never a head.
        let read = key.0.as_ref().and_then(|_| heads.get(&key)).filter(|heads| !heads.is_empty());
        if let Some(read) = read {
            ties.extend(read.iter().map(|branch| PrTie { host: key.0.clone(), repo: Some(key.1.clone()), branch: Some(branch.clone()), items: Vec::new() }));
        } else if by_thing {
            let peers: BTreeSet<String> = pr_things.iter().filter(|(item, thing)| finished(item) && parse_pr_ref(thing).as_ref() == Some(&key)).map(|(item, _)| (*item).to_owned()).collect();
            if !peers.is_empty() {
                ties.push(PrTie { host: key.0.clone(), repo: Some(key.1.clone()), branch: None, items: peers.into_iter().collect() });
            }
        }
    }
    for thing in bare {
        let peers: BTreeSet<String> = item_things.iter().filter(|link| link.thing.as_str() == thing && finished(link.item.as_str())).map(|link| link.item.to_string()).collect();
        if !peers.is_empty() {
            ties.push(PrTie { host: None, repo: None, branch: None, items: peers.into_iter().collect() });
        }
    }
    ties
}

/// Whether `tie` covers `branch` of `repo` that `prior` pushed: on its
/// host and of its repository when it names them; its forge-verified head
/// branch exactly, when the forge read one; else a push for an item it
/// ties (a finished one). Never by the thread that pushed it.
pub(crate) fn pr_tie_matches(tie: &PrTie, repo: &str, branch: &str, prior: &PushRecord) -> bool {
    if tie.host.as_deref().is_some_and(|host| !host_matches(repo, host)) {
        return false;
    }
    if let Some(pr_repo) = &tie.repo {
        if !repo_matches(repo, pr_repo) {
            return false;
        }
    }
    match &tie.branch {
        Some(pr_branch) => branch == pr_branch,
        None => prior.item.as_ref().is_some_and(|item| !item.is_empty() && tie.items.contains(item)),
    }
}

/// A name safe as one part of a path: letters, digits, `_` and `-`.
fn safe_part(name: &str) -> String {
    let clean: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).collect();
    if clean.is_empty() {
        "_".into()
    } else {
        clean
    }
}

/// An address as compared with a project's repositories (which are always
/// `https://`): no user or key, scheme and host in lowercase, no trailing
/// `/` or `.git`; an `ssh://[user@]host[:port]/path` or scp-style
/// `[user@]host:path` address read as `https://host/path`, so a checkout
/// cloned over SSH is matched to its repository. For matching alone: the
/// hub only ever fetches the project's own address, never this one.
pub fn normal_url(url: &str) -> String {
    let url = url.trim();
    let (scheme, authority, path) = match url.split_once("://") {
        Some((scheme, rest)) => {
            let end = rest.find('/').unwrap_or(rest.len());
            let authority = rest[..end].rsplit_once('@').map_or(&rest[..end], |(_, host)| host);
            let scheme = scheme.to_ascii_lowercase();
            match scheme.as_str() {
                // SSH's port is no web port: the host alone.
                "ssh" | "git+ssh" | "ssh+git" => ("https".to_owned(), authority.split(':').next().unwrap_or_default().to_owned(), rest[end..].to_owned()),
                _ => (scheme, authority.to_owned(), rest[end..].to_owned()),
            }
        }
        None => match url.split_once(':') {
            // scp-style `[user@]host:path`: no `/` before the `:`.
            Some((before, after)) if !before.is_empty() && !before.contains('/') && !after.starts_with("//") => {
                let host = before.rsplit_once('@').map_or(before, |(_, host)| host);
                ("https".to_owned(), host.to_owned(), format!("/{}", after.trim_start_matches('/')))
            }
            _ => return url.trim_end_matches('/').trim_end_matches(".git").to_owned(),
        },
    };
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).trim_end_matches('/');
    format!("{scheme}://{}{path}", authority.to_ascii_lowercase())
}

/// Which handoff a call names: by its id; by its branch and a commit (a
/// full id or a prefix of 7 or more that names one commit alone); or by
/// its branch alone, the newest.
pub fn resolve(store: &Store, project: &str, handoff: Option<&str>, branch: Option<&str>, commit: Option<&str>, now: i64) -> Result<Handoff, String> {
    if let Some(id) = handoff {
        return store.get(project, id, now)?.ok_or_else(|| format!("no handoff {id} in this project (it may have expired past its 14 days or been evicted for space)"));
    }
    if let Some(commit) = commit {
        check_commit_prefix(commit)?;
    }
    if let Some(branch) = branch {
        check_git_ref_name(branch)?;
    }
    if branch.is_none() && commit.is_none() {
        return Err("name a handoff: `handoff`, or `branch` (and `commit`)".into());
    }
    let found = store.list(project, &Filter { branch: branch.map(str::to_owned), commit: commit.map(str::to_owned), limit: 1000, ..Filter::default() }, now)?;
    let Some(newest) = found.first() else {
        return Err(match (branch, commit) {
            (Some(b), Some(c)) => format!("no handoff of `{b}` at {c} in this project: list them with branch_list"),
            (Some(b), None) => format!("no handoff of `{b}` in this project: publish it first (branch_publish)"),
            (None, Some(c)) => format!("no handoff at {c} in this project"),
            (None, None) => unreachable!(),
        });
    };
    if commit.is_some() && found.iter().any(|h| h.commit != newest.commit) {
        return Err("that commit prefix names more than one handoff: give more of it".into());
    }
    Ok(newest.clone())
}

// --------------------------------------------------------------- the gate

/// What a caller may push to `origin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushPolicy {
    /// Any branch, a fast-forward: the member, and a project's own Hive
    /// (its project's Hive role, and not one that only reads).
    AnyBranch,
    /// A `wip/<slug>` branch, as `wip-push.sh` pushes one, or another
    /// unprotected branch it makes or its own line of work pushed through
    /// Pill (never a protected one, nor one on origin from elsewhere): every
    /// other thread of a project (a workhorse, a reviewer, a helper), and
    /// any of them, a Hive too, that a live routine's run began or turns.
    WipOnly,
    /// Nothing: a thread outside every project (Home), one that only
    /// reads, a contact's conversation, a routine's own thread and every
    /// thread it began, one on a routine's own turn or held by one, one a
    /// routine under test began or turns, anyone from outside (a refusal
    /// says which).
    Denied,
}

/// What `actor` may push.
pub fn push_policy(store: &pill_record::SqliteStore, actor: &Actor) -> Result<PushPolicy, pill_record::StoreError> {
    Ok(match actor {
        Actor::Member { .. } => PushPolicy::AnyBranch,
        Actor::Thread { thread } => match store.find::<pill_proto::Thread>(thread.as_str())? {
            Some(row) => policy_of(store, &row)?,
            None => PushPolicy::Denied,
        },
        _ => PushPolicy::Denied,
    })
}

/// What a thread may push, from its row.
pub fn policy_of(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<PushPolicy, pill_record::StoreError> {
    Ok(verdict_of(store, row)?.policy)
}

/// Why a thread may push no branch, if it may push none: the words added
/// to [`PUSH_REFUSED`] when it tries.
#[cfg(test)]
pub(crate) fn denial_of(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<Option<&'static str>, pill_record::StoreError> {
    Ok(verdict_of(store, row)?.denied)
}

/// Why a Hive's seat is capped as a worker is ([`PushPolicy::WipOnly`]:
/// `wip/<slug>` and other unprotected branches, never a protected one): a
/// live routine's run began or turns it.
const ROUTINE_CAP: &str = "routine provenance";

/// Why a contact's conversation may push nothing, and read nothing of
/// origin either ([`may_read`]).
const CONTACT_DENIAL: &str = "contact conversation";

/// What a thread may push, and why when that is less than its seat gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Verdict {
    policy: PushPolicy,
    /// Why it may push nothing, under [`PushPolicy::Denied`].
    denied: Option<&'static str>,
    /// Why a Hive's seat is held as a worker is (`wip/<slug>` and other
    /// unprotected branches), under [`PushPolicy::WipOnly`].
    capped: Option<&'static str>,
}

impl Verdict {
    fn denied(why: &'static str) -> Self {
        Verdict { policy: PushPolicy::Denied, denied: Some(why), capped: None }
    }

    fn may(policy: PushPolicy) -> Self {
        Verdict { policy, denied: None, capped: None }
    }
}

/// How far up the threads that began it (`origin` and `parent`) a thread
/// is walked for a routine's run, at most.
pub const ROUTINE_LINEAGE_MOST: usize = 32;

/// What a thread may push, or why it may push nothing. Nothing for a
/// thread outside every project, a contact's conversation, one that only
/// reads, one a routine holds, one on a routine's own turn, a routine's
/// thread or anything one of them began (however far down), and one a
/// routine under test began or turns. What a live routine's run began (or
/// turns) pushes as a worker does, even a Hive (`wip/<slug>` and other
/// unprotected branches, [`PushPolicy::WipOnly`]): a routine never pushes
/// `main` or another protected branch, and a Hive so capped says why
/// ([`ROUTINE_CAP`]). Every other Hive any branch, every other thread as a
/// worker.
fn verdict_of(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<Verdict, pill_record::StoreError> {
    if row.project.is_none() {
        return Ok(Verdict::denied("thread is in no project"));
    }
    if crate::targets::pinned(row).is_some() {
        return Ok(Verdict::denied(CONTACT_DENIAL));
    }
    if crate::runner::reads_only_of(store, row)? {
        return Ok(Verdict::denied("read-only role"));
    }
    if row.routine_hold.is_some() {
        return Ok(Verdict::denied("workspace routine hold"));
    }
    if matches!(row.turn_by, Some(Actor::Routine { .. })) {
        return Ok(Verdict::denied("routine run"));
    }
    if let Some(why) = routine_origin_lineage(store, row)? {
        return Ok(Verdict::denied(why));
    }
    if test_mode_routine(store, row)? {
        return Ok(Verdict::denied("routine test mode"));
    }
    let hive = crate::tools::hive_seat(store, row)?;
    if row.from_routine_turn.is_some() || row.turn_routine.is_some() {
        // A worker is held to wip/<slug> and other unprotected branches
        // already: only a Hive is capped.
        return Ok(Verdict { policy: PushPolicy::WipOnly, denied: None, capped: hive.then_some(ROUTINE_CAP) });
    }
    Ok(Verdict::may(if hive { PushPolicy::AnyBranch } else { PushPolicy::WipOnly }))
}

/// Whether `branch_push` refuses a thread for as long as it lives: it is
/// a routine's run or anything one began ([`routine_origin_lineage`]).
/// What its opening reads (`runner::context::sandbox_git_said`), so it is
/// never told to push; denials that hold for one turn (a routine's own
/// turn, a routine's hold, test mode) are left to [`verdict_of`] at the
/// push, so the opening holds turn after turn.
pub(crate) fn push_denied_by_lineage(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<bool, pill_record::StoreError> {
    Ok(routine_origin_lineage(store, row)?.is_some())
}

/// Why a thread is a routine's run, if it is: its own origin is a
/// routine's, or that of a thread that began it, walked up both its
/// `origin` and its `parent` (each thread once, at most
/// [`ROUTINE_LINEAGE_MOST`] up). A thread missing from the record ends its
/// branch of the walk; a lineage too deep to walk reads as a routine's.
fn routine_origin_lineage(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<Option<&'static str>, pill_record::StoreError> {
    fn up(thread: &pill_proto::Thread) -> impl Iterator<Item = ThreadId> + '_ {
        let origin = match &thread.origin {
            pill_proto::ThreadOrigin::Thread { thread } => Some(thread.clone()),
            _ => None,
        };
        origin.into_iter().chain(thread.parent.as_ref().map(|parent| parent.thread.clone()))
    }
    if matches!(row.origin, pill_proto::ThreadOrigin::Routine { .. }) {
        return Ok(Some("routine run"));
    }
    let mut seen = std::collections::HashSet::from([row.id.clone()]);
    let mut frontier: Vec<ThreadId> = up(row).filter(|id| !seen.contains(id)).collect();
    let mut hops = 0;
    while !frontier.is_empty() {
        hops += 1;
        if hops > ROUTINE_LINEAGE_MOST {
            return Ok(Some("thread lineage too deep to clear of a routine run"));
        }
        let mut next = Vec::new();
        for id in frontier {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(ancestor) = store.find::<pill_proto::Thread>(id.as_str())? else { continue };
            if matches!(ancestor.origin, pill_proto::ThreadOrigin::Routine { .. }) {
                return Ok(Some("helper of a routine run"));
            }
            next.extend(up(&ancestor).filter(|id| !seen.contains(id)));
        }
        frontier = next;
    }
    Ok(None)
}

/// Whether the routine that began this thread, or whose run its turn is
/// (or was last), is under test.
fn test_mode_routine(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<bool, pill_record::StoreError> {
    for routine in [&row.from_routine_turn, &row.turn_routine].into_iter().flatten() {
        if store.find::<pill_proto::Routine>(routine.as_str())?.is_some_and(|routine| routine.state == pill_proto::RoutineState::Test) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A refusal, with why the caller may push nothing when that is why
/// ([`PUSH_REFUSED`] or [`DELETE_REFUSED`] stays its first words), or why a Hive is capped as a
/// worker is (`wip/<slug>` and other unprotected branches) when that is why
/// (in place of [`WIP_ONLY`], which would call `main` the Hive's own).
fn refused_why(why: String, denied: Option<&str>, capped: Option<&str>) -> String {
    if let Some(denied) = denied.filter(|_| why == PUSH_REFUSED || why == DELETE_REFUSED) {
        return format!("{why}: {denied}");
    }
    match (capped, why.strip_suffix(WIP_ONLY)) {
        (Some(cap), Some(prefix)) => format!("{prefix}this Hive thread is capped to wip/<slug> and other unprotected branches alone, as a worker is ({cap})"),
        _ => why,
    }
}

/// A `git_tag` refusal, with why the caller may push nothing when that is
/// why, or why a Hive's seat is capped as a worker is when that is why (in
/// place of a bare [`TAG_REFUSED`], which would call it no Hive).
fn tag_refused_why(why: String, denied: Option<&str>, capped: Option<&str>) -> String {
    match (denied, capped) {
        (Some(denied), _) if why == TAG_REFUSED || why == TAG_LIST_REFUSED => format!("{why} ({denied})"),
        (_, Some(cap)) if why == TAG_REFUSED => format!("{TAG_REFUSED}; this Hive thread is capped as a worker is ({cap})"),
        _ => why,
    }
}

/// Why a branch is the Hive's alone, said to a caller held to wip and its
/// own branches: `only the Hive {does}` to a worker, and to a Hive's seat
/// so capped, that it is and why ([`ROUTINE_CAP`]).
fn hive_alone(capped: Option<&str>, does: &str) -> String {
    match capped {
        Some(cap) => format!("this Hive thread is capped as a worker is ({cap}), so only an uncapped Hive {does}"),
        None => format!("only the Hive {does}"),
    }
}

/// Where a push goes: the branch on origin (`main`, `wip/<slug>`) and,
/// for a wip branch, its slug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushTarget {
    pub branch: String,
    pub wip: Option<pill_git_handoff::wip::WipBranch>,
}

impl PushTarget {
    pub fn remote_ref(&self) -> String {
        format!("refs/heads/{}", self.branch)
    }
}

/// The branch `remote_branch` names, if `policy` may push it: checked
/// before anything is read, fetched or kept. Every name is read as it is
/// written, whoever calls: `wip/<slug>` (or `refs/heads/wip/<slug>`) is a
/// wip branch, held to its rules for everyone; any other name is that
/// branch on origin, never rewritten to a `wip/<slug>`. Under
/// [`PushPolicy::WipOnly`] a protected branch ([`is_protected_branch`]) is
/// refused here (a bare one that is a valid slug, `release-timing-guards`,
/// with a hint to name `wip/<slug>`), and origin's own default branch once
/// origin is asked; the Hive pushes one as a fast-forward alone. Never a
/// branch named `wip` itself (the namespace), a tag, another ref or a
/// forced refspec ([`named_branch`]), whoever pushes.
pub fn push_target(policy: PushPolicy, remote_branch: &str) -> Result<PushTarget, String> {
    if policy == PushPolicy::Denied {
        return Err(PUSH_REFUSED.into());
    }
    let named = remote_branch.trim();
    if named.starts_with('+') {
        return Err("a push is a fast-forward alone: never forced".into());
    }
    let worker = |why: String| if policy == PushPolicy::WipOnly { format!("{why}: {WIP_ONLY}") } else { why };
    let short = named.strip_prefix("refs/heads/").unwrap_or(named);
    if short.starts_with("wip/") {
        let wip = pill_git_handoff::wip::wip_slug(named).map_err(worker)?;
        return Ok(PushTarget { branch: wip.branch(), wip: Some(wip) });
    }
    let branch = named_branch(named).map_err(worker)?;
    // A branch `wip` would take the namespace every `wip/<slug>` lives in
    // (git refuses `wip/<slug>` beside it): refused to everyone. One there
    // already may still be deleted ([`rewrite_target`]).
    if branch.eq_ignore_ascii_case("wip") {
        return Err(format!("`{branch}` is the `wip/<slug>` namespace: name `wip/<slug>`"));
    }
    if policy == PushPolicy::WipOnly && is_protected_branch(&branch, None) {
        // `WIP_ONLY` stays last, so a capped Hive's refusal says why it is
        // capped in its place (`refused_why`).
        return Err(worker(match bare_wip_hint(named, short) {
            Some(wip) => format!("`{branch}` is a protected branch (for a wip branch, name `{wip}`)"),
            None => format!("`{branch}` is a protected branch"),
        }));
    }
    Ok(PushTarget { branch, wip: None })
}

/// The wip branch a bare one-part name would be (`wip/<name>`), when it is
/// a valid slug: said in a refusal of a protected branch so named, never
/// read as one.
fn bare_wip_hint(named: &str, short: &str) -> Option<String> {
    (!named.starts_with("refs/") && !short.contains('/') && pill_git_handoff::wip::wip_slug(short).is_ok()).then(|| format!("wip/{short}"))
}

/// The branch `remote_branch` names, for what replaces or deletes one
/// (`what`: `force_with_lease`, `branch_delete`), read as written as
/// [`push_target`] reads it: any branch but a protected one, whoever
/// calls, the Hive too (origin's own default branch is refused once origin
/// is asked, fail-closed); never for a caller that may push nothing.
pub fn rewrite_target(policy: PushPolicy, remote_branch: &str, what: &str) -> Result<PushTarget, String> {
    if policy == PushPolicy::Denied {
        return Err(if what == DELETE { DELETE_REFUSED } else { PUSH_REFUSED }.into());
    }
    let named = remote_branch.trim();
    let short = named.strip_prefix("refs/heads/").unwrap_or(named);
    let target = if short.starts_with("wip/") { push_target(policy, named)? } else { PushTarget { branch: named_branch(named)?, wip: None } };
    if is_protected_branch(&target.branch, None) {
        let hint = bare_wip_hint(named, short).map(|wip| format!("; for a wip branch, name `{wip}`")).unwrap_or_default();
        return Err(format!("{what} is never allowed on `{}`, a protected branch (main, master, trunk, develop, gh-pages, a release, or origin's default branch): the Hive's call too{hint}", target.branch));
    }
    Ok(target)
}

/// What a `branch_delete` names, each checked as [`rewrite_target`] checks
/// it, before anything is read: one `remote_branch` (with its own
/// `expected_sha`), or `remote_branches`, 1 to [`DELETE_BATCH_MOST`] names
/// each once (with `expected_shas`, a lease per branch named in it, read by
/// [`leased_branch`]), never both. A batch with one branch that may not be
/// deleted is refused whole.
pub(crate) fn delete_targets(policy: PushPolicy, args: &Value) -> Result<Vec<(PushTarget, Option<String>)>, String> {
    let single = arg(args, "remote_branch");
    let many = args.get("remote_branches").filter(|v| !v.is_null());
    let one_lease = lease_arg(args, "expected_sha")?;
    let leases = args.get("expected_shas").filter(|v| !v.is_null());
    match (single, many) {
        (Some(_), Some(_)) => Err("name `remote_branch` or `remote_branches`, not both".into()),
        (None, None) => Err("name the branch on origin: `remote_branch` (or up to 50 as `remote_branches`)".into()),
        (Some(branch), None) => {
            if leases.is_some() {
                return Err("`expected_shas` goes with `remote_branches`: name one branch's commit as `expected_sha`".into());
            }
            Ok(vec![(rewrite_target(policy, branch, DELETE)?, one_lease)])
        }
        (None, Some(many)) => {
            if one_lease.is_some() {
                return Err("`expected_sha` goes with `remote_branch`: name each branch's commit in `expected_shas`".into());
            }
            let names = many.as_array().ok_or("`remote_branches` is a list of branch names")?;
            if names.is_empty() || names.len() > DELETE_BATCH_MOST {
                return Err(format!("`remote_branches` names 1 to {DELETE_BATCH_MOST} branches, not {}", names.len()));
            }
            let mut targets: Vec<(PushTarget, Option<String>)> = Vec::with_capacity(names.len());
            for name in names {
                let name = name.as_str().ok_or("`remote_branches` is a list of branch names")?;
                let target = rewrite_target(policy, name, DELETE)?;
                if targets.iter().any(|(seen, _)| seen.branch == target.branch) {
                    return Err(format!("`{}` is named twice in `remote_branches`", target.branch));
                }
                targets.push((target, None));
            }
            if let Some(leases) = leases {
                let leases = leases.as_object().ok_or("`expected_shas` maps a branch to its 40-hex commit")?;
                let mut leased: HashMap<String, &str> = HashMap::new();
                for (name, sha) in leases {
                    let branch = leased_branch(policy, name, &targets)?;
                    if let Some(first) = leased.insert(branch.clone(), name.as_str()) {
                        return Err(format!("`expected_shas` names `{branch}` twice (as `{first}` and `{name}`): name each branch once"));
                    }
                    let lease = lease_arg(&json!({ "expected_shas": sha }), "expected_shas")?.ok_or_else(|| format!("`expected_shas`: `{branch}` names no commit"))?;
                    let Some(slot) = targets.iter_mut().find(|(target, _)| target.branch == branch) else {
                        return Err(format!("`expected_shas` names `{branch}`, which `remote_branches` does not"));
                    };
                    slot.1 = Some(lease);
                }
            }
            Ok(targets)
        }
    }
}

/// The branch an `expected_shas` key names, checked as [`rewrite_target`]
/// checks it: the one it says as written when that is of `targets`, else,
/// for a key that is itself a JSON string (`"feat/a"`, its quotes in the
/// key, as Antigravity has sent them), the one inside its quotes. A branch
/// whose own name has the quotes is so matched first.
fn leased_branch(policy: PushPolicy, name: &str, targets: &[(PushTarget, Option<String>)]) -> Result<String, String> {
    let written = rewrite_target(policy, name, DELETE).map(|target| target.branch);
    if written.as_ref().is_ok_and(|branch| targets.iter().any(|(target, _)| target.branch == *branch)) {
        return written;
    }
    let trimmed = name.trim();
    let quoted = trimmed.starts_with('"') && trimmed.ends_with('"');
    match quoted.then(|| serde_json::from_str::<String>(trimmed).ok()).flatten() {
        Some(inner) => rewrite_target(policy, &inner, DELETE).map(|target| target.branch),
        None => written,
    }
}

/// Why a `git_fetch` that checks out is refused to a thread that only reads.
const READER_CHECKOUT: &str = "this thread only reads: origin's branch, tag or commit is fetched for it, never checked out (leave `checkout` off)";

/// Whether a thread may read origin (`git_remote_refs`, `git_fetch`): any
/// of a project's threads, one that only reads too, but never a contact's
/// conversation.
fn may_read(denied: Option<&str>) -> Result<(), String> {
    if denied == Some(CONTACT_DENIAL) {
        return Err(READ_REFUSED.into());
    }
    Ok(())
}

/// What `git_tag` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TagAction {
    List,
    Push,
    Delete,
}

/// The action a `git_tag` call asks, if `policy` may: a list for any of a
/// project's threads that may push (a reader reads tags with
/// `git_remote_refs`), a push or a deletion for the Hive alone
/// ([`PushPolicy::AnyBranch`]). Its tag is named for a push or a deletion.
pub(crate) fn tag_gate(policy: PushPolicy, args: &Value) -> Result<TagAction, String> {
    let action = match arg(args, "action") {
        Some("list") | None => TagAction::List,
        Some("push") => TagAction::Push,
        Some("delete") => TagAction::Delete,
        Some(other) => return Err(format!("`action` is list, push or delete, not `{}`", other.chars().take(40).collect::<String>())),
    };
    if policy == PushPolicy::Denied {
        return Err(if action == TagAction::List { TAG_LIST_REFUSED.into() } else { TAG_REFUSED.into() });
    }
    if action != TagAction::List {
        if policy != PushPolicy::AnyBranch {
            return Err(TAG_REFUSED.into());
        }
        // A release tag is never pushed or deleted, the Hive's call too; a
        // tag never takes a protected branch's name.
        let tag = arg(args, "tag").ok_or("name the tag: `tag`")?;
        if action == TagAction::Push {
            pushable_tag(tag)?;
        } else {
            let tag = named_tag(tag)?;
            if is_protected_tag(&tag) {
                return Err(release_tag_refused(&tag, "deleted"));
            }
        }
    }
    Ok(action)
}

/// A lease a call names (`force_with_lease`, `expected_sha`): none when it
/// is left out or null, else a full 40-hex commit id that is not all
/// zeros; never a fallback to no lease.
fn lease_arg(args: &Value, name: &str) -> Result<Option<String>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(sha)) => {
            let sha = sha.trim();
            check_lease(sha).map_err(|why| format!("`{name}`: {why}"))?;
            Ok(Some(sha.to_owned()))
        }
        Some(_) => Err(format!("`{name}` is a full 40-hex commit id")),
    }
}

/// Of a project's repositories (`urls`), the one `repo` names: its address
/// (any form), else the one whose path ends with it (`owner/name`, `name`),
/// else the one whose address holds it; with none named, the only one.
/// None, or more than one, is refused, naming them.
pub fn pick_repo(urls: &[String], repo: Option<&str>) -> Result<String, String> {
    let named = |found: &[&String]| found.iter().map(|url| git_url_without_credentials(url)).collect::<Vec<_>>().join(", ");
    let Some(repo) = repo.map(str::trim).filter(|repo| !repo.is_empty()) else {
        return match urls {
            [] => Err("this project has no repository: add one in the project's settings".into()),
            [one] => Ok(normal_url(one)),
            many => Err(format!("this project has {} repositories ({}): name one as `repo`", many.len(), named(&many.iter().collect::<Vec<_>>()))),
        };
    };
    let wanted = normal_url(repo).to_ascii_lowercase();
    let tail = repo.trim_end_matches('/').trim_end_matches(".git").trim_matches('/').to_ascii_lowercase();
    let normal: Vec<(String, &String)> = urls.iter().map(|url| (normal_url(url).to_ascii_lowercase(), url)).collect();
    let tests: [&dyn Fn(&str) -> bool; 3] = [&|url: &str| url == wanted, &|url: &str| !tail.is_empty() && url.ends_with(&format!("/{tail}")), &|url: &str| !tail.is_empty() && url.contains(tail.as_str())];
    for test in tests {
        let found: Vec<&String> = normal.iter().filter(|(url, _)| test(url.as_str())).map(|(_, url)| *url).collect();
        match found.as_slice() {
            [] => continue,
            [one] => return Ok(normal_url(one)),
            many => return Err(format!("`{repo}` names more than one of this project's repositories ({}): give more of it", named(many))),
        }
    }
    Err(format!("`{repo}` is not one of this project's repositories ({})", named(&urls.iter().collect::<Vec<_>>())))
}

// ----------------------------------------------------------------- tools

/// The handoff tools, as a thread is offered them.
pub fn specs() -> Vec<ToolSpec> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    vec![
        ToolSpec {
            name: PUBLISH.to_owned(),
            description: "Publish this thread's committed branch to the hub as a handoff other threads fetch anywhere (never pushed to origin). Uncommitted changes are left out.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "folder": text("The repository's folder, inside this thread's. Default: its folder."),
                    "branch": text("Default: the branch checked out."),
                    "base": text("Base ref/commit before `branch` (must precede it). Default: origin/main's merge base; without origin, make a base commit on `main` and pass `base: \"main\"`."),
                    "item": {
                        "type": ["string", "null"],
                        "description": "The item it is for. Default: the single item this thread (or its parent) holds; of several, this thread's own one. Pass null to publish without linking an item.",
                    },
                    "repo": text("Of several repositories in the folder, which (its name)."),
                    "note": text("A line for whoever fetches it."),
                },
            })),
            label: Some("Published a branch".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: FETCH.to_owned(),
            description: "Fetch a published branch handoff into this thread's repository (by `handoff`, or `branch` and `commit` (full or 7+ hex), or `branch` for the newest), onto refs/pill/handoffs/<branch>. A shallow checkout gets the missing base too.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "handoff": text("Its id, `gho_…`."),
                    "branch": text("Its branch."),
                    "commit": text("Its commit: full, or 7+ hex."),
                    "folder": text("The repository's folder, inside this thread's; an empty or new one is made one."),
                    "ref_name": text("Where it lands: under refs/pill/handoffs/ or refs/heads/. Default: refs/pill/handoffs/<branch>."),
                    "checkout": { "type": "boolean", "description": "Check it out too. Default false; refused to a thread that only reads." },
                },
            })),
            label: Some("Fetched a branch".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: LIST.to_owned(),
            description: "List this project's published branch handoffs, newest first.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "branch": text("Only this branch."),
                    "commit": text("Only this commit (7+ hex)."),
                    "item": text("Only for this item."),
                    "repo": text("Only this repository (part of its address)."),
                    "thread": text("Only from this thread."),
                    "limit": { "type": "integer", "description": "1 to 100. Default 20." },
                    "include_auto": { "type": "boolean", "description": "Also the hub's sandbox backups. Default false." },
                },
            })),
            label: Some("Listed branch handoffs".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: PUSH.to_owned(),
            description: "Push a published handoff to origin with the hub's Git key, as a fast-forward. Threads and routine-provenance Hive threads push wip/<slug> and other unprotected branches they make or own; an uncapped Hive any branch. `force_with_lease` replaces a rewritten unprotected branch (never main, a release or the default branch). With `no_ai_attribution`, AI-attributed commits are refused.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "handoff": text("Its id, `gho_…`."),
                    "branch": text("Its branch."),
                    "commit": text("Its commit: full, or 7+ hex."),
                    "remote_branch": text("The branch on origin: `wip/<slug>`, `feat/x`, or (an uncapped Hive) e.g. `main`."),
                    "repo": text("Its repository (part of its address), to make sure."),
                    "force_with_lease": text("Replace the branch only if origin is still at this exact 40-hex commit SHA."),
                },
                "required": ["remote_branch"],
            })),
            label: Some("Pushed a branch".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: DELETE.to_owned(),
            description: "Delete unprotected branches on origin with the hub's Git key, each leased: threads and routine-provenance Hive threads their own, an uncapped Hive any; never main, a release or the default branch. Up to 50 at once in `remote_branches`, all checked before any is deleted.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "remote_branch": text("The branch on origin to delete."),
                    "remote_branches": { "type": "array", "items": { "type": "string" }, "description": "Instead: 1 to 50 branches to delete." },
                    "repo": text("Its repository (part of its address); required when the project has more than one repository."),
                    "expected_sha": text("Delete only if origin's branch is still at this exact 40-hex commit SHA."),
                    "expected_shas": { "type": "object", "description": "With `remote_branches`: branch to the 40-hex SHA it must still be at." },
                },
            })),
            label: Some("Deleted a branch".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: REMOTE_REFS.to_owned(),
            description: "List origin's default branch, branches and tags with their SHAs (annotated tags peeled), read by the hub with the project's Git key.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["all", "heads", "tags"], "description": "Default all." },
                    "prefix": text("Only names starting with this."),
                    "repo": text("Its repository (owner/name), of several."),
                    "limit": { "type": "integer", "description": "1 to 1000. Default 200." },
                },
            })),
            label: Some("Read origin's refs".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: GIT_FETCH.to_owned(),
            description: "Fetch an origin branch, tag or commit into this thread's repository through the hub (a shallow checkout gets the history it needs), onto refs/remotes/origin/<branch>, refs/tags/<tag> or refs/pill/handoffs/commits/<short>. Default: origin's default branch.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "branch": text("The branch on origin."),
                    "tag": text("Instead: the tag."),
                    "commit": text("Instead: a full 40-hex commit id on origin."),
                    "repo": text("Its repository (owner/name), of several. Default: the one `folder` (left out: this thread's own folder) is a checkout of."),
                    "folder": text("The repository's folder, inside this thread's."),
                    "target_ref": text("Where it lands instead: under refs/remotes/origin/, refs/tags/, refs/pill/handoffs/ or refs/heads/."),
                    "checkout": { "type": "boolean", "description": "Check it out too. Default false; refused to a thread that only reads." },
                    "unshallow": { "type": "boolean", "description": "Deepen a shallow checkout to full history. Past 128 MiB or 50,000 commits it deepens a window per call: re-run until .git/shallow is gone. Default false." },
                },
            })),
            label: Some("Fetched from origin".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: GIT_TAG.to_owned(),
            description: "Origin's tags: list them; or (an uncapped Hive) push a new one at a handoff's or origin's commit, lightweight or annotated, never over an existing tag, or delete one, leased.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "push", "delete"], "description": "Default list." },
                    "tag": text("The tag, for push and delete."),
                    "handoff_id": text("Push: at this handoff's commit, `gho_…`."),
                    "commit": text("Push: at this 40-hex commit on origin."),
                    "message": text("Push: an annotated tag's message."),
                    "expected_sha": text("Delete only if the tag is still at this 40-hex SHA."),
                    "prefix": text("List: only tags starting with this."),
                    "repo": text("Its repository (owner/name), of several."),
                    "limit": { "type": "integer", "description": "List: 1 to 1000. Default 200." },
                },
            })),
            label: Some("Changed origin's tags".to_owned()),
            reads: false,
        },
    ]
}

/// Whether a tool is one of these.
pub fn is_tool(tool: &str) -> bool {
    TOOLS.contains(&tool)
}

fn arg<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// The item a publish names, as its `item` says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestedItem<'a> {
    /// Left out: the one item the thread (or the thread that started it)
    /// holds, when it holds exactly one; of several, the thread's own, when
    /// it claims exactly one and sees it ([`inherited_item`]).
    Inherited,
    /// `null` (or an empty string): no item, whatever the thread holds.
    Unlinked,
    /// An id: that item, which the thread (or the thread that started it)
    /// must hold, and the thread see.
    Named(&'a str),
}

/// Why a publish's `item` is refused when it is neither an id nor `null`.
pub(crate) const ITEM_NOT_AN_ID: &str = "`item` must be an item id string or `null` (pass `item: null` to publish without linking an item)";

/// A publish's `item`, read the one way the pre-check before a machine is
/// asked and the publish itself both read it.
pub(crate) fn parse_publish_item(args: &Value) -> Result<RequestedItem<'_>, String> {
    match args.get("item") {
        None => Ok(RequestedItem::Inherited),
        Some(Value::Null) => Ok(RequestedItem::Unlinked),
        Some(Value::String(item)) => match item.trim() {
            "" => Ok(RequestedItem::Unlinked),
            item => Ok(RequestedItem::Named(item)),
        },
        Some(_) => Err(ITEM_NOT_AN_ID.to_owned()),
    }
}

/// Who calls, as the record knows them: the thread's project, and whether
/// it may push.
pub(crate) struct Caller {
    project: ProjectId,
    policy: PushPolicy,
    /// Why it may push nothing, under [`PushPolicy::Denied`].
    denied: Option<&'static str>,
    /// Why a Hive is held as a worker is (`wip/<slug>` and other
    /// unprotected branches), under [`PushPolicy::WipOnly`].
    capped: Option<&'static str>,
    /// The thread that started this one, when one did.
    parent: Option<ThreadId>,
    /// The open items of its project that it, or the thread that started
    /// it, holds the claim of now: what it may say it works on.
    claimed_items: Vec<String>,
    /// Those of [`Caller::claimed_items`] whose claim is its own, not that
    /// of the thread that started it.
    own_claimed_items: Vec<String>,
    /// What else ties it to earlier work: never what it may say it works on.
    lineage: Lineage,
    /// Its role only reads: a fetch is made for it, never checked out.
    reads_only: bool,
}

/// The open items of `project` whose claim `thread` (or `parent`, the
/// thread that started it) holds, its lease not run out, of `items` (every
/// item, or those read for the two of them by the `claim_thread` index).
fn claimed_items(items: &[pill_proto::Item], project: &ProjectId, thread: &ThreadId, parent: Option<&ThreadId>, now: i64) -> Vec<String> {
    let mut held: Vec<String> = items
        .iter()
        .filter(|item| item.state == pill_proto::ItemState::Open && item.project.as_ref() == Some(project))
        .filter(|item| item.claim.as_ref().is_some_and(|claim| claim.lease_until > now && (claim.thread == *thread || Some(&claim.thread) == parent)))
        .map(|item| item.id.to_string())
        .collect();
    held.sort();
    held
}

/// Where an item a thread named to publish for stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ItemStanding {
    /// Open in the thread's project, its claim no one's (none, or its
    /// lease ran out).
    Unclaimed,
    /// Open in the thread's project, its claim another thread's: which, when
    /// the thread asking sees it; `None` when it does not, never told who.
    HeldBy(Option<ThreadId>),
    /// The thread's project's, but no longer open: its state.
    NotOpen(&'static str),
    /// No item of the thread's project that it sees goes by it.
    Unknown,
}

/// Threads and items, by their ids: those an answer or a refusal would name,
/// or those of them its caller sees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Named {
    pub threads: BTreeSet<ThreadId>,
    pub items: BTreeSet<ItemId>,
}

impl Named {
    fn is_empty(&self) -> bool {
        self.threads.is_empty() && self.items.is_empty()
    }
}

/// Those of `asked` the thread `caller` sees, as its reads have it
/// ([`crate::reads::threads_and_items_seen`], read once for them all; not at
/// all for none): no thread across a sealed wall, a conversation of the
/// assistant's held from it, nor one no longer there; and no item of a
/// project it does not see, owed by such a thread, nor one not there.
fn named_seen(store: &pill_record::SqliteStore, caller: &ThreadId, asked: Named) -> Result<Named, pill_record::StoreError> {
    if asked.is_empty() {
        return Ok(asked);
    }
    let Some(row) = store.find::<pill_proto::Thread>(caller.as_str())? else { return Ok(Named::default()) };
    let (threads, items) = crate::reads::threads_and_items_seen(store, &row, asked.threads, asked.items)?;
    Ok(Named { threads, items })
}

/// Which threads and items an answer or a refusal may name to the thread
/// `caller`: itself, and those of the ones asked about it sees.
struct Seen {
    caller: ThreadId,
    named: Named,
}

impl Seen {
    /// Asks `remotes` once for all of `threads` but the caller itself and
    /// all of `items`, and not at all when there is none. A failed read
    /// (logged) is nothing seen, never a call's failure: nor is what is no
    /// thread's or item's id.
    async fn of<'a>(remotes: &dyn Remotes, caller: &ThreadId, threads: impl IntoIterator<Item = &'a str>, items: impl IntoIterator<Item = &'a str>) -> Seen {
        Seen { caller: caller.clone(), named: Named::default() }.also(remotes, threads, items).await
    }

    /// [`Seen::of`], for more of them: asked only of those not known to be
    /// seen already.
    async fn also<'a>(mut self, remotes: &dyn Remotes, threads: impl IntoIterator<Item = &'a str>, items: impl IntoIterator<Item = &'a str>) -> Seen {
        let asked = Named {
            threads: threads.into_iter().filter(|thread| !self.has(thread)).filter_map(|thread| ThreadId::parse(thread).ok()).collect(),
            items: items.into_iter().filter(|item| !self.has_item(item)).filter_map(|item| ItemId::parse(item).ok()).collect(),
        };
        if !asked.is_empty() {
            match remotes.named_seen(asked).await {
                Ok(seen) => {
                    self.named.threads.extend(seen.threads);
                    self.named.items.extend(seen.items);
                }
                Err(why) => eprintln!("pill-hub: the threads and items {} sees could not be read, so a branch handoff tool's answer, list filter, refusal or choice of the item a publish left out takes those it asked about for unseen (that handoff may be kept with no item): {why}", self.caller),
            }
        }
        self
    }

    fn has(&self, thread: &str) -> bool {
        thread == self.caller.as_str() || self.named.threads.iter().any(|seen| seen.as_str() == thread)
    }

    fn has_item(&self, item: &str) -> bool {
        self.named.items.iter().any(|seen| seen.as_str() == item)
    }

    /// `handoff` as a tool answers with it.
    fn json(&self, handoff: &Handoff) -> Value {
        handoff.json(self.has(&handoff.source_thread), handoff.item.as_deref().is_some_and(|item| self.has_item(item)))
    }
}

/// Where `item`, which a publish names, stands for `caller`, a thread of
/// `project`. An item of another project is [`ItemStanding::Unknown`], as is
/// one `caller` does not see ([`named_seen`]) and one there is none of: how
/// it stands and who holds it are never told, nor a holder `caller` does not
/// see.
fn item_standing(store: &pill_record::SqliteStore, caller: &ThreadId, project: &ProjectId, item: &str, now: i64) -> Result<ItemStanding, pill_record::StoreError> {
    let Some(row) = store.find::<pill_proto::Item>(item)?.filter(|row| row.project.as_ref() == Some(project)) else { return Ok(ItemStanding::Unknown) };
    let holder = row.claim.filter(|claim| claim.lease_until > now).map(|claim| claim.thread);
    let seen = named_seen(store, caller, Named { threads: holder.iter().cloned().collect(), items: BTreeSet::from([row.id.clone()]) })?;
    if !seen.items.contains(&row.id) {
        return Ok(ItemStanding::Unknown);
    }
    if row.state != pill_proto::ItemState::Open {
        return Ok(ItemStanding::NotOpen(row.state.as_str()));
    }
    Ok(match holder {
        Some(holder) => ItemStanding::HeldBy(seen.threads.contains(&holder).then_some(holder)),
        None => ItemStanding::Unclaimed,
    })
}

/// The refusal of a publish for an `item` the thread does not hold, or does
/// not see (held or not, it is [`ItemStanding::Unknown`]): where it stands,
/// when known, and the way on. The claim is never taken for it.
pub(crate) fn unheld_item(item: &str, standing: Option<&ItemStanding>) -> String {
    let item = item.chars().filter(|c| !c.is_control()).take(64).collect::<String>();
    let without = "or pass `item: null` to publish without linking an item";
    match standing {
        Some(ItemStanding::Unclaimed) => format!("`{item}` is unclaimed, so this thread does not hold it: claim it first (`item_claim`), then publish again, {without}"),
        Some(ItemStanding::HeldBy(holder)) => {
            let (by, holder) = holder.as_ref().map_or(("another thread", "its holder"), |holder| (holder.as_str(), holder.as_str()));
            format!("`{item}` is held by {by}, not by this thread (or the thread that started it): only its holder publishes for it ({holder} hands it on by releasing it (`item_release`), then this thread claims it (`item_claim`)); {without}")
        }
        // A parked item is neither reopened nor claimed, and a worker never
        // wakes it: it comes back when due, or by its project's Hive.
        Some(ItemStanding::NotOpen("later")) => {
            format!("`{item}` is parked (later), so no thread holds it: it comes back when its wake is due, or its project's Hive brings it back sooner; then this thread claims it (`item_claim`), {without}")
        }
        Some(ItemStanding::NotOpen(state)) => format!("`{item}` is {state}, no longer open, so no thread holds it: reopen it (`item_reopen`) and claim it (`item_claim`), {without}"),
        Some(ItemStanding::Unknown) => format!("`{item}` is no item of this thread's project: check its id (`record_rows` with `collection: \"items\"`), {without}"),
        None => format!("`{item}` is not an item this thread (or the thread that started it) holds the claim of: claim it first (`item_claim`), {without}"),
    }
}

async fn caller(way: &WayIn, thread: &ThreadId, with_lineage: bool) -> Result<Caller, String> {
    let of = thread.clone();
    let now = now_of(way);
    way.record.read(move |store| caller_from_store(store, &of, now, with_lineage)).await.map_err(|e| e.to_string())?
}

/// Who `thread` is, read from the record at `now`: its project, what it
/// may push, the thread that started it, the items it (or that thread)
/// holds, and, `with_lineage` (a push's gate alone reads it), what else ties
/// it to earlier work. Why not, when it is no thread or in no project.
pub(crate) fn caller_from_store(store: &pill_record::SqliteStore, thread: &ThreadId, now: i64, with_lineage: bool) -> Result<Result<Caller, String>, pill_record::StoreError> {
    let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(Err(format!("there is no thread {thread}"))) };
    let Some(project) = row.project.clone() else { return Ok(Err("branch handoffs are a project's: this thread is in none".into())) };
    let Verdict { policy, denied, capped } = verdict_of(store, &row)?;
    let parent = match &row.origin {
        pill_proto::ThreadOrigin::Thread { thread } => Some(thread.clone()),
        _ => None,
    };
    // The open items it, or the thread that started it, claims: read
    // through the `claim_thread` index, never every item of the workspace.
    let mut held = store.open_items_claimed_by(thread)?;
    if let Some(parent) = parent.as_ref().filter(|parent| *parent != thread) {
        held.extend(store.open_items_claimed_by(parent)?);
    }
    let claimed = claimed_items(&held, &project, thread, parent.as_ref(), now);
    let own = claimed_items(&held, &project, thread, None, now);
    let lineage = if with_lineage {
        // Started by a thread, or a helper or handoff of one: either. A
        // fork is a thread of its own.
        let mut parents: Vec<String> = parent.iter().map(ThreadId::to_string).collect();
        if let Some(of) = row.parent.as_ref().filter(|p| matches!(p.parent_as, pill_proto::ParentAs::Helper | pill_proto::ParentAs::Handoff)).map(|p| p.thread.to_string()) {
            if !parents.contains(&of) {
                parents.push(of);
            }
        }
        if policy == PushPolicy::WipOnly {
            // What ties it to earlier work weighs the project's other
            // items, closed ones too: read whole on this path alone. By its
            // own claims: never the waits or the outcomes of the work the
            // thread that started it holds.
            let items = store.all::<pill_proto::Item>()?;
            let mut lineage = lineage_of(&items, &project, &own, parents);
            (lineage.owed_other_items, lineage.active_other_threads) = other_work(&items, &project, thread, &claimed, now);
            // Suspended on its own work: no line still at work, though owed.
            let waiting = waiting_on_own(&items, &project, &own, thread, now);
            lineage.owed_other_items.retain(|owed| !waiting.contains(owed));
            lineage.holds_nothing = own.is_empty();
            if !own.is_empty() {
                // The project's pull request ties, as this thread may see
                // them (a sealed compartment's account or PR never
                // crosses), and the PR things its items are linked to.
                let links: Vec<pill_proto::PrLink> = store.all::<pill_proto::PrLink>()?.into_iter().filter(|link| link.project.as_ref() == Some(&project)).collect();
                let links = store.pr_links_seen_by(thread, links, now)?;
                let ours: std::collections::HashSet<&str> = items.iter().filter(|item| item.project.as_ref() == Some(&project)).map(|item| item.id.as_str()).collect();
                let item_things: Vec<pill_proto::ItemThing> = store.all::<pill_proto::ItemThing>()?.into_iter().filter(|link| ours.contains(link.item.as_str())).collect();
                let mut ids: Vec<&str> = item_things.iter().map(|link| link.thing.as_str()).collect();
                ids.sort_unstable();
                ids.dedup();
                let mut things = Vec::with_capacity(ids.len());
                for id in ids {
                    things.extend(store.find::<pill_proto::Thing>(id)?);
                }
                // The accounts the links were read with: their hosts.
                let mut ids: Vec<&str> = links.iter().map(|link| link.git_account.as_str()).collect();
                ids.sort_unstable();
                ids.dedup();
                let mut accounts = Vec::with_capacity(ids.len());
                for id in ids {
                    accounts.extend(store.find::<pill_proto::GitAccount>(id)?);
                }
                lineage.own_prs = own_prs_of(&project, &own, &links, &accounts);
                lineage.pr_ties = pr_ties_of(&items, &project, &own, &waiting, &links, &item_things, &things, &accounts);
                if !lineage.pr_ties.is_empty() {
                    for other in &lineage.active_other_threads {
                        // A claim's thread the record no longer has reads
                        // as a worker's: a wall fails closed.
                        let worker = match store.find::<pill_proto::Thread>(other)? {
                            Some(other_row) => !crate::tools::hive_seat(store, &other_row)?,
                            None => true,
                        };
                        if worker {
                            lineage.active_other_workers.push(other.clone());
                        }
                    }
                }
            }
            lineage
        } else {
            // Any branch, or none: no line of work gates it. The threads
            // that started it alone, as its pushes record them.
            Lineage { parents, ..Lineage::default() }
        }
    } else {
        Lineage::default()
    };
    let reads_only = crate::runner::reads_only_of(store, &row)?;
    Ok(Ok(Caller { project, policy, denied, capped, parent, claimed_items: claimed, own_claimed_items: own, lineage, reads_only }))
}

/// The machine a thread runs on, if it takes handoffs. An Agent-Managed
/// server that does not take its work (it left that project) is none, and
/// is never named, connected or away.
async fn node_of(way: &WayIn, thread: &ThreadId) -> Result<(NodeId, Arc<crate::files::Files>), String> {
    let files = way.files.get().cloned().ok_or("this hub reaches no machines yet")?;
    let on_none = || format!("thread {thread} is on no machine yet: send it a message first");
    let node = way.transcripts.view(thread).and_then(|view| view.runner()).ok_or_else(on_none)?;
    if crate::runner::server_refuses(&way.record, thread, &node).await {
        return Err(on_none());
    }
    if !files.takes_git_handoff(&node) {
        return Err(format!("{} is away or runs a pill.dev from before branch handoffs: update it, then retry", files.node_name(&node)));
    }
    Ok((node, files))
}

fn now_of(way: &WayIn) -> i64 {
    way.clock.now()
}

fn store_of(way: &WayIn) -> Result<Arc<Store>, String> {
    Store::of(&way.data)
}

/// Asks a node one order, under a fresh id.
async fn ask(files: &crate::files::Files, node: &NodeId, order: HubFrame) -> Result<NodeFrame, String> {
    let id = order_id_of(&order);
    files.ask_within(node, id, order, NODE_WAIT).await
}

fn order_id_of(order: &HubFrame) -> String {
    match order {
        HubFrame::GitBundleExport(o) => o.id.clone(),
        HubFrame::GitBundleReadPiece(o) => o.id.clone(),
        HubFrame::GitBundleCheckBase(o) => o.id.clone(),
        HubFrame::GitBundleStagePiece(o) => o.id.clone(),
        HubFrame::GitBundleApply(o) => o.id.clone(),
        HubFrame::GitCheckpointBranches(o) => o.id.clone(),
        _ => String::new(),
    }
}

/// A fresh order id.
fn new_id(what: &str) -> String {
    unique_name(&format!("gho-{what}-"))
}

/// The error any handoff answer carries.
fn error_of(frame: &NodeFrame) -> Option<String> {
    match frame {
        NodeFrame::GitBundleExported(f) => f.error.clone(),
        NodeFrame::GitBundlePiece(f) => f.error.clone(),
        NodeFrame::GitBundleBaseChecked(f) => f.error.clone(),
        NodeFrame::GitBundleStaged(f) => f.error.clone(),
        NodeFrame::GitBundleApplied(f) => f.error.clone(),
        NodeFrame::GitCheckpointBranchesResult(f) => f.error.clone(),
        _ => Some("the machine answered something else".into()),
    }
}

/// The bytes of the piece asked for at `offset`, `length` of them exactly,
/// of a staged bundle of `size` bytes.
fn piece_bytes(answer: NodeFrame, size: u64, offset: u64, length: u64) -> Result<Vec<u8>, String> {
    let NodeFrame::GitBundlePiece(piece) = answer else { return Err(error_of(&answer).unwrap_or_default()) };
    if let Some(why) = piece.error {
        return Err(why);
    }
    if piece.size != size || piece.offset != offset {
        return Err("the machine's bundle changed while it was read".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(piece.base64.unwrap_or_default()).map_err(|_| "a piece's bytes are base64".to_owned())?;
    // Every offset is fixed before any answer comes: a short piece would
    // leave a gap.
    if bytes.len() as u64 != length {
        return Err("a piece of the bundle came short or long".into());
    }
    Ok(bytes)
}

/// Reads a bundle a node staged under `token` into `out`: `size` bytes
/// whole, in pieces of at most 1 MiB, up to [`READ_PIECES_WINDOW`] asked for
/// at once and each checked and written in order. The last is asked for
/// alone, once every other has come: it has the node remove the bundle,
/// which a piece still being read would then miss.
pub async fn read_pieces<F, Fut>(mut ask: F, token: &str, size: u64, out: &Path) -> Result<(), String>
where
    F: FnMut(HubFrame) -> Fut,
    Fut: Future<Output = Result<NodeFrame, String>>,
{
    use std::io::Write;
    if size > GIT_HANDOFF_BUNDLE_MOST {
        return Err(format!("a handoff carries at most {} MiB", GIT_HANDOFF_BUNDLE_MOST >> 20));
    }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(out).map_err(|e| format!("{}: {e}", out.display()))?;
    if size > 0 {
        let order = |offset: u64, length: u64, release: bool| HubFrame::GitBundleReadPiece(GitBundleReadPiece { id: new_id("read"), token: token.to_owned(), offset, length, release });
        // Where the last piece starts: every one before it is whole.
        let last = (size - 1) / ATTACHMENT_PIECE_MOST * ATTACHMENT_PIECE_MOST;
        let mut asked = FuturesOrdered::new();
        let (mut next, mut written) = (0u64, 0u64);
        while written < last {
            while next < last && asked.len() < READ_PIECES_WINDOW {
                asked.push_back(ask(order(next, ATTACHMENT_PIECE_MOST, false)));
                next += ATTACHMENT_PIECE_MOST;
            }
            let Some(answer) = asked.next().await else { break };
            let bytes = piece_bytes(answer?, size, written, ATTACHMENT_PIECE_MOST)?;
            file.write_all(&bytes).map_err(|e| e.to_string())?;
            written += ATTACHMENT_PIECE_MOST;
        }
        let answer = ask(order(last, size - last, true)).await?;
        let bytes = piece_bytes(answer, size, last, size - last)?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    // Up to a gigabyte flushed to disk: never on the runtime's own threads.
    blocking(move || file.sync_all().map_err(|e| e.to_string())).await
}

/// How large the next piece of a file sent to a machine is at most, one of
/// `most` having been answered after `took`: what its line carries in a
/// second or two. A tool's answer has to wait for the piece on the line
/// ahead of it, so one that takes a slow line half a minute would have the
/// call given up as unanswered.
///
/// `other`, the last piece of another size and what it took, tells what the
/// bytes took from what any piece would (a long way, a busy machine): only
/// the bytes hold up the line, and smaller pieces would only add to the
/// rest. Without one, all of `took` is taken to be the bytes'.
fn next_piece(most: u64, took: Duration, other: Option<(u64, Duration)>) -> u64 {
    let bytes_took = match other {
        Some((size, other)) if size != most => {
            let (longer, shorter) = if size < most { (took, other) } else { (other, took) };
            longer.saturating_sub(shorter).mul_f64(most as f64 / size.abs_diff(most) as f64).min(took)
        }
        _ => took,
    };
    if bytes_took < SEND_PIECE_QUICK {
        (most * 2).min(ATTACHMENT_PIECE_MOST)
    } else if bytes_took > SEND_PIECE_SLOW {
        (most / 2).max(SEND_PIECE_LEAST)
    } else {
        most
    }
}

/// A file sent to a node for [`GitBundleApply`]: inline when small, else
/// staged there in pieces of at most 1 MiB, each sized to how quickly the one
/// before was answered ([`next_piece`]), its token put in `staged` as soon
/// as the node says it. `sha256` is what the hub knows the file by: never
/// worked out again here, as the node refuses a file that is not it before
/// it touches the repository. Read off the runtime's own threads.
///
/// `line`, of [`SEND_FILES_AT_ONCE`] permits, is what the files sent beside
/// it share: a piece under the largest takes it whole. Among others' pieces
/// it would be timed by theirs, which says nothing of how quick the line is,
/// and on a slow one a tool's answer would wait for them all.
pub async fn send_file<F, Fut>(mut ask: F, thread: &ThreadId, kind: GitStageKind, path: &Path, sha256: &str, staged: &Mutex<Vec<String>>, line: &Semaphore) -> Result<GitPayload, String>
where
    F: FnMut(HubFrame) -> Fut,
    Fut: Future<Output = Result<NodeFrame, String>>,
{
    // The next `most` bytes of `file`, as they are sent, and how many.
    let next = |mut file: std::fs::File, most: u64| {
        blocking(move || {
            use std::io::Read;
            let mut bytes = Vec::with_capacity(most as usize);
            (&mut file).take(most).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            Ok((file, base64::engine::general_purpose::STANDARD.encode(&bytes), bytes.len() as u64))
        })
    };
    let at = path.to_path_buf();
    let (mut file, size) = blocking(move || {
        let file = std::fs::File::open(&at).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        Ok((file, size))
    })
    .await?;
    let sha256 = sha256.to_owned();
    if size <= SEND_INLINE_MOST {
        let (_, text, _) = next(file, size).await?;
        return Ok(GitPayload { base64: Some(text), token: None, sha256 });
    }
    let mut token: Option<String> = None;
    let mut offset = 0u64;
    let mut most = SEND_PIECE_FIRST;
    let mut other = None;
    while offset < size {
        let (back, text, n) = next(file, most.min(size - offset)).await?;
        file = back;
        if n == 0 {
            return Err("the file changed on the hub while it was sent: fetch again".into());
        }
        let order = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: new_id("stage"), thread: thread.clone(), kind, token: token.clone(), offset, base64: text });
        let shares = most >= ATTACHMENT_PIECE_MOST;
        let on_line = line.acquire_many(if shares { 1 } else { SEND_FILES_AT_ONCE }).await.map_err(|e| e.to_string())?;
        let sent = tokio::time::Instant::now();
        let answer = ask(order).await?;
        let (sized, took) = (most, sent.elapsed());
        drop(on_line);
        most = next_piece(sized, took, other);
        if most != sized {
            other = Some((sized, took));
        }
        let NodeFrame::GitBundleStaged(answer) = answer else { return Err(error_of(&answer).unwrap_or_default()) };
        if let Some(why) = answer.error {
            return Err(why);
        }
        if token.is_none() {
            staged.lock().unwrap_or_else(|e| e.into_inner()).extend(answer.token.clone());
        }
        offset += n;
        if answer.received != offset {
            return Err("the machine staged a different amount than was sent".into());
        }
        token = answer.token;
    }
    Ok(GitPayload { base64: None, token, sha256 })
}

/// Files sent to a node for one [`GitBundleApply`], each what
/// [`send_file`] takes of it: [`SEND_FILES_AT_ONCE`] at a time on a quick
/// line, so one piece's way there and back is not waited for by every other. Their payloads in the
/// order the files are named, whichever is there first. The first to fail
/// ends it, the rest given up.
async fn send_files(flow: &Flow<'_>, files: &[(GitStageKind, &Path, &str)], staged: &Mutex<Vec<String>>) -> Result<Vec<GitPayload>, String> {
    let line = &Semaphore::new(SEND_FILES_AT_ONCE as usize);
    let send = |at: usize| {
        let (kind, path, sha256) = files[at];
        async move { (at, send_file(|order| flow.ask(order), &flow.thread, kind, path, sha256, staged, line).await) }
    };
    let mut waiting = 0..files.len();
    let mut sending: FuturesUnordered<_> = waiting.by_ref().take(SEND_FILES_AT_ONCE as usize).map(send).collect();
    let mut sent: Vec<Option<GitPayload>> = vec![None; files.len()];
    while let Some((at, payload)) = sending.next().await {
        sent[at] = Some(payload?);
        sending.extend(waiting.next().map(send));
    }
    Ok(sent.into_iter().flatten().collect())
}

/// What is staged on a machine for a fetch, or by it for the hub to read (a
/// publish's bundle, a checkpoint's), so far. Dropped while it still names
/// any (it failed, or its caller gave up on it), the machine is told to
/// remove them ([`NodeLink::discard`]).
struct Staged<'n> {
    node: &'n dyn NodeLink,
    tokens: Mutex<Vec<String>>,
}

impl<'n> Staged<'n> {
    /// What `node` staged itself under `token`, if it said one.
    fn by(node: &'n dyn NodeLink, token: Option<&String>) -> Staged<'n> {
        Staged { node, tokens: Mutex::new(token.into_iter().cloned().collect()) }
    }

    /// Those named so far.
    fn named(&self) -> Vec<String> {
        self.tokens.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Those named so far, named no longer.
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.tokens.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        let tokens = self.take();
        if !tokens.is_empty() {
            self.node.discard(tokens);
        }
    }
}

fn hub_git() -> Git {
    Git::default().with_wait(HUB_GIT_WAIT)
}

/// The hub's git for one origin's cache: [`hub_git`]; in tests, the one a
/// test names for that address (a git that fails as origin would).
fn git_for(url: &str) -> Git {
    #[cfg(test)]
    if let Some(git) = tests::git_for(url) {
        return git;
    }
    let _ = url;
    hub_git()
}

/// The hub's git for one listing of origin's refs ([`git_for`]): a hung try
/// given up and made again within a bounded whole, and ended with every
/// helper it started once `cancel` is set.
fn hub_git_remote_refs(url: &str, cancel: Arc<AtomicBool>) -> Git {
    git_for(url).with_wait_at_most(REMOTE_REFS_ATTEMPT_WAIT).with_total_wait(REMOTE_REFS_TOTAL_WAIT).with_cancel(cancel)
}

/// Sets its flag when it goes before [`CancelOnDrop::disarm`]: a call given
/// up drops what it awaits, but not the thread git is waited on in, which
/// sees the flag and ends git.
struct CancelOnDrop(Option<Arc<AtomicBool>>);

impl CancelOnDrop {
    fn disarm(mut self) {
        self.0 = None;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(cancel) = &self.0 {
            cancel.store(true, Ordering::Release);
        }
    }
}

/// Makes the hub's cache at `cache` where there is none yet, under its lock
/// (two making it at once could each find it half made). One already made
/// takes no lock, so a listing never waits behind a fetch into it; nor does
/// one found made while the lock was waited for: a first fetch makes the
/// cache at once, then holds it for as long as it fetches.
async fn cache_made(cache: &Path, git: Git) -> Result<(), String> {
    let lock = cache_lock(cache);
    while !cache.join("HEAD").is_file() {
        if let Ok(held) = tokio::time::timeout(COLD_CACHE_POLL, lock.clone().lock_owned()).await {
            let cache = cache.to_path_buf();
            // Held by the work itself: a call given up meanwhile leaves the
            // cache locked until it is made.
            return blocking(move || {
                let _held = held;
                git.ensure_cache(&cache)
            })
            .await;
        }
    }
    Ok(())
}

/// One lock per cache: one fetch or push at a time in it. A clone is held
/// only by who has the lock or waits for it: [`clean_cache_up`] counts them,
/// and takes any past three (the map's here, its own, and its guard's) for a
/// call that wants the cache. One kept for later would end every clean-up.
fn cache_lock(path: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(path.to_path_buf()).or_default().clone()
}

/// Has git clean up each of the hub's caches under `root` that is due
/// ([`Git::clean_up`]), one after another: apart from any call, for it may
/// take longer than a caller waits.
async fn clean_caches_up(root: &Path) {
    let folders = |at: &Path| std::fs::read_dir(at).into_iter().flatten().flatten().map(|entry| entry.path());
    let caches: Vec<PathBuf> = folders(&root.join("cache")).flat_map(|project| folders(&project)).filter(|at| at.extension().is_some_and(|ext| ext == "git") && at.join("HEAD").is_file()).collect();
    for cache in caches {
        clean_cache_up(cache).await;
    }
}

/// Has git clean `cache` up if it is due and no call holds it, and ends that
/// (the cache left whole, and the next sweep's to clean) as soon as one wants
/// it.
async fn clean_cache_up(cache: PathBuf) {
    let lock = cache_lock(&cache);
    let Ok(held) = lock.clone().try_lock_owned() else { return };
    let cancel = Arc::new(AtomicBool::new(false));
    // (Ended too should this be given up, as when the hub stops.)
    let given_up = CancelOnDrop(Some(cancel.clone()));
    let git = hub_git().with_cancel(cancel.clone());
    // Held by the work itself until git has ended, whoever waits for it.
    let mut cleaning = tokio::task::spawn_blocking(move || {
        let _held = held;
        git.clean_up(&cache);
    });
    loop {
        if let Ok(done) = tokio::time::timeout(CLEAN_UP_YIELDS, &mut cleaning).await {
            if let Err(why) = done {
                eprintln!("pill-hub: a cache of origin could not be cleaned up: {why}");
            }
            break;
        }
        // Whoever waits for a lock has it in hand: past the one all locks
        // are kept in, this one and the work's, each is a call's.
        if Arc::strong_count(&lock) > 3 {
            cancel.store(true, Ordering::Release);
        }
    }
    given_up.disarm();
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| format!("the hub's git did not finish: {e}"))?
}

/// [`blocking`], `held` until the work is over and given back with what it
/// made: whoever waits may be gone long before, and a lock or a folder the
/// work uses must not go with them.
async fn blocking_with<T: Send + 'static, H: Send + 'static>(held: H, work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<(T, H), String> {
    blocking(move || work().map(|made| (made, held))).await
}

/// One of a project's own repositories, as the hub reaches it: where, with
/// which key, and what a push to it is held to.
pub(crate) struct Origin {
    pub remote: Remote,
    /// The project's settings for it: `no_ai_attribution`.
    pub push: PushOptions,
    /// Why there is no key for it, where there is none (its CLI offline,
    /// slow or failing, its account out of reach): never a key itself.
    pub token_note: Option<String>,
    /// Its key is asked of a CLI account that reaches the project, on a
    /// paired machine not revoked (as is a forge profile's machine asked
    /// before it), and that CLI could not be asked just now
    /// (its machine offline, slow, or no time left): what the hub's cache
    /// of it holds may stand in for origin ([`cache_allowed`]). Never so for
    /// an account out of reach, a machine revoked or not paired, a CLI that
    /// answered with no key (whatever it said), a forge profile's machine
    /// asked first that did, or an app sign-in with no key.
    pub cli_offline: bool,
}

/// Whether the hub's cache of a repository may stand in for origin (a
/// bridge cut from it without asking origin first, or a read served from
/// it when origin cannot be reached): only with a key, or none needed (no
/// note of why there is none), or its CLI account away for a while
/// ([`Origin::cli_offline`]). A repository whose key was refused for good
/// (out of reach, revoked, wrong sign-in) never is: origin must say.
pub(crate) fn cache_allowed(remote: &Remote, token_note: Option<&str>, cli_offline: bool) -> bool {
    remote.auth.is_some() || cli_offline || token_note.is_none()
}

/// Whether origin answered for good that what was asked is not there (no
/// such branch, tag, commit or repository), or never given by its id:
/// never served from the hub's cache, its CLI away or not.
pub(crate) fn is_definitive_refusal(failed: &str) -> bool {
    const FOR_GOOD: [&str; 7] = [
        "origin has no ",
        "origin does not allow fetching",
        "couldn't find remote ref",
        "could not find remote ref",
        "not our ref",
        "server does not allow request for unadvertised object",
        "repository not found",
    ];
    let failed = failed.to_ascii_lowercase();
    FOR_GOOD.iter().any(|word| failed.contains(word))
}

/// Why origin could not be reached, and each thing a call took from the
/// hub's cache instead: said as one warning, the reason once.
pub(crate) struct Unreached {
    pub why: String,
    pub said: Vec<String>,
}

impl Unreached {
    pub(crate) fn text(&self) -> String {
        format!("origin could not be reached ({}): {}", self.why, self.said.join("; "))
    }

    /// This, and `other` after it, as one warning: "origin could not be
    /// reached" said once, and `other`'s reason (another git call's failure
    /// on the same way to origin) only where it differs, right after the
    /// first thing it took.
    fn and(mut self, other: Option<Unreached>) -> Unreached {
        match other {
            Some(other) if other.why == self.why => self.said.extend(other.said),
            Some(Unreached { why, mut said }) => {
                // Its reason right after the first of what it took, so a
                // hint said after (a rebase's) never splits them.
                if let Some(first) = said.first_mut() {
                    *first = format!("{first} (then: {why})");
                }
                self.said.extend(said);
            }
            None => {}
        }
        self
    }
}

/// Why a push has no key: the note of why, where there is one, or that
/// none is kept.
const NO_KEY_KEPT: &str = "no key is kept for this repository's Git account (or it does not reach this project): sign it in again in Settings, Git";

fn no_key_reason(note: Option<&str>) -> String {
    note.map(str::trim).filter(|note| !note.is_empty()).map_or_else(|| NO_KEY_KEPT.to_owned(), str::to_owned)
}

/// A fetch from origin that failed with no key: with why there was none,
/// once.
fn with_token_note(why: String, note: Option<&str>) -> String {
    match note.map(str::trim).filter(|note| !note.is_empty()) {
        Some(note) if !why.contains(note) => format!("{why} ({note})"),
        _ => why,
    }
}

/// How the hub reaches the `origin` a handoff came from: one of its
/// project's own repositories, by address, with that account's key when it
/// reaches the project, and the project's settings for it. The address a
/// thread's repository says only picks among them: it is never fetched
/// itself.
async fn remote_for(way: &WayIn, project: &ProjectId, thread: &ThreadId, write: bool, origin_url: Option<&str>) -> Result<Origin, String> {
    let origin_url = origin_url.ok_or("the handoff's repository has no `origin`, so the hub cannot reach it")?;
    if is_local_origin_url(origin_url) {
        return Err(local_origin_unreachable(origin_url));
    }
    let wanted = normal_url(origin_url);
    let seeds = thread_seeds(way, project, thread, write).await?;
    let Some(seed) = seeds.into_iter().find(|seed| normal_url(&seed.url) == wanted) else {
        return Err(format!("{} is not one of this project's repositories: add it in the project's settings, with a Git account that reaches it", git_url_without_credentials(origin_url)));
    };
    origin_of(way, seed).await
}

/// A project's repositories as `thread` reaches them from where it runs
/// ([`crate::sandbox_git::SeedFor::Thread`]): a forge profile's key goes
/// only where the thread may use it from there, and to push (`write`)
/// only at Standard or more.
async fn thread_seeds(way: &WayIn, project: &ProjectId, thread: &ThreadId, write: bool) -> Result<Vec<crate::sandbox_git::Seed>, String> {
    let (keys, of, thread) = (way.keys.clone(), project.clone(), thread.clone());
    way.record
        .read(move |store| {
            let runtime = match store.find::<pill_proto::Thread>(thread.as_str())? {
                Some(row) => crate::access_policy::runtime_of(store, &row)?,
                None => None,
            };
            crate::sandbox_git::seeds_of(store, &keys, &of, &crate::sandbox_git::SeedFor::Thread { thread, runtime, write })
        })
        .await
        .map_err(|e| e.to_string())
}

/// Why the hub cannot reach a handoff whose `origin` is a local path.
fn local_origin_unreachable(origin_url: &str) -> String {
    format!(
        "`{}` is a local path, not a repository URL the hub can reach: fetch into an existing checkout of the project's repository, or point `origin` at the repository URL and publish the handoff again",
        git_url_without_credentials(origin_url)
    )
}

/// The addresses of `project`'s repositories, as [`remote_for`] reaches
/// them for `thread` ([`thread_seeds`]): read from the record alone, no
/// key asked for.
async fn repo_urls(way: &WayIn, project: &ProjectId, thread: &ThreadId, write: bool) -> Result<Vec<String>, String> {
    Ok(thread_seeds(way, project, thread, write).await?.into_iter().map(|seed| seed.url).collect())
}

/// The address (as [`normal_url`] has it) of the one of `project`'s
/// repositories `repo` names ([`pick_repo`]): read from the record alone,
/// as [`remote_for`] reaches them for `thread`, no key asked for.
async fn repo_for(way: &WayIn, project: &ProjectId, thread: &ThreadId, write: bool, repo: Option<&str>) -> Result<String, String> {
    pick_repo(&repo_urls(way, project, thread, write).await?, repo)
}

/// How the hub reaches one of a project's repositories: with its account's
/// key, asked of its CLI where that is how it signed in.
async fn origin_of(way: &WayIn, seed: crate::sandbox_git::Seed) -> Result<Origin, String> {
    Ok(origin_asked(&way.keys, way.forges.get().map(Arc::as_ref), seed).await)
}

/// [`origin_of`] with the hub's keys and forges (none: no CLI can be asked
/// here): its CLI account's key asked of its machine, and whether that
/// CLI is away for a while ([`Origin::cli_offline`]).
pub(crate) async fn origin_asked(keys: &crate::keys::Keys, forges: Option<&crate::git::Forges>, seed: crate::sandbox_git::Seed) -> Origin {
    // A CLI account `seeds_of` kept to ask: it reaches the project and the
    // address is on its forge. Its machine paired and not revoked, and so
    // the machine of a forge profile asked first, both before either is
    // asked and after (a revocation meanwhile counts): the same whether or
    // not any can be asked here.
    let cli_node = seed.cli_account.as_ref().and_then(|account| match &account.sign_in {
        pill_proto::GitSignIn::Cli { node, .. } => Some(node.clone()),
        _ => None,
    });
    let profile_node = seed.profile_ask.as_ref().map(|ask| ask.node.clone());
    let all_paired = || {
        let nodes = keys.nodes();
        let paired = |node: &NodeId| nodes.iter().any(|paired| paired.id == *node && !paired.revoked);
        cli_node.as_ref().is_some_and(paired) && profile_node.as_ref().is_none_or(paired)
    };
    let paired_before = all_paired();
    let mut seeds = vec![seed];
    match forges {
        Some(forges) => crate::sandbox_git::resolve_cli_tokens(&mut seeds, forges, keys, crate::git::TOKEN_WAIT).await,
        None => crate::sandbox_git::cli_unasked(&mut seeds, "the hub cannot ask a Git CLI for a token here"),
    }
    let seed = seeds.remove(0);
    let paired_after = all_paired();
    // Away by what the ask itself came to, as a seeding tells it
    // ([`crate::sandbox_git::Asked`]), never by words found in the note: a
    // machine that answered may say "timed out" or "is offline" of its
    // forge, in a refusal too, and be named either.
    let away = forges.is_none() || matches!(seed.asked, crate::sandbox_git::Asked::Away(_));
    let cli_offline = paired_before && paired_after && seed.token.is_none() && away;
    let auth = seed.token.clone().map(|token| Auth { user: seed.user.clone(), token });
    Origin { remote: Remote { url: seed.url, auth, allow_local: false }, push: PushOptions { no_ai_attribution: seed.no_ai_attribution }, token_note: seed.token_note, cli_offline }
}

// ------------------------------------------------------------------ flows

/// A caller's machine, as a flow asks it: in the hub, the thread's node
/// through [`crate::files::Files`]; in tests, a stand-in.
pub(crate) trait NodeLink: Send + Sync {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>>;

    /// Has the machine remove what is staged on it under `tokens`, which
    /// will never be used: never waited for.
    fn discard(&self, tokens: Vec<String>) {
        let _ = tokens;
    }
}

/// How the hub reaches the `origin` a handoff came from: in the hub,
/// [`remote_for`]; in tests, a local origin.
pub(crate) trait Remotes: Send + Sync {
    fn remote<'a>(&'a self, origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>>;

    /// The address (as [`normal_url`] has it) of the project's repository
    /// `repo` names, or its only one: in the hub, [`repo_for`]; no key is
    /// asked for. [`Remotes::remote`] reaches it.
    fn repo_of<'a>(&'a self, repo: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let _ = repo;
        Box::pin(async { Err("this hub names no repository of a project".to_owned()) })
    }

    /// The addresses of the project's configured repositories (none: a
    /// project of local repositories alone): in the hub, read from the
    /// record, no key asked for and nothing reached.
    fn project_repos<'a>(&'a self) -> Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send + 'a>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Those of `asked` (never the calling thread itself) it sees, so an
    /// answer or a refusal may name them ([`Seen`]): in the hub,
    /// [`named_seen`]. None unless said so.
    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        let _ = asked;
        Box::pin(async { Ok(Named::default()) })
    }

    /// Whether a local `origin` (a path, a `file://` address) is one this
    /// hub reaches as it is: never in the hub; in tests, a local origin.
    fn allows_local_origin(&self) -> bool {
        false
    }
}

/// What a flow runs with: the store, who calls (their project, and whether
/// they may push), when, their machine and how origin is reached.
pub(crate) struct Flow<'a> {
    pub store: Arc<Store>,
    pub project: ProjectId,
    pub thread: ThreadId,
    pub policy: PushPolicy,
    pub parent: Option<ThreadId>,
    /// The items the record says it (or the thread that started it) holds.
    pub claimed_items: Vec<String>,
    /// Those of them whose claim is its own: what a publish that names no
    /// item is for, before one the thread that started it holds.
    pub own_claimed_items: Vec<String>,
    /// What else the record ties it to (a push's gate alone reads it).
    pub lineage: Lineage,
    /// Why a Hive's seat is held to wip and its own branches as a worker
    /// is ([`ROUTINE_CAP`]), said in each refusal that would otherwise
    /// call the branch the Hive's own.
    pub capped: Option<&'static str>,
    pub now: i64,
    /// Its machine takes a bridge of several packs
    /// ([`pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE`]).
    pub takes_bridge_multipack: bool,
    pub node: &'a dyn NodeLink,
    pub remotes: &'a dyn Remotes,
}

impl Flow<'_> {
    async fn ask(&self, order: HubFrame) -> Result<NodeFrame, String> {
        self.node.ask(order).await
    }
}

/// What a flow's machine was asked, as far as an answer about the flow goes.
#[derive(Default)]
struct MachineAsked {
    /// It was sent the order that lands a fetch: from then on it may land,
    /// whatever becomes of the answer.
    landing: AtomicBool,
    /// It left an order unanswered: it went away, or took too long.
    unanswered: AtomicBool,
}

/// The thread's own node, asked through the hub's files.
struct WayNode {
    files: Arc<crate::files::Files>,
    node: NodeId,
    asked: Arc<MachineAsked>,
}

impl WayNode {
    fn new(files: Arc<crate::files::Files>, node: NodeId) -> WayNode {
        WayNode { files, node, asked: Arc::default() }
    }
}

impl NodeLink for WayNode {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        if matches!(order, HubFrame::GitBundleApply(_)) {
            self.asked.landing.store(true, Ordering::Release);
        }
        Box::pin(async move {
            let answer = ask(&self.files, &self.node, order).await;
            // What the machine itself refuses comes in its answer.
            if answer.is_err() {
                self.asked.unanswered.store(true, Ordering::Release);
            }
            answer
        })
    }

    fn discard(&self, tokens: Vec<String>) {
        self.files.discard_staged(&self.node, tokens);
    }
}

/// No machine: `branch_push` asks none.
struct NoNode;

impl NodeLink for NoNode {
    fn ask<'a>(&'a self, _order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        Box::pin(async { Err("this call asks no machine".to_owned()) })
    }
}

/// The project's own repositories, with their accounts' keys, as the
/// calling thread may use them: to push (`write`), or to read.
struct WayRemotes<'a> {
    way: &'a WayIn,
    project: ProjectId,
    thread: ThreadId,
    write: bool,
}

impl Remotes for WayRemotes<'_> {
    fn remote<'b>(&'b self, origin_url: Option<&'b str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'b>> {
        Box::pin(remote_for(self.way, &self.project, &self.thread, self.write, origin_url))
    }

    fn repo_of<'b>(&'b self, repo: Option<&'b str>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'b>> {
        Box::pin(repo_for(self.way, &self.project, &self.thread, self.write, repo))
    }

    fn project_repos<'b>(&'b self) -> Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send + 'b>> {
        Box::pin(repo_urls(self.way, &self.project, &self.thread, self.write))
    }

    fn named_seen<'b>(&'b self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'b>> {
        Box::pin(async move {
            let caller = self.thread.clone();
            self.way.record.read(move |store| named_seen(store, &caller, asked)).await.map_err(|e| e.to_string())
        })
    }
}

/// One call of a handoff tool by `thread`: its answer, or why not.
pub async fn call(way: &Arc<WayIn>, thread: &ThreadId, tool: &str, args: &Value) -> (String, Option<String>) {
    let done = match tool {
        LIST => list(way, thread, args).await,
        PUBLISH | FETCH | PUSH | DELETE | REMOTE_REFS | GIT_FETCH | GIT_TAG => flow_call(way, thread, tool, args).await,
        other => Err(format!("`{other}` is not a branch handoff tool")),
    };
    match done {
        Ok(value) => (value.to_string(), None),
        Err(why) => (String::new(), Some(why)),
    }
}

/// Whether a call of `tool` reads what ties its caller to earlier work
/// ([`Lineage`]): a push or a deletion alone, the calls whose way on a
/// `wip/<slug>` its line of work decides; never a list, publish or fetch.
pub(crate) fn reads_lineage(tool: &str) -> bool {
    matches!(tool, PUSH | DELETE)
}

/// Whether `tool` has the thread's machine run git in the thread's folder:
/// a push, a deletion, origin's refs and its tags are the hub's alone.
pub(crate) fn runs_on_machine(tool: &str) -> bool {
    matches!(tool, PUBLISH | FETCH | GIT_FETCH)
}

/// Why a thread in an Isolated VM publishes and fetches no branch: the
/// machine's own git would run in a folder the VM writes, whose
/// `.git/config` and attributes name programs git starts (`core.fsmonitor`,
/// a filter), outside the VM.
pub(crate) const VM_HANDS_OVER_NOTHING: &str =
    "a thread in an isolated VM publishes and fetches no branch through its machine: git would run outside the VM. Ask your project's Hive (or the member) to hand the branch over";

/// A flow in a task of its own, stopped as this goes unless it was let go on
/// ([`OwnFlow::let_go_on`]).
struct OwnFlow(Option<tokio::task::JoinHandle<Result<Value, String>>>);

impl OwnFlow {
    /// The flow goes on to its end with nobody waiting for it: how it ended
    /// is said in the hub's log.
    fn let_go_on(mut self, what: String) {
        let Some(flow) = self.0.take() else { return };
        tokio::spawn(async move {
            match flow.await {
                Ok(Ok(_)) => eprintln!("pill-hub: {what}, answered as still going on, is done"),
                Ok(Err(why)) => eprintln!("pill-hub: {what}, answered as still going on, failed: {why}"),
                Err(ended) => eprintln!("pill-hub: {what}, answered as still going on, did not finish: {ended}"),
            }
        });
    }
}

impl Drop for OwnFlow {
    fn drop(&mut self) {
        if let Some(flow) = &self.0 {
            flow.abort();
        }
    }
}

/// A call that asks a machine, answered within [`FLOW_WAIT`] of `began`, or
/// sooner for a caller whose harness would give up first
/// ([`crate::call_hold`]). One not done by then goes on to its end all the
/// same, as what it sent over a slow line would have to be sent again from
/// the start; its answer says so, and `look`: where what it is for will be.
/// It ends, as every ask of the machine has its own limit ([`NODE_WAIT`]).
/// One its machine left unanswered (`asked`) says whether anything may have
/// landed and that it can be called again ([`unfinished`]).
///
/// A call given up before its answer (its turn stopped) stops its flow: what
/// that staged is discarded ([`Staged`]), and a git run on the hub goes on to
/// its end with the cache it holds ([`blocking_with`]), so the next call
/// finds what it fetched.
async fn machine_flow(tool: &str, thread: &ThreadId, look: &str, began: tokio::time::Instant, asked: Arc<MachineAsked>, flow: impl Future<Output = Result<Value, String>> + Send + 'static) -> Result<Value, String> {
    // Both are this task's alone to read: how long its caller is held, and
    // the timing its reads of the record add to.
    let by = crate::call_hold::until(began + FLOW_WAIT);
    let mut flow = OwnFlow(Some(match crate::record::CALL_TIMING.try_with(Arc::clone) {
        Ok(timing) => tokio::spawn(crate::record::CALL_TIMING.scope(timing, flow)),
        Err(_) => tokio::spawn(flow),
    }));
    let Some(going) = flow.0.as_mut() else { return Err("the call did not start".to_owned()) };
    match tokio::time::timeout_at(by, going).await {
        Ok(Ok(Err(why))) if asked.unanswered.load(Ordering::Acquire) && crate::files::says_unanswered(&why) => Err(unfinished(tool, &why, asked.landing.load(Ordering::Acquire))),
        Ok(Ok(done)) => done,
        Ok(Err(ended)) => match ended.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            Err(_) => Err("the hub is stopping: call again once it is back".to_owned()),
        },
        Err(_) => {
            flow.let_go_on(format!("{tool} of {thread}"));
            Err(format!(
                "not done within {} s, the machine's line or origin being slow: it goes on in the background. {look}. Look there before calling again, as another call would send it all again over the same line",
                began.elapsed().as_secs()
            ))
        }
    }
}

/// Where what a call of `tool` is for will be once it is done, for an answer
/// given before that. `takes_refs`: its machine takes origin's own refs.
fn look_for(tool: &str, args: &Value, takes_refs: bool) -> String {
    let on = |target: String| format!("The commit will be on `{target}` of the repository it was fetched into");
    match tool {
        PUBLISH => "branch_list will list the branch".to_owned(),
        FETCH => match (arg(args, "ref_name"), arg(args, "branch")) {
            (Some(name), _) => on(name.to_owned()),
            (None, Some(branch)) => on(format!("{GIT_HANDOFF_REF_PREFIX}{branch}")),
            (None, None) => on(format!("{GIT_HANDOFF_REF_PREFIX}<the handoff's branch>")),
        },
        _ => match (arg(args, "target_ref"), arg(args, "commit"), arg(args, "tag")) {
            (Some(name), ..) => on(name.to_owned()),
            (None, Some(commit), _) => on(format!("{GIT_HANDOFF_REF_PREFIX}commits/{}", commit.chars().take(12).collect::<String>())),
            (None, None, Some(tag)) => on(format!("refs/tags/{}", tag.trim_start_matches("refs/tags/"))),
            (None, None, None) => {
                let branch = arg(args, "branch").map_or("<origin's default branch>", |branch| branch.trim_start_matches("refs/heads/"));
                let cached = format!("{GIT_HANDOFF_REF_PREFIX}origin/{branch}");
                if takes_refs { format!("{}, or on `{cached}` if origin could not be reached", on(format!("refs/remotes/origin/{branch}"))) } else { on(cached) }
            }
        },
    }
}

/// Why `tool` ended unfinished, and what to do: `may_have`, what it was for
/// may have been done all the same.
fn unfinished(tool: &str, why: &str, may_have: bool) -> String {
    match (tool, may_have) {
        // The hub keeps a publish itself, once the machine has nothing left
        // to answer.
        (PUBLISH, _) => format!("{why}: nothing was published, and it is safe to publish again"),
        (_, true) => format!("{why}: the machine was told to land the commit and may have, so look at the ref it lands on; it is safe to call again"),
        (_, false) => format!("{why}: nothing was landed, and it is safe to call again"),
    }
}

/// What a flow of `thread`'s, called by `who`, runs with.
fn flow_for<'a>(way: &WayIn, store: Arc<Store>, thread: &ThreadId, who: Caller, takes_bridge_multipack: bool, node: &'a dyn NodeLink, remotes: &'a dyn Remotes) -> Flow<'a> {
    Flow {
        store,
        project: who.project,
        thread: thread.clone(),
        policy: who.policy,
        parent: who.parent,
        claimed_items: who.claimed_items,
        own_claimed_items: who.own_claimed_items,
        lineage: who.lineage,
        capped: who.capped,
        now: now_of(way),
        takes_bridge_multipack,
        node,
        remotes,
    }
}

async fn flow_call(way: &Arc<WayIn>, thread: &ThreadId, tool: &str, args: &Value) -> Result<Value, String> {
    let began = tokio::time::Instant::now();
    let who = caller(way, thread, reads_lineage(tool)).await?;
    // A push's branch is checked before anything is asked of a machine or
    // the forge, and before the store is opened.
    if tool == PUSH {
        let remote_branch = arg(args, "remote_branch").ok_or("name the branch on origin: `remote_branch`")?;
        // Every name is read as written, whoever calls (never rewritten to
        // a wip/<slug>), and a protected one never replaced.
        if lease_arg(args, "force_with_lease")?.is_some() {
            rewrite_target(who.policy, remote_branch, "force_with_lease").map_err(|why| refused_why(why, who.denied, who.capped))?;
        } else {
            push_target(who.policy, remote_branch).map_err(|why| refused_why(why, who.denied, who.capped))?;
        }
    }
    if tool == DELETE {
        delete_targets(who.policy, args).map_err(|why| refused_why(why, who.denied, who.capped))?;
    }
    if tool == REMOTE_REFS || tool == GIT_FETCH {
        may_read(who.denied)?;
    }
    if tool == GIT_FETCH && who.reads_only && args.get("checkout").and_then(Value::as_bool) == Some(true) {
        return Err(READER_CHECKOUT.into());
    }
    if tool == GIT_TAG {
        tag_gate(who.policy, args).map_err(|why| tag_refused_why(why, who.denied, who.capped))?;
    }
    // A publish's `item` that is neither an id nor `null`, or names an item
    // it does not hold, is refused before a machine is asked, saying where
    // the item stands: unclaimed, another thread's, or not open. One it does
    // not see is refused as one there is none of, though the thread itself,
    // or the thread that started it, holds it (`publish_with` refuses all
    // three too).
    if tool == PUBLISH {
        if let RequestedItem::Named(item) = parse_publish_item(args)? {
            let (caller, project, named, now) = (thread.clone(), who.project.clone(), item.to_owned(), now_of(way));
            let standing = way.record.read(move |store| item_standing(store, &caller, &project, &named, now)).await.map_err(|e| e.to_string())?;
            if standing == ItemStanding::Unknown || !who.claimed_items.iter().any(|held| held == item) {
                return Err(unheld_item(item, Some(&standing)));
            }
        }
    }
    // The machine first: one from before handoffs is told so, and no store
    // is made for it. A push, a deletion, origin's refs and its tags ask
    // none.
    if runs_on_machine(tool) {
        if crate::file_write::actor_in_vm(&way.record, &Actor::Thread { thread: thread.clone() }).await? {
            return Err(VM_HANDS_OVER_NOTHING.into());
        }
        let (node, files) = node_of(way, thread).await?;
        let (takes_refs, takes_bridge_multipack) = (files.takes_git_fetch_refs(&node), files.takes_git_bridge_multipack(&node));
        let store = store_of(way)?;
        let link = WayNode::new(files, node);
        let (asked, look) = (link.asked.clone(), look_for(tool, args, takes_refs));
        // All it uses is its own: it may go on once its caller is answered.
        let flow = {
            let (way, thread, tool, args) = (way.clone(), thread.clone(), tool.to_owned(), args.clone());
            async move {
                let remotes = WayRemotes { way: &way, project: who.project.clone(), thread: thread.clone(), write: false };
                let reads_only = who.reads_only;
                let flow = flow_for(&way, store, &thread, who, takes_bridge_multipack, &link, &remotes);
                match tool.as_str() {
                    PUBLISH => {
                        let id = format!("gho_{}", way.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ulid(flow.now));
                        publish_with(&flow, &args, id).await
                    }
                    FETCH => fetch_with(&flow, &args).await,
                    _ => git_fetch_with(&flow, &args, reads_only, takes_refs).await,
                }
            }
        };
        return machine_flow(tool, thread, &look, began, asked, flow).await;
    }
    let store = store_of(way)?;
    let remotes = WayRemotes { way, project: who.project.clone(), thread: thread.clone(), write: tool == PUSH };
    let mut flow = flow_for(way, store, thread, who, false, &NoNode, &remotes);
    match tool {
        REMOTE_REFS => {
            let id = format!("ghd_{}", way.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ulid(flow.now));
            remote_refs_with(&flow, args, &id).await
        }
        GIT_TAG => tag_with(&flow, args).await,
        DELETE => {
            let id = format!("ghd_{}", way.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ulid(flow.now));
            delete_with(&flow, args, id).await
        }
        _ => {
            let id = format!("ghp_{}", way.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ulid(flow.now));
            // Refused, but for a pull request of its item no forge read yet:
            // read now, all at once, and who calls read again, once.
            if let Some(forges) = way.forges.get() {
                let unread = unread_ties(&flow, args).await;
                let read = futures_util::future::join_all(unread.iter().map(|link| crate::follow::check_pr_link_now(&way.record, forges, &way.outbox, link))).await;
                if read.contains(&true) {
                    let again = caller(way, thread, true).await?;
                    if again.project != flow.project {
                        return Err("this thread moved to another project as it pushed: publish the branch there".into());
                    }
                    (flow.policy, flow.parent, flow.lineage, flow.capped) = (again.policy, again.parent, again.lineage, again.capped);
                    (flow.claimed_items, flow.own_claimed_items) = (again.claimed_items, again.own_claimed_items);
                }
            }
            push_with(&flow, args, id).await
        }
    }
}

/// A file removed when this goes, however a flow ends.
struct Removed(PathBuf);

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A folder of packs removed when this goes, however a flow ends.
struct RemovedDir(PathBuf);

impl Drop for RemovedDir {
    fn drop(&mut self) {
        remove_packs_dir(&self.0);
    }
}

/// The most a node may say of a handoff, kept to what a person reads.
const SUBJECTS_MOST: usize = 50;
const SUBJECT_CHARS: usize = 256;
const FILES_MOST: usize = 200;
const FILE_CHARS: usize = 512;
const BASE_REF_CHARS: usize = 256;

/// What a node said of a bundle, held to its bounds: a machine's answers
/// (a sandbox's above all) are trusted no further than they must be.
fn bounded(mut info: GitExportInfo) -> Result<GitExportInfo, String> {
    check_git_ref_name(&info.branch)?;
    check_commit_sha(&info.commit)?;
    check_commit_sha(&info.base_commit)?;
    check_sha256_hex(&info.bundle_sha256)?;
    if info.base_ref.chars().count() > BASE_REF_CHARS || info.base_ref.chars().any(char::is_control) {
        return Err("the machine named the handoff's base oddly".into());
    }
    if info.bundle_bytes > GIT_HANDOFF_BUNDLE_MOST {
        return Err(format!("a handoff carries at most {} MiB", GIT_HANDOFF_BUNDLE_MOST >> 20));
    }
    let clean = |text: &str, most: usize| -> String { text.chars().filter(|c| !c.is_control()).take(most).collect() };
    info.subjects = info.subjects.iter().take(SUBJECTS_MOST).map(|s| clean(s, SUBJECT_CHARS)).collect();
    info.files_changed = info.files_changed.iter().take(FILES_MOST).map(|f| clean(f, FILE_CHARS)).collect();
    info.origin_url = info.origin_url.as_deref().map(|url| clean(&git_url_without_credentials(url), 2048));
    Ok(info)
}

/// Commit ids a node reported, valid and at most `most`.
fn shas(said: &[String], most: usize) -> Vec<String> {
    said.iter().filter(|sha| check_commit_sha(sha).is_ok()).take(most).cloned().collect()
}

/// The commits a bundle's own header says it needs (`-<sha>` lines), each
/// once, at most [`GIT_HANDOFF_PREREQUISITES_MOST`].
fn prerequisites_of(path: &Path) -> Result<Vec<String>, String> {
    let (needs, _) = pill_git_handoff::bundle_header(path)?;
    let mut unique: Vec<String> = Vec::with_capacity(needs.len());
    for sha in needs {
        if !unique.contains(&sha) {
            unique.push(sha);
        }
    }
    if unique.len() > GIT_HANDOFF_PREREQUISITES_MOST {
        return Err(too_many_prerequisites(unique.len()));
    }
    Ok(unique)
}

/// Why a bundle needing `n` commits is neither published nor fetched.
fn too_many_prerequisites(n: usize) -> String {
    format!("the handoff's bundle needs {n} commits the receiver must hold, past the {GIT_HANDOFF_PREREQUISITES_MOST} a handoff carries: publish it from a branch with fewer merges")
}

/// Whether a bundle's own header says it carries `refs/heads/<branch>` at
/// `commit` and needs `base`, and no more than
/// [`GIT_HANDOFF_PREREQUISITES_MOST`] commits in all (read without git or
/// the hub's settings).
fn bundle_fits(path: &Path, branch: &str, commit: &str, base: &str) -> Result<(), String> {
    let (needs, carries) = pill_git_handoff::bundle_header(path)?;
    let unique: std::collections::HashSet<&String> = needs.iter().collect();
    if unique.len() > GIT_HANDOFF_PREREQUISITES_MOST {
        return Err(too_many_prerequisites(unique.len()));
    }
    let wanted = format!("refs/heads/{branch}");
    if !carries.iter().any(|(sha, name)| sha == commit && *name == wanted) {
        return Err(format!("the bundle does not carry `{branch}` at {}", &commit[..12]));
    }
    if !needs.iter().any(|sha| sha == base) {
        return Err(format!("the bundle is not built on its base {}", &base[..12]));
    }
    Ok(())
}

/// The item a publish that names none is for. The one item the thread and
/// the thread that started it hold between them, seen or not (an answer
/// names it only when seen). Of several, the one the thread itself claims,
/// when it sees it: its starter's never hide it, nor stand in for it. None
/// when it claims several, or none, or its one is not seen (or its sight
/// could not be read).
async fn inherited_item(flow: &Flow<'_>) -> Option<String> {
    if let [only] = flow.claimed_items.as_slice() {
        return Some(only.clone());
    }
    let [own] = flow.own_claimed_items.as_slice() else { return None };
    let seen = flow.claimed_items.contains(own) && Seen::of(flow.remotes, &flow.thread, [], [own.as_str()]).await.has_item(own);
    seen.then(|| own.clone())
}

/// Has the machine let go of a bundle it staged and the hub gave up on, so
/// it takes no room there until the node's own sweep: tried once, for at
/// most [`RELEASE_WAIT`]. Unanswered, `staged` still names it, and has it
/// discarded as it goes. (A node from before it discards what it staged
/// itself lets go of it by this order alone.)
async fn release_staged(staged: &Staged<'_>) {
    let node = staged.node;
    if tokio::time::timeout(RELEASE_WAIT, release_all(&staged.named(), |order| node.ask(order))).await == Ok(true) {
        staged.take();
    }
}

/// Has the machine let go of every bundle it staged under `tokens`: whether
/// it answered each.
async fn release_all<F, Fut>(tokens: &[String], mut ask: F) -> bool
where
    F: FnMut(HubFrame) -> Fut,
    Fut: Future<Output = Result<NodeFrame, String>>,
{
    for token in tokens {
        let order = HubFrame::GitBundleReadPiece(GitBundleReadPiece { id: new_id("release"), token: token.clone(), offset: 0, length: 0, release: true });
        if ask(order).await.is_err() {
            return false;
        }
    }
    true
}

pub(crate) async fn publish_with(flow: &Flow<'_>, args: &Value, id: String) -> Result<Value, String> {
    let branch = arg(args, "branch").map(str::to_owned);
    let base = arg(args, "base").map(str::to_owned);
    if let Some(branch) = &branch {
        check_git_ref_name(branch)?;
    }
    if let Some(base) = &base {
        check_git_ref_name(base)?;
    }
    // The item a handoff is for is one the record says the thread (or the
    // thread that started it) holds: named, it must be, and be one the
    // thread sees, else it is refused as one there is none of; left out, the
    // one the two of them hold, or, of several, the one the thread itself
    // claims and sees, before any its starter holds; `null`, none.
    let item = match parse_publish_item(args)? {
        RequestedItem::Named(item) => {
            if !Seen::of(flow.remotes, &flow.thread, [], [item]).await.has_item(item) {
                return Err(unheld_item(item, Some(&ItemStanding::Unknown)));
            }
            if !flow.claimed_items.iter().any(|held| held == item) {
                return Err(unheld_item(item, None));
            }
            Some(item.to_owned())
        }
        RequestedItem::Inherited => inherited_item(flow).await,
        RequestedItem::Unlinked => None,
    };
    let note = arg(args, "note").map(|n| n.chars().filter(|c| !c.is_control()).take(500).collect::<String>());
    let explicit_repo = arg(args, "repo");
    let folder_named = arg(args, "folder").is_some();
    let folder = match (arg(args, "folder"), explicit_repo) {
        (Some(folder), _) => Some(folder.to_owned()),
        (None, Some(repo)) => Some(crate::sandbox_git::dir_of(repo)),
        (None, None) => None,
    };
    let order = HubFrame::GitBundleExport(GitBundleExport { id: new_id("export"), thread: flow.thread.clone(), folder, branch, commit: None, base, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false });
    let answer = flow.ask(order).await?;
    let NodeFrame::GitBundleExported(exported) = answer else { return Err(error_of(&answer).unwrap_or_default()) };
    if let Some(why) = exported.error {
        return Err(why);
    }
    let (said, inline, token) = (exported.info, exported.base64, exported.token);
    let staged = Staged::by(flow.node, token.as_ref());
    let came = async {
        let info = bounded(said.ok_or("the machine said nothing of the bundle")?)?;
        let incoming = Removed(flow.store.scratch()?.join(unique_name("in-")));
        match (inline, &token) {
            (Some(text), _) => base64::engine::general_purpose::STANDARD
                .decode(text.trim())
                .map_err(|_| "the bundle's bytes are base64".to_owned())
                .and_then(|bytes| pill_git_handoff::write_private(&incoming.0, &bytes, 0o600))?,
            (None, Some(token)) => read_pieces(|order| flow.ask(order), token, info.bundle_bytes, &incoming.0).await?,
            (None, None) => return Err("the machine sent no bundle".to_owned()),
        }
        Ok((info, incoming))
    }
    .await;
    let (mut info, incoming) = match came {
        Ok(came) => came,
        Err(why) => {
            release_staged(&staged).await;
            return Err(why);
        }
    };
    // Its last piece read, the machine removed it.
    staged.take();
    // What came is what was bundled: its size and digest, and its header
    // carries the branch at its commit, built on its base.
    let (path, said) = (incoming.0.clone(), info.clone());
    blocking(move || {
        if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) != said.bundle_bytes || sha256_file(&path)? != said.bundle_sha256 {
            return Err("the bundle's digest does not match what the machine said: it was changed on the way".into());
        }
        bundle_fits(&path, &said.branch, &said.commit, &said.base_commit)
    })
    .await?;
    // A local `origin` is resolved, refused or warned of before anything
    // is kept (the bundle that came is removed with `incoming`).
    let origin_warning = if flow.remotes.allows_local_origin() { None } else { settle_origin(flow, &mut info.origin_url, folder_named, explicit_repo).await? };
    let repo = info.origin_url.as_deref().map(normal_url).unwrap_or_else(|| "local".into());
    let handoff = Handoff {
        id,
        project: flow.project.to_string(),
        repo,
        branch: info.branch.clone(),
        commit: info.commit.clone(),
        base_commit: info.base_commit.clone(),
        base_ref: info.base_ref.clone(),
        origin_url: info.origin_url.clone(),
        source_thread: flow.thread.to_string(),
        item,
        note,
        commit_count: info.commit_count,
        subjects: info.subjects.clone(),
        files: info.files_changed.clone(),
        dirty: info.dirty,
        bundle_bytes: info.bundle_bytes,
        bundle_sha256: info.bundle_sha256.clone(),
        created_at: flow.now,
        expires_at: flow.now + TTL_MS,
        auto: false,
    };
    let (store, kept, path) = (flow.store.clone(), handoff.clone(), incoming.0.clone());
    blocking(move || store.insert(&kept, &path)).await?;
    // Its own; its item may be one it does not see: when none was named, the
    // only one held (its starter's, or its own walled off after it was
    // claimed), or any whose sight was lost during the export. Linked all
    // the same, and said as `null`.
    let mut out = Seen::of(flow.remotes, &flow.thread, [], handoff.item.as_deref()).await.json(&handoff);
    let warnings: Vec<String> = handoff.dirty.then(|| "the working tree has uncommitted changes: they are not in the handoff".to_owned()).into_iter().chain(origin_warning).collect();
    if !warnings.is_empty() {
        out["warning"] = json!(warnings.join("; "));
    }
    Ok(out)
}

/// What a publish does with the `origin` its machine said, in a project
/// with repositories of its own: a local path (`git clone
/// /workspace/repo wt`) or none is put in place by an explicit `repo`; a
/// local path named by none is refused (the hub could never bridge or push
/// it), with how to point it at one. In a project of local repositories
/// alone (none configured), either is kept with a warning, `repo` or not.
/// A network `origin` is checked against `repo` when a `folder` was named
/// too; else against the project's repositories (kept as the project
/// names it when only its case differs), and kept with a warning when it
/// is none of them, in a project with repositories or none: the hub never
/// reaches it to bridge or push ([`remote_for`]). The warning, when one is
/// due.
async fn settle_origin(flow: &Flow<'_>, origin_url: &mut Option<String>, folder_named: bool, repo: Option<&str>) -> Result<Option<String>, String> {
    let said = origin_url.as_deref().map(str::trim).filter(|url| !url.is_empty()).map(str::to_owned);
    match said {
        Some(local) if is_local_origin_url(&local) => {
            let configured = flow.remotes.project_repos().await?;
            if configured.is_empty() {
                return Ok(Some(format!("this repository's `origin` is a local path ({}): {UNREACHED_ORIGIN}", git_url_without_credentials(&local))));
            }
            match repo {
                Some(repo) => {
                    *origin_url = Some(flow.remotes.repo_of(Some(repo)).await?);
                    Ok(None)
                }
                None => Err(local_origin_refused(&local, &configured, folder_named)),
            }
        }
        Some(remote) => {
            if let (true, Some(repo)) = (folder_named, repo) {
                let expected = flow.remotes.repo_of(Some(repo)).await?;
                let normal = normal_url(&remote);
                if !normal.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "the repository in `folder` has `origin` {}, but `repo` names {expected}: name the folder of that repository, or leave out `repo`",
                        git_url_without_credentials(&remote)
                    ));
                }
                // The same repository in another case: kept as the project
                // names it, so the hub finds it again exactly.
                if normal != expected {
                    *origin_url = Some(expected);
                }
                return Ok(None);
            }
            // One of the project's repositories (in any case: kept as the
            // project names it), or kept with a warning: a fetch that
            // lacks its base, and a push, are refused until it is one.
            let configured = flow.remotes.project_repos().await?;
            let normal = normal_url(&remote);
            match configured.iter().map(|url| normal_url(url)).find(|url| url.eq_ignore_ascii_case(&normal)) {
                Some(named) => {
                    if named != normal {
                        *origin_url = Some(named);
                    }
                    Ok(None)
                }
                None => Ok(Some(unregistered_origin(&remote))),
            }
        }
        None => {
            let configured = flow.remotes.project_repos().await?;
            match repo {
                Some(repo) if !configured.is_empty() => {
                    *origin_url = Some(flow.remotes.repo_of(Some(repo)).await?);
                    Ok(None)
                }
                _ => Ok(Some(format!("this repository has no `origin` remote: {UNREACHED_ORIGIN}"))),
            }
        }
    }
}

/// The warning of a handoff whose network `origin` is not one of the
/// project's repositories ([`remote_for`] reaches no other): kept, since a
/// checkout that holds its base fetches it as it is, but said at once,
/// never left for the fetch that needs a bridge to find out.
fn unregistered_origin(origin_url: &str) -> String {
    format!(
        "this repository's `origin` ({}) is not one of this project's repositories: other threads can fetch this handoff only into a checkout that already holds its base commit, and the hub can neither bridge the history a checkout lacks nor push it until the repository is added in the project's settings, with a Git account that reaches it",
        git_url_without_credentials(origin_url)
    )
}

/// Why a fetch that needs a bridge cannot have one: origin's refusal
/// (`why`), then what the receiving checkout lacks (`missing`, as it
/// said; none known: its base, when it lacks that) and that one holding
/// it fetches the bundle as it is.
fn bridge_refused(why: String, base_commit: &str, has_base: bool, missing: Option<&[String]>, unshallow: bool) -> String {
    let short = |sha: &str| sha.get(..12).unwrap_or(sha).to_owned();
    let lacks = match missing {
        _ if unshallow => "the history under its shallow boundary".to_owned(),
        Some(missing) if !missing.is_empty() => {
            let others = missing.iter().filter(|sha| sha.as_str() != base_commit).count();
            let base = missing.iter().any(|sha| sha == base_commit);
            match (base, others) {
                (true, 0) => format!("the base commit {} it is built on", short(base_commit)),
                (true, n) => format!("the base commit {} it is built on and {n} more it needs", short(base_commit)),
                (false, n) => format!("{n} commit{} it is built on (first {})", if n == 1 { "" } else { "s" }, short(&missing[0])),
            }
        }
        _ if !has_base => format!("the base commit {} it is built on", short(base_commit)),
        _ => "history it is built on".to_owned(),
    };
    format!("{why} (this checkout lacks {lacks}, which the hub bridges from that repository: a checkout that already holds it fetches this as it is)")
}

/// What a handoff with a local `origin`, or none, reaches.
const UNREACHED_ORIGIN: &str = "other threads can fetch this handoff only if they already hold its base commit or have the project's repository as their own `origin`, and the hub cannot push it without a repository URL";

/// Why a handoff whose `origin` is the local path `local` is not
/// published in a project with repositories (`configured`), and how to
/// point it at one: the one its folder's name is (its address, or the end
/// of its path), or the list. A retry names `folder` as this publish did
/// (`.`, the thread's own, when it named none), since `repo` alone picks a
/// folder by the repository's name.
fn local_origin_refused(local: &str, configured: &[String], folder_named: bool) -> String {
    let shown = git_url_without_credentials(local);
    let why = format!("this repository's `origin` is a local path ({shown}), not a repository URL: the hub cannot resolve it for other threads and sandboxes, nor bridge or push it");
    let name = Path::new(local.trim().trim_end_matches(['/', '\\'])).file_name().and_then(|n| n.to_str()).map(|n| n.trim_end_matches(".git")).filter(|n| !n.is_empty());
    let named = |name: &str| -> Option<String> {
        let (wanted, tail) = (normal_url(name).to_ascii_lowercase(), format!("/{}", name.to_ascii_lowercase()));
        let found: Vec<&String> = configured.iter().filter(|url| { let url = normal_url(url).to_ascii_lowercase(); url == wanted || url.ends_with(&tail) }).collect();
        match found.as_slice() {
            [one] => Some(normal_url(one)),
            _ => None,
        }
    };
    let keep = if folder_named { "keeping `folder` and passing" } else { "passing `folder: \".\"` and" };
    match name.and_then(|name| named(name).map(|url| (name, url))) {
        Some((name, url)) => format!("{why}. Point it at the project's repository (`git remote set-url origin {url}`) and publish again, or publish again {keep} `repo: \"{name}\"`"),
        None => {
            let listed = configured.iter().map(|url| git_url_without_credentials(url)).collect::<Vec<_>>().join(", ");
            format!("{why}. This project's repositories: {listed}. Point `origin` at one (`git remote set-url origin <url>`), publish again {keep} `repo`, or work in a `git worktree` of the project's checkout rather than a local clone")
        }
    }
}

// ------------------------------------------------- a sleep's checkpoint

/// The largest bundle a cloud sandbox's sleep checkpoint keeps
/// ([`checkpoint_folder`]): far under what a published handoff may be
/// ([`GIT_HANDOFF_BUNDLE_MOST`]), so a sleep never waits on a large one.
pub const CHECKPOINT_BUNDLE_MOST: u64 = 16 << 20;
const _: () = assert!(CHECKPOINT_BUNDLE_MOST <= GIT_HANDOFF_BUNDLE_MOST);

/// One folder of a sandbox checkpointed before it sleeps or is let go:
/// its committed branch past its base, bundled on the sandbox and kept
/// here as a handoff (never pushed anywhere), within `deadline`.
pub struct Checkpoint<'a> {
    pub store: Arc<Store>,
    pub project: &'a ProjectId,
    pub thread: &'a ThreadId,
    /// A folder inside the thread's; none: its folder.
    pub folder: Option<&'a str>,
    /// The item the thread works on, when it is one alone: the checkpoint
    /// is listed with that item's handoffs once auto ones are asked for.
    pub item: Option<&'a str>,
    pub note: &'a str,
    pub max_bytes: u64,
    /// When the whole checkpoint stops, however far it got.
    pub deadline: tokio::time::Instant,
    /// The longest any one ask of the machine waits.
    pub step_wait: Duration,
    pub now: i64,
    /// The new handoff's id (`gho_…`), if one is kept.
    pub id: String,
}

/// What [`checkpoint_folder`] did.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckpointOutcome {
    /// Kept: a new handoff, or (`reused`) the live one the thread already
    /// had of that branch at that commit.
    Saved { handoff: Box<Handoff>, reused: bool },
    /// No commit past its base on `branch` (none: the machine named no
    /// branch): nothing to keep, and any earlier checkpoint of that
    /// branch (or, unnamed, of this folder) is stale.
    Clean { branch: Option<String> },
    /// No repository there, no branch yet, or the thread not on the
    /// machine: nothing to keep, nothing to say.
    NoRepo,
    /// Not kept, and why (too large, a detached HEAD, out of time, the
    /// machine gone): an earlier checkpoint of this folder still stands.
    Skipped(String),
}

/// What a machine's refusal to bundle means for a checkpoint.
fn checkpoint_refused(why: String) -> CheckpointOutcome {
    if why.contains("has no commits past its base") {
        // As the machine says it: "`<branch>` has no commits past its base".
        let branch = why
            .strip_prefix('`')
            .and_then(|rest| rest.split_once("` has no commits past its base"))
            .map(|(branch, _)| branch.to_owned())
            .filter(|branch| check_git_ref_name(branch).is_ok());
        CheckpointOutcome::Clean { branch }
    } else if ["is in no Git working tree", "is not on this node", "is not a folder", "No such file or directory", "there is no branch"].iter().any(|said| why.contains(said)) {
        CheckpointOutcome::NoRepo
    } else {
        CheckpointOutcome::Skipped(why)
    }
}

const CHECKPOINT_NO_TIME: &str = "its time ran out";
const CHECKPOINT_NO_ANSWER: &str = "the machine did not answer in time";

/// Whether a checkpoint failed for want of time alone: given more, the same
/// ask may be answered.
pub fn checkpoint_out_of_time(why: &str) -> bool {
    why == CHECKPOINT_NO_TIME || why == CHECKPOINT_NO_ANSWER
}

/// One ask of a checkpoint, never past its step's wait nor its deadline.
async fn checkpoint_ask(node: &dyn NodeLink, at: &Checkpoint<'_>, order: HubFrame) -> Result<NodeFrame, String> {
    let left = at.deadline.saturating_duration_since(tokio::time::Instant::now()).min(at.step_wait);
    if left.is_zero() {
        return Err(CHECKPOINT_NO_TIME.into());
    }
    tokio::time::timeout(left, node.ask(order)).await.map_err(|_| CHECKPOINT_NO_ANSWER.to_owned())?
}

/// Lets go of a bundle the machine staged and the hub will not read, within
/// what time the checkpoint has left ([`release_staged`]).
async fn checkpoint_release(at: &Checkpoint<'_>, staged: &Staged<'_>) {
    let node = staged.node;
    if release_all(&staged.named(), |order| checkpoint_ask(node, at, order)).await {
        staged.take();
    }
}

/// Checkpoints one folder of `node`'s thread ([`Checkpoint`]): never
/// fails, never waits past its deadline.
pub async fn checkpoint_folder(files: &Arc<crate::files::Files>, node: &NodeId, at: &Checkpoint<'_>) -> CheckpointOutcome {
    let link = WayNode::new(files.clone(), node.clone());
    checkpoint_with(&link, at).await
}

/// Whether a checkpoint was refused ([`CheckpointOutcome::Skipped`]) for
/// its bundle's size alone, as the machine or the hub says it: the same
/// commits would be refused again.
pub fn checkpoint_too_large(why: &str) -> bool {
    why.starts_with("the bundle of `") && why.contains(" MiB, past the ")
}

/// The longest name taken of a branch a machine left out, in bytes.
const CHECKPOINT_OMITTED_NAME_MOST: usize = 256;

/// What a machine says a checkpoint of one repository keeps
/// ([`checkpoint_branches`]), held to what the hub takes.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckpointListing {
    /// As its handoffs name the repository.
    pub repo: String,
    /// Each to be kept, the first first.
    pub branches: Vec<GitCheckpointBranch>,
    /// Others that still hold commits origin lacks.
    pub omitted: Vec<String>,
    /// A branch in neither list may hold some too.
    pub partial: bool,
}

/// Every branch and detached worktree with commits origin lacks in one
/// folder of `node`'s thread, from a machine that says
/// [`pill_proto::wire::GIT_CHECKPOINT_BRANCHES_FEATURE`]: none where there
/// is no repository. Nothing is bundled for it.
pub async fn checkpoint_branches(files: &Arc<crate::files::Files>, node: &NodeId, at: &Checkpoint<'_>) -> Result<Option<CheckpointListing>, String> {
    checkpoint_branches_with(&WayNode::new(files.clone(), node.clone()), at).await
}

/// [`checkpoint_branches`] over any link to the machine.
pub(crate) async fn checkpoint_branches_with(node: &dyn NodeLink, at: &Checkpoint<'_>) -> Result<Option<CheckpointListing>, String> {
    let order = HubFrame::GitCheckpointBranches(GitCheckpointBranches { id: new_id("branches"), thread: at.thread.clone(), folder: at.folder.map(str::to_owned) });
    let answer = checkpoint_ask(node, at, order).await?;
    let NodeFrame::GitCheckpointBranchesResult(said) = answer else { return Err(error_of(&answer).unwrap_or_default()) };
    if let Some(why) = said.error {
        return match checkpoint_refused(why) {
            CheckpointOutcome::Skipped(why) => Err(why),
            _ => Ok(None),
        };
    }
    // Each name held to a length too: one past it is no branch's.
    let named = said.omitted.len();
    let omitted: Vec<String> = said.omitted.into_iter().filter(|name| name.len() <= CHECKPOINT_OMITTED_NAME_MOST).take(GIT_CHECKPOINT_OMITTED_MOST).collect();
    let cut = said.branches.len() > GIT_CHECKPOINT_BRANCHES_MOST || omitted.len() < named;
    let mut seen = std::collections::HashSet::new();
    let mut branches = Vec::new();
    for b in said.branches.into_iter().take(GIT_CHECKPOINT_BRANCHES_MOST) {
        check_git_ref_name(&b.branch)?;
        check_commit_sha(&b.commit)?;
        check_commit_sha(&b.base_commit)?;
        if seen.insert(b.branch.clone()) {
            branches.push(b);
        }
    }
    let url = said.origin_url.as_deref().map(|url| git_url_without_credentials(url).chars().filter(|c| !c.is_control()).take(2048).collect::<String>());
    Ok(Some(CheckpointListing {
        repo: url.as_deref().map(normal_url).unwrap_or_else(|| "local".into()),
        branches,
        omitted,
        partial: said.partial || cut,
    }))
}

/// Checkpoints one branch a machine listed ([`checkpoint_branches`]): the
/// live handoff the thread already has of it at that commit, with nothing
/// asked of the machine, else bundled there and kept as
/// [`checkpoint_folder`] keeps the one checked out.
pub async fn checkpoint_branch(files: &Arc<crate::files::Files>, node: &NodeId, at: &Checkpoint<'_>, repo: &str, listed: &GitCheckpointBranch) -> CheckpointOutcome {
    checkpoint_branch_with(&WayNode::new(files.clone(), node.clone()), at, repo, listed).await
}

/// The live handoff the thread already has of the branch a machine
/// `listed`, at that commit: one [`checkpoint_branch`] asks nothing for.
pub fn checkpoint_kept(at: &Checkpoint<'_>, repo: &str, listed: &GitCheckpointBranch) -> Result<Option<Handoff>, String> {
    at.store.find_for_thread_commit(at.project.as_str(), at.thread.as_str(), repo, &listed.branch, &listed.commit, &listed.base_commit, at.now)
}

/// [`checkpoint_branch`] over any link to the machine.
pub(crate) async fn checkpoint_branch_with(node: &dyn NodeLink, at: &Checkpoint<'_>, repo: &str, listed: &GitCheckpointBranch) -> CheckpointOutcome {
    let done = async {
        if let Some(existing) = checkpoint_kept(at, repo, listed)? {
            return Ok(CheckpointOutcome::Saved { handoff: Box::new(Handoff { dirty: listed.dirty, ..existing }), reused: true });
        }
        checkpoint_run(node, at, Some(listed)).await
    };
    done.await.unwrap_or_else(CheckpointOutcome::Skipped)
}

/// [`checkpoint_folder`] over any link to the machine.
pub(crate) async fn checkpoint_with(node: &dyn NodeLink, at: &Checkpoint<'_>) -> CheckpointOutcome {
    checkpoint_run(node, at, None).await.unwrap_or_else(CheckpointOutcome::Skipped)
}

/// Bundles and keeps `listed`, or with none the branch checked out.
async fn checkpoint_run(node: &dyn NodeLink, at: &Checkpoint<'_>, listed: Option<&GitCheckpointBranch>) -> Result<CheckpointOutcome, String> {
    let max_bytes = at.max_bytes.clamp(1, GIT_HANDOFF_BUNDLE_MOST);
    let order = HubFrame::GitBundleExport(GitBundleExport {
        id: new_id("checkpoint"),
        thread: at.thread.clone(),
        folder: at.folder.map(str::to_owned),
        branch: listed.map(|l| l.branch.clone()),
        commit: listed.filter(|l| l.detached).map(|l| l.commit.clone()),
        base: None,
        max_bytes,
        // The list said whether it has changes.
        skip_dirty: listed.is_some(),
    });
    let answer = checkpoint_ask(node, at, order).await?;
    let NodeFrame::GitBundleExported(exported) = answer else { return Err(error_of(&answer).unwrap_or_default()) };
    if let Some(why) = exported.error {
        return Ok(checkpoint_refused(why));
    }
    let staged = Staged::by(node, exported.token.as_ref());
    let info = match exported.info.ok_or_else(|| "the machine said nothing of the bundle".to_owned()).and_then(bounded) {
        Ok(info) if listed.is_some_and(|l| l.branch != info.branch) => {
            checkpoint_release(at, &staged).await;
            return Err("the machine bundled another branch than the one asked for".into());
        }
        // An export looks at its own folder's working tree alone: whether
        // the one a listed branch is checked out in has changes is the
        // list's to say.
        Ok(info) if info.bundle_bytes <= max_bytes => GitExportInfo { dirty: listed.map_or(info.dirty, |l| l.dirty), ..info },
        Ok(info) => {
            checkpoint_release(at, &staged).await;
            return Err(format!("the bundle of `{}` is {} MiB, past the {} MiB a checkpoint keeps", info.branch, info.bundle_bytes.div_ceil(1 << 20), max_bytes >> 20));
        }
        Err(why) => {
            checkpoint_release(at, &staged).await;
            return Err(why);
        }
    };
    let repo = info.origin_url.as_deref().map(normal_url).unwrap_or_else(|| "local".into());
    // The same commits on the same base kept already (a publish, or an
    // earlier sleep's): reused, the machine's staged copy let go, nothing
    // kept twice.
    if let Some(existing) = at.store.find_for_thread_commit(at.project.as_str(), at.thread.as_str(), &repo, &info.branch, &info.commit, &info.base_commit, at.now)? {
        checkpoint_release(at, &staged).await;
        // Whether uncommitted changes were left out is said as they stand now.
        return Ok(CheckpointOutcome::Saved { handoff: Box::new(Handoff { dirty: info.dirty, ..existing }), reused: true });
    }
    let incoming = Removed(at.store.scratch()?.join(unique_name("cp-")));
    match (exported.base64, exported.token) {
        (Some(text), _) => base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map_err(|_| "the bundle's bytes are base64".to_owned())
            .and_then(|bytes| pill_git_handoff::write_private(&incoming.0, &bytes, 0o600))?,
        (None, Some(token)) => {
            if let Err(why) = read_pieces(|order| checkpoint_ask(node, at, order), &token, info.bundle_bytes, &incoming.0).await {
                // Cut short: its staged copy let go, within what time is left.
                checkpoint_release(at, &staged).await;
                return Err(why);
            }
            staged.take();
        }
        (None, None) => return Err("the machine sent no bundle".into()),
    }
    let (path, said) = (incoming.0.clone(), info.clone());
    blocking(move || {
        if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) != said.bundle_bytes || sha256_file(&path)? != said.bundle_sha256 {
            return Err("the bundle's digest does not match what the machine said: it was changed on the way".into());
        }
        bundle_fits(&path, &said.branch, &said.commit, &said.base_commit)
    })
    .await?;
    let handoff = Handoff {
        id: at.id.clone(),
        project: at.project.to_string(),
        repo,
        branch: info.branch,
        commit: info.commit,
        base_commit: info.base_commit,
        base_ref: info.base_ref,
        origin_url: info.origin_url,
        source_thread: at.thread.to_string(),
        // A backup of the one item its thread works on, if any: listed
        // with that item's handoffs only when auto ones are asked for.
        item: at.item.map(str::to_owned),
        note: Some(at.note.chars().filter(|c| !c.is_control()).take(500).collect()),
        commit_count: info.commit_count,
        subjects: info.subjects,
        files: info.files_changed,
        dirty: info.dirty,
        bundle_bytes: info.bundle_bytes,
        bundle_sha256: info.bundle_sha256,
        created_at: at.now,
        expires_at: at.now + TTL_MS,
        auto: true,
    };
    insert_or_undo(&at.store, &handoff, &incoming.0).await?;
    Ok(CheckpointOutcome::Saved { handoff: Box::new(handoff), reused: false })
}

/// How far an insert a caller may give up on got ([`insert_or_undo`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InsertState {
    /// Not in yet.
    Pending,
    Inserted,
    /// Its caller gave up before it was in: it never is.
    GivenUp,
    /// Its caller has it.
    Kept,
}

/// Takes a checkpoint back out as its caller is dropped before it was told
/// of it: no one would note it, nor let it go before it runs out.
struct InsertGuard {
    state: Arc<Mutex<InsertState>>,
    store: Arc<Store>,
    project: String,
    id: String,
}

impl Drop for InsertGuard {
    fn drop(&mut self) {
        // Let go of before the store is taken, which an insert holds first.
        let stood = std::mem::replace(&mut *self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner), InsertState::GivenUp);
        if stood == InsertState::Inserted {
            if let Err(why) = self.store.delete_auto_if_unpushed(&self.project, &self.id) {
                eprintln!("pill-hub: the sandbox checkpoint {} was given up but could not be let go: {why}", self.id);
            }
        }
    }
}

/// Keeps a checkpoint ([`Store::insert`]) for a caller that may be dropped
/// at any wait (a refresh its sandbox's sleep cuts short): its row is then
/// never put in, or is out again by the time the caller is gone, so what
/// comes after (the sleep's own pass) never reuses one about to go.
async fn insert_or_undo(store: &Arc<Store>, handoff: &Handoff, bundle: &Path) -> Result<(), String> {
    let state = Arc::new(Mutex::new(InsertState::Pending));
    let guard = InsertGuard { state: state.clone(), store: store.clone(), project: handoff.project.clone(), id: handoff.id.clone() };
    let (store, kept, path) = (store.clone(), handoff.clone(), bundle.to_path_buf());
    blocking(move || store.insert_unless_given_up(&kept, &path, Some(&state))).await?;
    *guard.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = InsertState::Kept;
    Ok(())
}

/// Why a handoff whose bundle was let go is not fetched, pushed or tagged.
fn bundle_gone(id: &str) -> String {
    format!("handoff {id}'s bundle is gone from the hub: publish it again")
}

/// Whether the bundle kept at `path` is there still and the very one `h`
/// was published with. Never says where the hub keeps it.
fn as_published(path: &Path, h: &Handoff) -> Result<(), String> {
    match sha256_file(path) {
        Ok(sha) if sha == h.bundle_sha256 => Ok(()),
        Ok(_) => Err(format!("handoff {}'s bundle on the hub no longer matches what was published: publish it again", h.id)),
        Err(_) => Err(bundle_gone(&h.id)),
    }
}

/// Why the bundle at `path` was not read, sent or taken into the cache:
/// `why`, or that it was let go since it was checked ([`as_published`]).
fn gone_or(path: &Path, h: &Handoff, why: String) -> String {
    if path.is_file() { why } else { bundle_gone(&h.id) }
}

pub(crate) async fn fetch_with(flow: &Flow<'_>, args: &Value) -> Result<Value, String> {
    let handoff = resolve(&flow.store, flow.project.as_str(), arg(args, "handoff"), arg(args, "branch"), arg(args, "commit"), flow.now)?;
    let target = match arg(args, "ref_name") {
        Some(name) => name.to_owned(),
        None => format!("{GIT_HANDOFF_REF_PREFIX}{}", handoff.branch),
    };
    check_handoff_target_ref(&target)?;
    // Origin's tracking refs and tags are origin's: `git_fetch` lands them.
    if needs_git_fetch_refs(&target) {
        return Err(format!("`{target}` is not a ref a handoff lands on: give one under `refs/pill/handoffs/` or `refs/heads/` (origin's own branches and tags come with git_fetch)"));
    }
    let checkout = args.get("checkout").and_then(Value::as_bool).unwrap_or(false);
    let folder = arg(args, "folder").map(str::to_owned);
    let bundle = flow.store.bundle_path(&handoff.project, &handoff.id);
    // The bundle kept is the one published: never sent on otherwise. Its
    // header names every commit it needs (its base, and any older or side
    // commit a merge in it brings): each is asked of the receiver.
    let (path, kept) = (bundle.clone(), handoff.clone());
    let needs = blocking(move || {
        as_published(&path, &kept)?;
        prerequisites_of(&path).map_err(|why| gone_or(&path, &kept, why))
    })
    .await?;
    let delivered = deliver(
        flow,
        Delivery {
            bundle: &bundle,
            sha256: &handoff.bundle_sha256,
            branch: &handoff.branch,
            commit: &handoff.commit,
            base_commit: &handoff.base_commit,
            needs,
            handoff: Some(&handoff),
            target: &target,
            checkout,
            folder,
            origin_url: handoff.origin_url.as_deref(),
            unshallow: false,
            for_origin_fetch: false,
            bundle_stage: handoff_stage(handoff.bundle_bytes, flow.takes_bridge_multipack),
        },
    )
    .await?;
    // Fetched, but its base's history not joined to the checkout's: said as
    // it is, never as origin's failure.
    let once = if delivered.warning.is_some() { "once origin is reachable, " } else { "" };
    let (from, to) = (&handoff.base_commit[..12], &handoff.commit[..12]);
    let head = delivered.head.as_str();
    let onto = if delivered.applied.checked_out { head } else { "this checkout" };
    let rebase = format!("`git rebase --onto {head} {from} {target}`");
    let unjoined = match (delivered.unjoined, delivered.unjoined_head) {
        (Some((lies, most)), _) => Some(format!("the handoff's base {from} {}; `git diff {from}..{to}` works; for `git merge-base`, `--remerge-diff` or a rebase onto {onto}, {once}run git_fetch with unshallow: true first (or {rebase})", why_unjoined(lies, most))),
        (None, Some(off @ OffHead { unknown: true, .. })) => Some(format!("the handoff's base {from} {}; `git diff {from}..{to}` works; if `git merge-base {head} {from}` finds nothing, then before a rebase onto {onto}, {once}run git_fetch with unshallow: true (or {rebase})", why_head_unjoined(off, head))),
        (None, Some(off)) => Some(format!("the handoff's base {from} {}; `git diff {from}..{to}` works; for `git merge-base {head} {from}` or a rebase onto {onto}, {once}run git_fetch with unshallow: true first (or {rebase})", why_head_unjoined(off, head))),
        (None, None) => None,
    };
    let applied = delivered.applied;
    let mut out = Seen::of(flow.remotes, &flow.thread, [handoff.source_thread.as_str()], handoff.item.as_deref()).await.json(&handoff);
    out["ref"] = json!(applied.target_ref);
    out["checked_out"] = json!(applied.checked_out);
    out["bridged"] = json!(applied.bridged);
    if applied.bridged {
        out["bridged_commits"] = json!(delivered.bridged_commits);
    }
    if delivered.bridged_packs > 1 {
        out["bridged_packs"] = json!(delivered.bridged_packs);
    }
    out["root_dir"] = json!(applied.root_dir);
    out["diff"] = json!(format!("git diff {}..{}", &handoff.base_commit, &handoff.commit));
    let warnings: Vec<String> = delivered.warning.map(|warning| warning.text()).into_iter().chain(unjoined).collect();
    if !warnings.is_empty() {
        out["warning"] = json!(warnings.join("; "));
    }
    Ok(out)
}

/// A bundle on the hub as a receiver is sent it ([`deliver`]): what it
/// carries (`branch` at `commit`, measured from `base_commit`), the
/// commits its header needs, and where it lands.
pub(crate) struct Delivery<'d> {
    pub bundle: &'d Path,
    pub sha256: &'d str,
    pub branch: &'d str,
    pub commit: &'d str,
    pub base_commit: &'d str,
    pub needs: Vec<String>,
    /// The handoff it is, which may be stacked on others origin lacks
    /// ([`Store::stack_under`]); none for origin's own ref.
    pub handoff: Option<&'d Handoff>,
    pub target: &'d str,
    pub checkout: bool,
    pub folder: Option<String>,
    /// The repository it came from: what a bridge is cut from.
    pub origin_url: Option<&'d str>,
    /// A shallow receiver is given its whole history and left with no
    /// shallow boundary ([`Git::build_unshallow_bridge`]).
    pub unshallow: bool,
    /// `git_fetch`'s: a bridge refused says the fetched commit, never a
    /// handoff the caller knows nothing of ([`of_fetched_commit`]).
    pub for_origin_fetch: bool,
    /// What the bundle is staged on the machine as: its kind alone says how
    /// large a staged file the machine takes, never what is done with it.
    pub bundle_stage: GitStageKind,
}

/// How a bundle landed: the node's answer, how many commits a bridge
/// carried before it and in how many packs, a warning when that bridge was
/// cut from the hub's cache because origin could not be reached, and whether
/// it left the base unjoined to the receiver's history.
pub(crate) struct Delivered {
    pub applied: pill_proto::wire::GitBundleApplied,
    pub bridged_commits: usize,
    /// How many packs it came in: none with no bridge.
    pub bridged_packs: usize,
    pub warning: Option<Unreached>,
    /// The base is further from the receiver's history than a bridge
    /// carries: it was given cut off at a shallow root, the two not joined
    /// ([`pill_git_handoff::BridgePlan`]). Where it lies from that history,
    /// and the most commits that bridge could carry.
    pub unjoined: Option<(UnjoinedBridge, usize)>,
    /// The base is joined to a side shallow root of the receiver's alone,
    /// not to its HEAD ([`pill_git_handoff::BridgePlan::unjoined_head`]).
    /// Never with `unjoined`.
    pub unjoined_head: Option<OffHead>,
    /// What a warning calls the HEAD its history was judged by: `HEAD`, or,
    /// what was fetched being checked out since, the commit HEAD was at.
    pub head: String,
    /// The receiver was shallow, asked to be unshallowed, and is no more:
    /// its machine said it has no boundary left; or (a node from before,
    /// which never says) it named fewer boundary commits than it may
    /// ([`GIT_HANDOFF_SHALLOW_ROOTS_MOST`]), its whole history in one
    /// bridge: every one was dropped, none put in.
    pub unshallowed: bool,
    /// Asked to be unshallowed, it named as many boundary commits as it
    /// may: more may be left in `.git/shallow`. Never when its machine
    /// said none is.
    pub capped_roots: bool,
    /// Asked to be unshallowed, its history was past what one bridge
    /// carries: it was deepened a window at a time
    /// ([`Git::build_unshallow_bridge`]), and a shallow boundary is left.
    /// Never when its machine said none is.
    pub unshallow_partial: bool,
}

/// A base joined to a side shallow root of a checkout's and not to its HEAD,
/// or maybe not: where it lies from the checkout's history, and whether the
/// hub does not know that HEAD
/// ([`pill_git_handoff::BridgePlan::head_unknown`]).
#[derive(Clone, Copy)]
pub(crate) struct OffHead {
    lies: UnjoinedBridge,
    unknown: bool,
}

/// What a warning said once a fetch is done calls the HEAD that was there
/// before it, at `was`: `HEAD`, or that commit when what was fetched is now
/// checked out (`moved`).
fn head_before(moved: bool, was: Option<&str>) -> String {
    was.filter(|sha| moved && check_commit_sha(sha).is_ok()).map_or_else(|| "HEAD".to_owned(), |sha| sha[..12].to_owned())
}

/// The base check of the caller's repository: in `folder`, or (none named,
/// and the thread's folder in no repository: several repositories cloned
/// side by side) in the folder the repository `origin_url` names is cloned
/// into ([`crate::sandbox_git::dir_of`]), taken only when the checkout
/// there is of that repository. Says the folder it was found in.
async fn checked_base(flow: &Flow<'_>, folder: Option<String>, base_commit: &str, needs: &[String], origin_url: Option<&str>) -> Result<(pill_proto::wire::GitBundleBaseChecked, Option<String>), String> {
    let check = |folder: Option<String>| HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: new_id("check"), thread: flow.thread.clone(), folder, base_commit: base_commit.to_owned(), prerequisites: needs.to_vec() });
    let answer = flow.ask(check(folder.clone())).await?;
    let NodeFrame::GitBundleBaseChecked(checked) = answer else { return Err(error_of(&answer).unwrap_or_default()) };
    let Some(why) = checked.error.clone() else { return Ok((checked, folder)) };
    let wanted = origin_url.map(normal_url).filter(|url| !url.is_empty());
    let (None, Some(wanted)) = (&folder, wanted) else { return Err(why) };
    if !why.contains("is in no Git working tree") {
        return Err(why);
    }
    let beside = crate::sandbox_git::dir_of(&wanted);
    let answer = flow.ask(check(Some(beside.clone()))).await?;
    let NodeFrame::GitBundleBaseChecked(found) = answer else { return Err(error_of(&answer).unwrap_or_default()) };
    match (&found.error, found.origin_url.as_deref().map(normal_url)) {
        (None, Some(url)) if url == wanted => Ok((found, Some(beside))),
        (None, _) => Err(format!("{why}; its folder `{beside}` holds no checkout of {}: name `folder`", git_url_without_credentials(&wanted))),
        (Some(also), _) => Err(format!("{why}; nor is `{beside}` its checkout ({also}): name `folder`")),
    }
}

/// Sends a bundle kept on the hub to the caller's repository, as
/// `branch_fetch` sends a handoff and `git_fetch` origin's ref: its base
/// and every commit its header needs asked of the receiver, whatever it
/// lacks bridged first from the hub's cache of origin (synced, under its
/// lock, never held while a pack goes to the machine), then the bundle
/// staged and fetched onto `target`, its commit checked.
///
/// The cache is synced only when it lacks what the bridge is cut from
/// ([`Git::cache_holds_bridge_inputs_for`]), and where it may stand in for
/// origin ([`cache_allowed`]). A sync that fails for a while (a 5xx, 408
/// or 429, a connection cut) or with the repository's CLI away
/// ([`Origin::cli_offline`]) still bridges from what the cache holds when
/// it can ([`Git::cache_can_build_bridge_for`]), and says so; else
/// origin's own failure is said.
///
/// A handoff built on others never pushed lacks commits the cache never
/// held: its bridge is cut from the cache with those joined to it
/// ([`stack_joined`]), under the same rules, the cache itself left as it is.
pub(crate) async fn deliver(flow: &Flow<'_>, d: Delivery<'_>) -> Result<Delivered, String> {
    let Delivery { bundle, sha256, branch, commit, base_commit, needs, handoff, target, checkout, folder, origin_url, unshallow, for_origin_fetch, bundle_stage } = d;
    let (checked, folder) = checked_base(flow, folder, base_commit, &needs, origin_url).await?;
    // Unshallowing asked of a full checkout is nothing to do: it is
    // delivered as ever.
    let needs_unshallow = unshallow && checked.is_shallow;
    // What the receiver lacks: as it said, from a node that checks every
    // prerequisite; else (a node from before) judged on the hub from its
    // boundary, unless the bundle needs its base alone and it holds it.
    let missing = if needs.is_empty() {
        Some(Vec::new())
    } else if checked.prerequisites_checked {
        Some(shas(&checked.missing_prerequisites, GIT_HANDOFF_PREREQUISITES_MOST).into_iter().filter(|sha| needs.contains(sha)).collect())
    } else if checked.has_base && needs.len() == 1 && needs[0] == base_commit {
        Some(Vec::new())
    } else if checked.has_base && !checked.is_shallow {
        // Every prerequisite of a bundle cut at `^<base>` is the base or an
        // ancestor of it, and a full checkout holding the base holds them
        // all: nothing to bridge, origin never asked.
        Some(Vec::new())
    } else {
        None
    };
    let (mut bridged_commits, mut bridged_packs) = (0usize, 0usize);
    let staged = Staged::by(flow.node, None);
    let mut warning = None;
    let (mut unjoined, mut unjoined_head) = (None, None);
    let mut unshallow_partial = false;
    let bridge = if !needs_unshallow && missing.as_ref().is_some_and(Vec::is_empty) {
        None
    } else {
        // A handoff with a network `origin` is bridged from it alone; one
        // with a local path or none (published before the hub refused
        // them, or a sleep's checkpoint) from the receiver's own `origin`,
        // when that is a network one. Either is still held to the
        // project's own repositories.
        let bridge_origin = match origin_url {
            Some(url) if flow.remotes.allows_local_origin() || !is_local_origin_url(url) => Some(url),
            _ => checked.origin_url.as_deref().map(str::trim).filter(|url| !is_local_origin_url(url)).or(origin_url),
        };
        let Origin { remote, token_note, cli_offline, .. } = flow.remotes.remote(bridge_origin).await.map_err(|why| bridge_refused(why, base_commit, checked.has_base, missing.as_deref(), needs_unshallow))?;
        let allowed = cache_allowed(&remote, token_note.as_deref(), cli_offline);
        let note = if remote.auth.is_none() { token_note } else { None };
        let cache = flow.store.cache_path(flow.project.as_str(), &remote.url);
        let pack = Removed(flow.store.scratch()?.join(unique_name("bridge-")));
        let packs = RemovedDir(flow.store.scratch()?.join(unique_name("bridge-packs-")));
        let receiver = BaseCheck {
            has_base: checked.has_base,
            head_commit: checked.head_commit.clone().filter(|sha| check_commit_sha(sha).is_ok()),
            is_shallow: checked.is_shallow,
            shallow_roots: shas(&checked.shallow_roots, GIT_HANDOFF_SHALLOW_ROOTS_MOST),
            known_commits: shas(&checked.known_commits, GIT_HANDOFF_KNOWN_COMMITS_MOST),
            missing_prerequisites: missing.clone().unwrap_or_default(),
            origin_url: None,
            root_dir: String::new(),
        };
        let multipack = flow.takes_bridge_multipack;
        let total_most = bridge_total_most(&remote.url);
        let limits = if receiver.is_shallow { bridge_limits(&remote.url, multipack) } else { full_bridge_limits(&remote.url, multipack) };
        let bridge_most = limits.max_commits;
        // Each boundary commit once, as the bridge reads them.
        let roots_named = receiver.shallow_roots.iter().collect::<std::collections::HashSet<_>>().len();
        let ((plan, warned), packs) = {
            // The cache is held while it is fetched and the pack cut, never
            // while the pack goes to a machine. Both it and the packs' folder
            // are the work's until it is over, should this be given up first.
            let held = cache_lock(&cache).lock_owned().await;
            let wanted_still = Wanted::of(&flow.store.room);
            let (base, out, packs_dir, git) = (base_commit.to_owned(), pack.0.clone(), packs.0.clone(), git_for(&remote.url).with_split_room(flow.store.split_room(&wanted_still)?));
            let (tip, landing) = (commit.to_owned(), target.to_owned());
            let (store, handoff, now) = (flow.store.clone(), handoff.cloned(), flow.now);
            let (made, (pack, packs, held)) = blocking_with((pack, packs, held), move || {
                if needs_unshallow {
                    return unshallow_bridge(&git, &cache, &remote, &receiver, missing, &needs, &base, unshallow_limits(&remote.url, multipack), &out, &packs_dir, allowed, note.as_deref()).map(|plan| (plan, None));
                }
                let cut_from = |git: &Git, at: &Path, missing: &[String]| git.build_bridge_for_with_limits(at, missing, Some(&base), &receiver, limits, &out, &packs_dir);
                let cut = |missing: &[String]| cut_from(&git, &cache, missing);
                // A bridge past what is sent, where no sync would make it
                // less, or one the hub has no room for: said now, never cut
                // again nor hidden behind origin's own failure.
                let stands = |git: &Git, at: &Path, why: &str| why.starts_with(NO_SCRATCH_ROOM) || (is_past_bridge_bytes(why) && git.cache_knows_all_of(at, &receiver));
                // A base over the checkout that came alone, where a commit it
                // named is unknown here: a sync may show it holds more of the
                // way, so the two are joined. Asked of origin first.
                let nearer = |git: &Git, at: &Path, plan: &pill_git_handoff::BridgePlan| plan.unjoined == Some(UnjoinedBridge::Behind) && !git.cache_knows_all_of(at, &receiver);
                // The packs of a plan not taken go at once: kept, they would
                // count against the next one cut, and others meanwhile, in
                // the room the hub's own copies have.
                let discard = || {
                    let _ = std::fs::remove_file(&out);
                    remove_packs_dir(&packs_dir);
                };
                let wanted = missing.clone().unwrap_or_else(|| needs.clone());
                let joined = |look_into: bool| match &handoff {
                    Some(handoff) => stack_joined(&store, &git, &cache, handoff, &wanted, now, look_into),
                    None => Ok(None),
                };
                // Warm: the cache holds all the bridge is cut from.
                if allowed {
                    let warm = match &missing {
                        Some(missing) if git.cache_holds_bridge_inputs_for(&cache, missing, Some(&base), &receiver) => Some(missing.clone()),
                        None if git.cache_holds_bridge_inputs_for(&cache, &needs, Some(&base), &receiver) => git.infer_missing_prerequisites(&cache, &needs, &base, receiver.has_base, &receiver).ok(),
                        _ => None,
                    };
                    match warm {
                        Some(missing) if missing.is_empty() => return Ok((None, None)),
                        Some(missing) => {
                            match cut(&missing) {
                                Ok(plan) if !nearer(&git, &cache, &plan) => return Ok((Some(plan), None)),
                                Err(why) if stands(&git, &cache, &why) => return Err(why),
                                Ok(_) => discard(),
                                Err(_) => {}
                            }
                        }
                        // Warm but for the handoffs it is stacked on, found by
                        // their commits alone: a base the cache is only behind
                        // on is not looked for in any bundle, nor anything for
                        // a checkout the cache is behind.
                        None if !git.cache_knows_receiver(&cache, &receiver) => {}
                        None => {
                            if let Ok(Some(joined)) = joined(false) {
                                let (git, at) = (joined.git(), joined.path());
                                if git.cache_holds_bridge_inputs_for(at, &wanted, Some(&base), &receiver) {
                                    let missing = match &missing {
                                        Some(missing) => Ok(missing.clone()),
                                        None => git.infer_missing_prerequisites(at, &needs, &base, receiver.has_base, &receiver),
                                    };
                                    match missing {
                                        Ok(missing) if missing.is_empty() => return Ok((None, None)),
                                        Ok(missing) => match cut_from(git, at, &missing) {
                                            Ok(plan) if !nearer(git, at, &plan) => return Ok((Some(plan), None)),
                                            Err(why) if stands(git, at, &why) => return Err(why),
                                            Ok(_) => discard(),
                                            Err(_) => {}
                                        },
                                        Err(_) => {}
                                    }
                                }
                            }
                        }
                    }
                }
                let failed = match git.sync_cache(&cache, &remote) {
                    Ok(()) => {
                        let (joined, unstacked) = match joined(true) {
                            Ok(joined) => (joined, None),
                            Err(why) => (None, Some(why)),
                        };
                        let (git, at) = joined.as_ref().map_or((&git, cache.as_path()), |joined| (joined.git(), joined.path()));
                        let missing = match missing {
                            Some(missing) => missing,
                            None => git.infer_missing_prerequisites(at, &needs, &base, receiver.has_base, &receiver)?,
                        };
                        if missing.is_empty() {
                            return Ok((None, None));
                        }
                        // Why no handoff supplies what it lacks, said only
                        // when it does lack it.
                        if let Some(why) = unstacked.filter(|_| missing.iter().any(|sha| !git.has_commit(at, sha))) {
                            return Err(why);
                        }
                        return cut_from(git, at, &missing).map(|plan| (Some(plan), None));
                    }
                    Err(failed) => failed,
                };
                // Origin could not be reached: from the cache, only where it
                // may stand in, and only while origin is away for a while.
                let refused = |failed: String| Err(with_token_note(failed, note.as_deref()));
                if !allowed || is_definitive_refusal(&failed) || !(cli_offline || pill_git_handoff::is_transient_remote_error(&failed)) {
                    return refused(failed);
                }
                let joined = joined(true).unwrap_or(None);
                let (git, at) = joined.as_ref().map_or((&git, cache.as_path()), |joined| (joined.git(), joined.path()));
                let missing = match missing {
                    Some(missing) => missing,
                    None if git.cache_can_build_bridge_for(at, &needs, Some(&base), &receiver) => match git.infer_missing_prerequisites(at, &needs, &base, receiver.has_base, &receiver) {
                        Ok(missing) => missing,
                        Err(_) => return refused(failed),
                    },
                    None => return refused(failed),
                };
                if missing.is_empty() {
                    return Ok((None, None));
                }
                if !git.cache_can_build_bridge_for(at, &missing, Some(&base), &receiver) {
                    return refused(failed);
                }
                let plan = match cut_from(git, at, &missing) {
                    Ok(plan) => plan,
                    Err(why) if why.starts_with(NO_SCRATCH_ROOM) => return Err(why),
                    Err(_) => return refused(failed),
                };
                let why = if cli_offline { no_key_reason(note.as_deref()) } else { failed.clone() };
                let mut warned = Unreached { why, said: vec!["the history this checkout lacked was bridged from the hub's cache of origin, which may be behind it".to_owned()] };
                // The receiver's own boundary the cache never held: its
                // history and the bridged one meet nowhere here (a base left
                // unjoined for its distance, or from HEAD alone, is said by
                // the caller).
                if plan.unjoined.is_none() && plan.unjoined_head.is_none() && receiver.is_shallow && receiver.shallow_roots.iter().any(|root| !git.has_commit(at, root)) {
                    let (from, to) = (&base[..12], &tip[..12]);
                    let head = head_before(checkout, receiver.head_commit.as_deref());
                    let (this, onto) = if checkout { ("the history this checkout was on", head.as_str()) } else { ("this checkout's history", "this checkout") };
                    warned.said.push(format!("{this} is not joined to it: `git diff {from}..{to}` works; to rebase it onto {onto}, `git rebase --onto {head} {from} {landing}`"));
                }
                Ok((Some(plan), Some(warned)))
            })
            .await
            .map_err(|why| if is_past_bridge_bytes(&why) { past_bridge_bytes(&why, multipack, total_most) } else { why })
            .map_err(|why| if for_origin_fetch { of_fetched_commit(&why) } else { why })?;
            drop(held);
            (made, (pack, packs))
        };
        warning = warned;
        plan.map(|plan| {
            (bridged_commits, bridged_packs) = (plan.commits, plan.packs.len());
            unjoined = plan.unjoined.map(|lies| (lies, bridge_most));
            unjoined_head = plan.unjoined_head.map(|lies| OffHead { lies, unknown: plan.head_unknown });
            // A new boundary, or one of those it named left: deepened, not
            // yet whole.
            unshallow_partial = needs_unshallow && (!plan.new_shallow_roots.is_empty() || plan.drop_shallow_roots.len() < roots_named);
            (plan, packs)
        })
    };
    // The bundle beside the bridge's packs, which are on the hub's disk until
    // they are all sent.
    let mut files = vec![(bundle_stage, bundle, sha256)];
    if let Some((plan, _)) = &bridge {
        files.extend(plan.packs.iter().map(|made| (GitStageKind::BridgePack, made.path.as_path(), made.sha256.as_str())));
    }
    // A kept bundle may be let go for space once it was checked, while its
    // bridge was cut and sent.
    let sent = send_files(flow, &files, &staged.tokens).await.map_err(past_staged_bundle).map_err(|why| match handoff {
        Some(handoff) => gone_or(bundle, handoff, why),
        None => why,
    })?;
    let mut sent = sent.into_iter();
    drop(files);
    let payload = sent.next().ok_or("nothing was sent")?;
    let bridge = match bridge {
        Some((plan, _packs)) => {
            let first = sent.next().ok_or("the hub cut a bridge of no pack")?;
            Some(GitBridge { pack: first, extra_packs: sent.collect(), new_shallow_roots: plan.new_shallow_roots, drop_shallow_roots: plan.drop_shallow_roots })
        }
        None => None,
    };
    let order = HubFrame::GitBundleApply(GitBundleApply {
        id: new_id("apply"),
        thread: flow.thread.clone(),
        folder,
        branch: branch.to_owned(),
        bundle: payload,
        bridge,
        target_ref: target.to_owned(),
        expected_commit: commit.to_owned(),
        checkout,
    });
    // The machine's from here on: it removes them itself however the fetch
    // ends there, and may still be at it once the hub waits no longer.
    staged.take();
    let answer = flow.ask(order).await?;
    let NodeFrame::GitBundleApplied(applied) = answer else { return Err(error_of(&answer).unwrap_or_default()) };
    if let Some(why) = applied.error {
        return Err(why);
    }
    if applied.commit != commit {
        return Err("the machine fetched another commit than the one sent".into());
    }
    let mut capped_roots = needs_unshallow && checked.shallow_roots.len() >= GIT_HANDOFF_SHALLOW_ROOTS_MOST;
    // What the machine holds once it is done outranks the plan: it leaves
    // out a bridge's new roots its refs already reach, so a window the plan
    // left partial can end with no boundary at all (and one the plan made
    // whole can keep a root its fetch cut). A node from before says
    // nothing: the plan stands.
    let unshallowed = match applied.shallow {
        Some(false) => {
            unshallow_partial = false;
            capped_roots = false;
            needs_unshallow
        }
        Some(true) => false,
        None => needs_unshallow && !unshallow_partial && !capped_roots,
    };
    let head = head_before(applied.checked_out, checked.head_commit.as_deref());
    Ok(Delivered { applied, bridged_commits, bridged_packs, warning, unjoined, unjoined_head, head, unshallowed, capped_roots, unshallow_partial })
}

/// Why what came alone is not joined to the checkout's history, as a warning
/// says it of the commit it names first: where that one lies from it, past
/// the `most` commits a bridge carries.
fn why_unjoined(lies: UnjoinedBridge, most: usize) -> String {
    format!("{}, and a bridge joining the two would carry more than {most} commits, the most the hub sends: it came cut off at a shallow root, the two histories not joined", lies_from(lies))
}

/// Why `git merge-base` with `head` (what the checkout's HEAD is called,
/// [`Delivered::head`]) finds nothing, or may not, for a base a bridge joined
/// to a side shallow root, as a warning says it of the commit it names first.
/// Not that HEAD's way was past the most a bridge carries: a nearer side root
/// may be taken for other reasons.
fn why_head_unjoined(off: OffHead, head: &str) -> String {
    let lies = lies_from(off.lies);
    if off.unknown {
        format!("{lies}, and the bridge joined it to only some of this checkout's shallow roots, maybe not to {head}, a commit the hub does not have from origin")
    } else {
        format!("{lies}, and the bridge joined it only to a side shallow root, not to {head}")
    }
}

/// Where a commit lies from the checkout's history, as a warning says it.
fn lies_from(lies: UnjoinedBridge) -> &'static str {
    match lies {
        UnjoinedBridge::Beside => "is on a branch beside this checkout's history",
        UnjoinedBridge::Drifted => "is older than this checkout's shallow boundary",
        UnjoinedBridge::Behind => "is ahead of this checkout's shallow boundary",
    }
}

/// Why a bridge was refused, as `git_fetch` says it: of the commit fetched,
/// where [`Git::build_bridge_for`] speaks of a handoff.
fn of_fetched_commit(why: &str) -> String {
    why.replace("the handoff's base", "the fetched commit's base").replace("the handoff's prerequisite", "the fetched commit's prerequisite")
}

/// The hub's cache with the live handoffs `handoff` is stacked on joined to
/// it, for a bridge of `wanted` (commits it needs): none when the cache
/// holds them all; refused, saying why, when one is neither in it nor
/// supplied by a handoff. The cache is only read. Bundles are looked into
/// for a commit no handoff is at only with `look_into`.
fn stack_joined(store: &Store, git: &Git, cache: &Path, handoff: &Handoff, wanted: &[String], now: i64, look_into: bool) -> Result<Option<Joined>, String> {
    if !cache.join("HEAD").is_file() || wanted.iter().all(|sha| git.has_commit(cache, sha)) {
        return Ok(None);
    }
    let limits = StackLimits::HUB;
    let looking = git.clone().with_wait_at_most(limits.wait);
    let carried: Carried<'_> = &|under, part| looking.bundle_commits(cache, under, part);
    let stack = store.stack_under(handoff, wanted, now, Look { held: &|sha| Ok(git.has_commit(cache, sha)), carried: look_into.then_some(carried), limits })?;
    if let Some(lost) = stack.unresolved.first() {
        return Err(unstacked(lost, &handoff.base_commit));
    }
    git.join_bundles(cache, &stack.imports()).map(Some)
}

/// Why a handoff built on `base` that needs `lost` has no bridge: the commit
/// that is missing said, however far under it.
fn unstacked(lost: &Unresolved, base: &str) -> String {
    let what = if lost.commit == base { "base" } else { "prerequisite" };
    let short = |sha: &str| sha.get(..12).unwrap_or(sha).to_owned();
    let (commit, lacks) = (short(&lost.commit), short(&lost.lacks));
    if commit == lacks {
        format!("the handoff's {what} {commit} is not on origin, and no live handoff of this project carries it, so the hub cannot bridge it")
    } else {
        format!("the handoff's {what} {commit} is not on origin, and the live handoff that carries it needs {lacks}, which is neither on origin nor in a live handoff of this project, so the hub cannot bridge it")
    }
}

/// Takes `handoff`'s bundle into the hub's cache onto `into_ref`, to push or
/// tag, the cache just synced: with the live handoffs it is stacked on when
/// it needs commits origin lacks ([`Git::import_bundle_chain`]), which are
/// said. One those do not root on origin is refused as it is on its own.
/// `fits` is what the push or tag is held to before it is made, asked before
/// the cache is given a stack ([`Git::import_bundle_chain_if`]): a name
/// taken, a branch moved or a lease gone wrong leaves nothing there to
/// refuse the next try.
#[allow(clippy::too_many_arguments)]
fn take_stacked(store: &Store, git: &Git, cache: &Path, handoff: &Handoff, bundle: &Path, into_ref: &str, now: i64, fits: impl FnOnce(&Git, &Path) -> Result<(), String>) -> Result<Vec<Handoff>, String> {
    let limits = StackLimits::HUB;
    let looking = git.clone().with_wait_at_most(limits.wait);
    let carried: Carried<'_> = &|under, part| looking.bundle_commits(cache, under, part);
    let mut stack = store.stack_under(handoff, &prerequisites_of(bundle).map_err(|why| gone_or(bundle, handoff, why))?, now, Look { held: &|sha| git.is_on_origin(cache, sha), carried: Some(carried), limits })?;
    if !stack.unresolved.is_empty() {
        stack.handoffs.clear();
    }
    let mut chain = stack.imports();
    chain.push(BundleImport { bundle, branch: &handoff.branch, commit: &handoff.commit });
    git.import_bundle_chain_if(cache, &chain, into_ref, fits).map_err(|why| gone_or(bundle, handoff, why))?;
    Ok(stack.handoffs.into_iter().map(|stacked| stacked.handoff).collect())
}

/// The handoffs `handoff` was stacked on, put on origin with it by `tool`,
/// as its answer says them (`stacked_on`, each one's thread only when
/// `seen`, else null) and the hub's log: the push ledger names the one
/// handoff alone.
fn say_stacked(tool: &str, handoff: &Handoff, stacked: &[Handoff], seen: &Seen, out: &mut Value) {
    if stacked.is_empty() {
        return;
    }
    out["stacked_on"] = stacked.iter().map(|h| json!({ "handoff": h.id, "commit": h.commit, "branch": h.branch, "source_thread": seen.has(&h.source_thread).then_some(&h.source_thread), "auto": h.auto })).collect();
    let ids: Vec<&str> = stacked.iter().map(|h| h.id.as_str()).collect();
    eprintln!("pill-hub: {tool} put handoff {} on origin with those it is stacked on: {}", handoff.id, ids.join(", "));
}

/// The most commits one bridge from `url` carries to a shallow checkout
/// ([`Git::build_bridge_for`]).
fn bridge_commits_most(url: &str) -> usize {
    #[cfg(test)]
    if let Some(most) = tests::bridge_commits_most(url) {
        return most;
    }
    let _ = url;
    BRIDGE_COMMITS_MOST
}

/// What one bridge from `url` carries ([`Git::build_bridge_for`]) to a
/// shallow checkout, on a machine that takes several packs
/// (`takes_multipack`), or one alone.
fn bridge_limits(url: &str, takes_multipack: bool) -> BridgeLimits {
    limits_of(bridge_commits_most(url), (bridge_pack_most(url), bridge_total_most(url)), takes_multipack)
}

/// [`bridge_limits`] for a full checkout: as many commits as unshallowing
/// carries ([`unshallow_most`]), since one just unshallowed may lie as far
/// behind the next branch it fetches.
fn full_bridge_limits(url: &str, takes_multipack: bool) -> BridgeLimits {
    limits_of(unshallow_most(url).0, (bridge_pack_most(url), bridge_total_most(url)), takes_multipack)
}

/// [`bridge_limits`] for an unshallowing one ([`unshallow_most`]).
fn unshallow_limits(url: &str, takes_multipack: bool) -> BridgeLimits {
    let (commits, bytes) = unshallow_most(url);
    limits_of(commits, (bytes, bridge_total_most(url)), takes_multipack)
}

fn limits_of(commits: usize, (pack_bytes, total_bytes): (u64, u64), takes_multipack: bool) -> BridgeLimits {
    if takes_multipack {
        BridgeLimits { max_pack_bytes: pack_bytes, max_total_bytes: total_bytes, ..BridgeLimits::multipack(commits) }
    } else {
        BridgeLimits::single(commits, pack_bytes)
    }
}

/// The most one pack of a bridge from `url` takes before it is split.
fn bridge_pack_most(url: &str) -> u64 {
    #[cfg(test)]
    if let Some(most) = tests::bridge_pack_most(url) {
        return most;
    }
    let _ = url;
    GIT_HANDOFF_BRIDGE_MOST
}

/// The most all the packs of a bridge from `url` take together.
fn bridge_total_most(url: &str) -> u64 {
    #[cfg(test)]
    if let Some(most) = tests::bridge_total_most(url) {
        return most;
    }
    let _ = url;
    GIT_HANDOFF_BRIDGE_TOTAL_MOST
}

/// Said of what is past the most the hub sends any machine: what brings it
/// all the same, or keeps the next within it.
const PAST_ANY_MACHINE: &str = "fetch it with git where origin's key is, or keep large files in Git LFS or in smaller commits";

/// What else brings a fetch a machine takes too little for, short of
/// updating it: a new sandbox, whose node is the newest. It begins with the
/// tip of each default branch alone, so what was fetched (another branch, a
/// handoff, older history) is still to be fetched there.
fn or_elsewhere() -> String {
    format!("or start a fresh cloud sandbox thread, which begins with the latest commit of each project repository's default branch (up to {} MiB each), then fetch again there", crate::sandbox_git::SeedLimits::default().most_bytes >> 20)
}

/// Why a bridge past the bytes it may take was refused
/// ([`is_past_bridge_bytes`]), with what to do about it: what an updated
/// machine takes where this one takes a single pack, else what goes around
/// the hub's own limit (which one of unshallowing says already). So too for
/// one whose size on disk, where it says it, is past twice `total_most`, the
/// most a bridge of several packs takes: an updated machine is refused it
/// the same.
fn past_bridge_bytes(why: &str, takes_multipack: bool, total_most: u64) -> String {
    let around = why.contains("where origin's key is");
    let past_any = bridge_disk_said(why).is_some_and(|disk| disk > total_most.saturating_mul(2));
    if !takes_multipack && !past_any {
        let update = update_for_multipack(format!("up to {} MiB of missing history", GIT_HANDOFF_BRIDGE_TOTAL_MOST >> 20));
        let git = if around { "" } else { ", or fetch it with git where origin's key is" };
        format!("{why}; {update}, {}{git}", or_elsewhere())
    } else if around {
        why.to_owned()
    } else {
        format!("{why}: {PAST_ANY_MACHINE}")
    }
}

/// Why a machine refused a file staged on it (in its node's own words), with
/// what to do where it is one from before [`GIT_HANDOFF_BUNDLE_MOST`] was
/// raised: the hub sends none larger than that, so a machine that takes less
/// is older.
fn past_staged_bundle(why: String) -> String {
    if why.starts_with(GIT_STAGED_MOST_REFUSAL) {
        format!("{why}; this machine runs an older pill.dev: update it to take up to {} MiB, {}", GIT_HANDOFF_BUNDLE_MOST >> 20, or_elsewhere())
    } else {
        why
    }
}

/// What a machine that takes one pack alone is told of a fetch past it:
/// `takes`, what it would take once updated.
fn update_for_multipack(takes: String) -> String {
    format!("this machine runs a pill.dev from before {}: update it to take {takes}", pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE)
}

/// The most commits and bytes one unshallowing bridge from `url` carries
/// ([`Git::build_unshallow_bridge`]): past either, it deepens a window at a
/// time.
fn unshallow_most(url: &str) -> (usize, u64) {
    #[cfg(test)]
    if let Some(most) = tests::unshallow_most(url) {
        return most;
    }
    let _ = url;
    (UNSHALLOW_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST)
}

/// The most bytes the one commit `git_fetch` carries from `url` may take:
/// as much as one bridge pack, as a repository begun from one whole commit
/// may; as much as a handoff's for a machine that takes larger files staged
/// ([`GIT_HANDOFF_BUNDLE_MOST`], `takes_multipack`).
fn fetch_bundle_most(url: &str, takes_multipack: bool) -> u64 {
    #[cfg(test)]
    if let Some(most) = tests::fetch_most(url, takes_multipack) {
        return most;
    }
    let _ = url;
    if takes_multipack {
        GIT_HANDOFF_BUNDLE_MOST
    } else {
        GIT_HANDOFF_BRIDGE_MOST
    }
}

/// The bytes past which `git_fetch`'s bundle from `url` is staged as
/// [`GitStageKind::BridgePack`]: the most any machine, one from before a
/// handoff carried more too, takes staged as [`GitStageKind::Bundle`].
fn bundle_stage_threshold(url: &str) -> u64 {
    #[cfg(test)]
    if let Some((_, threshold)) = tests::fetch_limits(url) {
        return threshold;
    }
    let _ = url;
    GIT_HANDOFF_LEGACY_BUNDLE_MOST
}

/// What a handoff's bundle of `bytes` is staged as: a bridge's pack where a
/// machine from before [`GIT_HANDOFF_BUNDLE_MOST`] was raised takes it so
/// alone, as one bundle otherwise (past what a pack may be, only a newer
/// machine takes it at all).
fn handoff_stage(bytes: u64, takes_multipack: bool) -> GitStageKind {
    stage_past(GIT_HANDOFF_LEGACY_BUNDLE_MOST, staged_pack_most(takes_multipack), bytes)
}

/// The most a machine takes staged as [`GitStageKind::BridgePack`].
fn staged_pack_most(takes_multipack: bool) -> u64 {
    if takes_multipack {
        GIT_HANDOFF_BRIDGE_SINGLE_MOST
    } else {
        GIT_HANDOFF_BRIDGE_MOST
    }
}

/// [`staged_pack_most`], for `git_fetch`'s bundle from `url`.
fn fetch_pack_most(url: &str, takes_multipack: bool) -> u64 {
    #[cfg(test)]
    if let Some(most) = tests::fetch_pack_most(url) {
        return most;
    }
    let _ = url;
    staged_pack_most(takes_multipack)
}

/// What a bundle of `bytes` is staged as: a bridge's pack past `threshold`
/// and up to `pack_most`, else as the bundle it is.
fn stage_past(threshold: u64, pack_most: u64, bytes: u64) -> GitStageKind {
    if bytes > threshold && bytes <= pack_most {
        GitStageKind::BridgePack
    } else {
        GitStageKind::Bundle
    }
}

/// The bridge [`deliver`] sends a shallow receiver asked to be unshallowed
/// ([`Git::build_unshallow_bridge`]): every one of its connected boundary
/// commits dropped, the whole history under them and under what it lacks
/// (`missing`, as it said; else judged on the hub from `needs`) carried.
/// Cut from the hub's cache when it holds all of that (its commits never
/// change, so a refusal there stands; while origin is away this is the
/// cache's one stand-in), else after the cache is synced, a failed sync
/// refused as it was said: never a boundary commit dropped blind. A node
/// from before `prerequisites_checked` whose lack the warm cache cannot
/// judge is judged after the sync, as an ordinary bridge is. A fresh `git
/// init` given a root commit has nothing to carry.
#[allow(clippy::too_many_arguments)]
fn unshallow_bridge(git: &Git, cache: &Path, remote: &Remote, receiver: &BaseCheck, missing: Option<Vec<String>>, needs: &[String], base: &str, limits: BridgeLimits, out: &Path, packs_dir: &Path, allowed: bool, note: Option<&str>) -> Result<Option<pill_git_handoff::BridgePlan>, String> {
    let nothing_to_carry = |missing: &[String]| missing.is_empty() && receiver.shallow_roots.is_empty() && receiver.head_commit.is_none() && !receiver.has_base;
    let infer = || git.infer_missing_prerequisites(cache, needs, base, receiver.has_base, receiver);
    let cut = |missing: &[String]| -> Result<Option<pill_git_handoff::BridgePlan>, String> {
        if nothing_to_carry(missing) {
            return Ok(None);
        }
        git.build_unshallow_bridge_from_with_limits(cache, missing, receiver, Some(base), limits, out, packs_dir).map(Some)
    };
    // Warm: the cache holds every commit the pack is cut from.
    if allowed && git.cache_holds_unshallow_inputs(cache, missing.as_deref().unwrap_or(needs), receiver) {
        let warm = match &missing {
            Some(missing) => Some(missing.clone()),
            None => infer().ok(),
        };
        if let Some(missing) = warm {
            return cut(&missing);
        }
    }
    if let Err(failed) = git.sync_cache(cache, remote) {
        return Err(with_token_note(failed, note));
    }
    let missing = match missing {
        Some(missing) => missing,
        None => infer()?,
    };
    cut(&missing)
}

async fn list(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let who = caller(way, thread, false).await?;
    let store = store_of(way)?;
    let filter = filter_of(args)?;
    let remotes = WayRemotes { way, project: who.project.clone(), thread: thread.clone(), write: false };
    list_with(store, &who.project, thread, &remotes, filter, now_of(way)).await
}

/// [`LIST`]'s answer to `caller`, a thread of `project`: each handoff's
/// thread and item named only when the caller sees them ([`Seen`]). Narrowed
/// to a `thread` or an `item` it does not see, the answer is that of one
/// nothing was published by or for: never whether it is there, nor what was
/// done.
async fn list_with(store: Arc<Store>, project: &ProjectId, caller: &ThreadId, remotes: &dyn Remotes, filter: Filter, now: i64) -> Result<Value, String> {
    let seen = Seen::of(remotes, caller, filter.thread.as_deref(), filter.item.as_deref()).await;
    if filter.thread.as_deref().is_some_and(|thread| !seen.has(thread)) || filter.item.as_deref().is_some_and(|item| !seen.has_item(item)) {
        return Ok(list_page(Vec::new()));
    }
    let project = project.to_string();
    let found = blocking(move || store.list(&project, &filter, now)).await?;
    // What it was narrowed to is every row's, and known already.
    let seen = seen.also(remotes, found.iter().map(|handoff| handoff.source_thread.as_str()), found.iter().filter_map(|handoff| handoff.item.as_deref())).await;
    Ok(list_page(found.iter().map(|handoff| seen.json(handoff)).collect()))
}

/// What a cut [`LIST`] answer says beside its list: fixed, naming only
/// arguments the tools take.
const LIST_CUT_NOTE: &str = "cut to stay under 4096 B: entries are trimmed, and `more_handoffs` names the next ones in short (branch_fetch any by its `handoff`); `remaining` counts those within `limit` not named: narrow with `branch`, `item`, `commit`, `thread` or `repo`";

/// The bytes each entry of a cut list is trimmed to ([`bound_entry`]), or
/// its even share of the page where that is more: an ordinary one is whole
/// within it, and one of a hundred files leaves room for the rest.
const LIST_ENTRY_BYTES: usize = 1_024;

/// The characters of its commit a handoff named in short keeps: enough for
/// `commit` to find it.
const LIST_COMMIT_CHARS: usize = 12;

/// [`LIST`]'s answer: the handoffs a thread may see (`entries`, newest
/// first, narrowed already), held under
/// [`crate::projection::AGENT_READ_BYTE_CAP`] bytes. One that fits is the
/// list alone. One that does not says so (`truncated`, `note`), trims every
/// entry, and names those past the first few in short (`more_handoffs`:
/// `handoff`, `branch` and the start of `commit`), so each can still be
/// fetched: as many entries as leave room to name all the rest, or the first
/// alone and as many names as fit. `remaining` counts those neither listed
/// nor named.
fn list_page(entries: Vec<Value>) -> Value {
    use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
    let total = entries.len();
    let whole = json!({ "handoffs": entries });
    if json_bytes(&whole) <= AGENT_READ_BYTE_CAP {
        return whole;
    }
    let mut out = json!({ "handoffs": [], "more_handoffs": [], "truncated": true, "remaining": total, "note": LIST_CUT_NOTE });
    let room = AGENT_READ_BYTE_CAP.saturating_sub(json_bytes(&out));
    let Value::Object(mut whole) = whole else { return out };
    let Some(Value::Array(mut entries)) = whole.remove("handoffs") else { return out };
    let rows: Vec<Value> = entries.iter().map(short_row).collect();
    let most = LIST_ENTRY_BYTES.max((room / total).saturating_sub(1));
    for entry in &mut entries {
        bound_entry(entry, most);
    }
    // A comma beside each is room enough for the first's too.
    let size = |value: &Value| json_bytes(value) + 1;
    // The first entry in full and the rest in short, then each next one in
    // full while all still fit.
    let mut full = 1;
    let mut used = size(&entries[0]) + rows[1..].iter().map(size).sum::<usize>();
    while full < total {
        used += size(&entries[full]) - size(&rows[full]);
        if used > room {
            break;
        }
        full += 1;
    }
    entries.truncate(full);
    let mut left = room.saturating_sub(entries.iter().map(size).sum());
    let more: Vec<Value> = rows
        .into_iter()
        .skip(full)
        .map_while(|row| {
            left = left.checked_sub(size(&row))?;
            Some(row)
        })
        .collect();
    out["remaining"] = json!(total - full - more.len());
    out["handoffs"] = json!(entries);
    out["more_handoffs"] = json!(more);
    out
}

/// A listed handoff in short: what fetches it, and what it is of.
fn short_row(entry: &Value) -> Value {
    let commit: String = entry["commit"].as_str().unwrap_or_default().chars().take(LIST_COMMIT_CHARS).collect();
    json!({ "handoff": entry["handoff"], "branch": entry["branch"], "commit": commit })
}

/// The characters [`bound_entry`] keeps of a text it cuts.
const LIST_TEXT_CHARS: usize = 200;

/// Holds one entry of a cut list to `most` bytes: first its files, then
/// its commits' subjects, keep only what fits (`files_omitted` and
/// `subjects_omitted` say how many were left), then its longest texts are
/// cut. One that fits is left as it is.
fn bound_entry(entry: &mut Value, most: usize) {
    use crate::projection::{json_bytes, truncate_utf8_chars};
    for (key, omitted) in [("files_changed", "files_omitted"), ("subjects", "subjects_omitted")] {
        if json_bytes(entry) <= most {
            return;
        }
        let Some(items) = entry[key].as_array().filter(|items| !items.is_empty()).cloned() else { continue };
        let total = items.len();
        entry[key] = json!([]);
        entry[omitted] = json!(total);
        let mut room = most.saturating_sub(json_bytes(entry));
        let kept: Vec<Value> = items
            .into_iter()
            .map_while(|item| {
                // A comma beside each is room enough for the first's too.
                room = room.checked_sub(json_bytes(&item) + 1)?;
                Some(item)
            })
            .collect();
        entry[omitted] = json!(total - kept.len());
        entry[key] = json!(kept);
    }
    for key in ["note", "repo"] {
        if json_bytes(entry) <= most {
            return;
        }
        if let Some(text) = entry[key].as_str() {
            entry[key] = json!(truncate_utf8_chars(text, LIST_TEXT_CHARS).0);
        }
    }
}

fn filter_of(args: &Value) -> Result<Filter, String> {
    let branch = arg(args, "branch").map(str::to_owned);
    if let Some(branch) = &branch {
        check_git_ref_name(branch)?;
    }
    let commit = arg(args, "commit").map(str::to_owned);
    if let Some(commit) = &commit {
        check_commit_prefix(commit)?;
    }
    let limit = args.get("limit").and_then(Value::as_u64).map_or(LIST_DEFAULT, |n| (n as usize).clamp(1, LIST_MOST));
    let include_auto = args.get("include_auto").and_then(Value::as_bool).unwrap_or(false);
    Ok(Filter { branch, commit, item: arg(args, "item").map(str::to_owned), repo: arg(args, "repo").map(str::to_owned), thread: arg(args, "thread").map(str::to_owned), limit, include_auto })
}

/// The way on from a branch another line of work pushed, whatever ties the
/// caller to it.
const WAY_ON: &str = "push to a wip/<slug> of your own, or have the Hive push it";

/// Who pushed `prior`, as a refusal says it: the thread by its id only when
/// the caller sees it ([`PushRecord::pusher_seen`]).
fn pusher_of(prior: &PushRecord) -> String {
    if prior.pusher_seen {
        format!("thread {}", prior.thread)
    } else {
        "another thread".to_owned()
    }
}

/// The refusal of a branch another line of work pushed, and the way on
/// whatever ties the caller to it. A capped Hive is told it is capped.
fn another_line(branch: &str, prior: &PushRecord, capped: Option<&str>) -> String {
    match capped {
        Some(cap) => format!("{branch} was pushed by {}, another line of work: this Hive thread is capped as a worker is ({cap}); push to a wip/<slug> of your own", pusher_of(prior)),
        None => format!("{branch} was pushed by {}, another line of work: {WAY_ON}", pusher_of(prior)),
    }
}

/// [`another_line`] for a push that is no line of the caller's at all
/// ([`Continuation::No`]), saying what keeps it from being one
/// ([`not_its_line`]), for a caller that is no capped Hive.
fn no_line(flow: &Flow<'_>, repo: &str, branch: &str, prior: &PushRecord) -> String {
    if flow.capped.is_some() {
        return another_line(branch, prior, flow.capped);
    }
    format!("{branch} was pushed by {}, another line of work: {}", pusher_of(prior), not_its_line(&flow.lineage, repo, branch, prior))
}

/// Whether the line of work that pushed `prior` is still at it, so a pull
/// request's tie never opens it: its item still owed and not the caller's;
/// or, for a push for no item, its thread at other work now (another line,
/// still at work), or any thread a worker at other work now started
/// directly (its recorded `parent`; chiefly a helper or handoff holding
/// none of its own, whose work is its starter's). Conservative: a child
/// that recorded no item though it holds a claim of its own is walled too,
/// and so is a sibling of the caller's while the starter they share is at
/// other work. The direct starter alone, never walked further up. A Hive
/// that started it never holds it so, being at work always.
fn at_work(lineage: &Lineage, prior: &PushRecord) -> bool {
    match prior.for_item() {
        Some(item) => lineage.owed_other_items.iter().any(|owed| owed == item),
        None => lineage.active_other_threads.contains(&prior.thread) || prior.parent.as_ref().is_some_and(|parent| lineage.active_other_workers.contains(parent)),
    }
}

/// Why `prior`'s branch (`branch` of `repo`) is not the caller's line of
/// work, and what would make it so, from what ties it to pull requests as
/// it may see them alone: a tie that covers the branch but is walled off
/// (its last push not a worker's, or its line still at work, the item that
/// push was for named only when the caller sees it,
/// [`PushRecord::item_seen`]), else why none
/// of its own pull requests of this repository covers it (not read yet, a
/// fork's, another head branch, or no longer open), else how to tie one,
/// only where a tie would open it ([`line_of`]).
fn not_its_line(lineage: &Lineage, repo: &str, branch: &str, prior: &PushRecord) -> String {
    let tied = lineage.pr_ties.iter().any(|tie| pr_tie_matches(tie, repo, branch, prior));
    let prs: Vec<&OwnPr> = lineage.own_prs.iter().filter(|pr| pr.of_repo(repo)).collect();
    if prior.any_branch != Some(false) {
        if !tied && prs.is_empty() {
            return WAY_ON.to_owned();
        }
        let whose = if prior.any_branch == Some(true) { "the Hive's" } else { "made before Pill kept who pushed" };
        return format!("its last push was {whose}, which no pull request opens to your item: {WAY_ON}");
    }
    if tied && at_work(lineage, prior) {
        return match prior.for_item() {
            Some(_) if !prior.item_seen => "your item's pull request matches it, but the item its last push was for is still owed: parked, held by another thread, or not waiting on your item. Wait for it to close, have the Hive make it wait on your item (open and unclaimed), or have the Hive push it".to_owned(),
            Some(item) => format!(
                "your item's pull request matches it, but `{item}`, which its last push was for, is still owed: parked, held by another thread, or not waiting on your item. Close `{item}`, have the Hive make it wait on your item (open and unclaimed), or have the Hive push it"
            ),
            None => format!("your item's pull request matches it, but {} (or the thread that started it) still holds live work: wait for its claim to end, or have the Hive push it", pusher_of(prior)),
        };
    }
    // Its own open pull requests of this repository, the one nearest to
    // tying the branch first: a fork's head of the same name, one not read,
    // one read whose forge left out what a tie needs, then any other head
    // or fork's. Of several as near, the newest tied.
    let nearness = |pr: &OwnPr| match (pr.read, pr.fork, pr.branch.as_deref()) {
        (true, Some(true), Some(head)) if head == branch => 0,
        (false, ..) => 1,
        (true, Some(true), _) => 4,
        (true, _, Some(head)) if head != branch => 3,
        (true, ..) => 2,
    };
    if let Some(pr) = prs.iter().filter(|pr| pr.state.open()).min_by_key(|pr| nearness(pr)) {
        let number = pr.number;
        return match &pr.branch {
            _ if !pr.read => format!("your item is tied to pull request #{number}, but its head branch was not read from the forge yet (its sync is pending, or failed): retry once it is, or have the Hive push it"),
            _ if pr.fork == Some(true) => format!("your item is tied to pull request #{number}, but it is from a fork, so its head is not in this repository: {WAY_ON}"),
            None => format!("your item is tied to pull request #{number}, but the forge named no head branch for it: {WAY_ON}"),
            Some(head) if head != branch => format!("your item is tied to pull request #{number}, but its head branch is {head}, not {branch}: push there, {WAY_ON}"),
            _ if pr.fork.is_none() => format!("your item is tied to pull request #{number}, but the forge did not say whether its head is in this repository or a fork: {WAY_ON}"),
            _ => format!("your item's pull request #{number} does not open it: {WAY_ON}"),
        };
    }
    // None open: the newest tied.
    if let Some(pr) = prs.first() {
        let state = if pr.state == pill_proto::PrState::Merged { "merged" } else { "closed" };
        return format!("your item is tied to pull request #{}, but it is {state} (only an open pull request continues another line's branch): {WAY_ON}", pr.number);
    }
    if at_work(lineage, prior) {
        return WAY_ON.to_owned();
    }
    if lineage.holds_nothing {
        return format!("{WAY_ON} (or claim your item with `item_claim` and tie it to its pull request with `pr_link`)");
    }
    format!("{WAY_ON} (or tie your item to its pull request)")
}

/// How a worker's line of work stands to `prior`, the last push of
/// `target` in `repo` through Pill. A `wip/<slug>` follows
/// [`continuation`] (the threads that started it however they did, its
/// items, a closed item's follow-up), and, for a worker's push, an open
/// pull request an item it holds is tied to ([`pr_tie_matches`]): built on
/// it alone, and never while that push's item is still owed, nor its
/// thread (for a push for no item) at other work, nor the worker that
/// started that thread directly, the caller's own starter included
/// ([`at_work`]). An item still open but suspended on one the caller holds
/// is not owed by another line so ([`waiting_on_own`]).
///
/// Any other branch is held tighter. Never a push recorded `Some(true)`
/// (the uncapped Hive's or the member's, [`PushPolicy::AnyBranch`]: one
/// that could have replaced a person's branch), nor one from before the
/// ledger kept who pushed, by any thread but its own; so a thread the Hive
/// started never inherits what the Hive pushed. A push recorded
/// `Some(false)` (a worker's, or a Hive's capped by a routine to wip and
/// its own branches, that never could) follows the same ties as a
/// `wip/<slug>`'s, but a capped Hive never gains one for having started
/// its pusher (`prior.parent`).
fn line_of(flow: &Flow<'_>, repo: &str, target: &PushTarget, prior: &PushRecord) -> Result<Continuation, String> {
    // The thread that started it by its origin, whatever the lineage read.
    let started_by = flow.parent.as_ref().is_some_and(|parent| parent.as_str() == prior.thread);
    // A worker's push of a pull request an item it holds is tied to: never
    // while the line of work that pushed it is still at it.
    let pr_tied = || prior.any_branch == Some(false) && !at_work(&flow.lineage, prior) && flow.lineage.pr_ties.iter().any(|tie| pr_tie_matches(tie, repo, &target.branch, prior));
    let tied = |prior: &PushRecord| match continuation(prior, flow.thread.as_str(), &flow.claimed_items, &flow.lineage) {
        Continuation::No if pr_tied() => Continuation::IfBuiltOn,
        line => line,
    };
    if target.wip.is_some() {
        return Ok(if started_by { Continuation::Yes } else { tied(prior) });
    }
    let own = prior.thread == flow.thread.as_str();
    match prior.any_branch {
        Some(true) => Err(format!("{} was last pushed by {} as the Hive: {}; push to a branch of your own (a new name, or a wip/<slug>)", target.branch, pusher_of(prior), hive_alone(flow.capped, "moves, replaces or deletes it"))),
        None if !own => Err(no_line(flow, repo, &target.branch, prior)),
        None => Ok(Continuation::Yes),
        Some(false) if started_by => Ok(Continuation::Yes),
        // A Hive capped to wip and its own branches never gains a worker's
        // branch for having started it: by its own ties alone.
        Some(false) if flow.capped.is_some() && prior.parent.as_deref() == Some(flow.thread.as_str()) => match tied(&PushRecord { parent: None, ..prior.clone() }) {
            Continuation::No => Err(no_line(flow, repo, &target.branch, prior)),
            line => Ok(line),
        },
        Some(false) => match tied(prior) {
            Continuation::No => Err(no_line(flow, repo, &target.branch, prior)),
            line => Ok(line),
        },
    }
}

/// The live push of `target` in `repo` through Pill (its newest ledger
/// row, not a deletion), whoever made it, for a caller held to wip and its
/// own branches: what every gate of its push, replace or deletion stands
/// on, read once each time it is checked, so no two of them see the ledger
/// apart. None, unread, for any other caller: none of them asks it. Its
/// pusher is seen only when the caller's own ([`PushRecord::pusher_seen`]):
/// another's, and the item it was for ([`PushRecord::item_seen`]), are
/// looked up once a refusal is to say them ([`naming_pusher`]).
async fn live_push(flow: &Flow<'_>, repo: &str, target: &PushTarget) -> Result<Option<PushRecord>, String> {
    if flow.policy != PushPolicy::WipOnly {
        return Ok(None);
    }
    let (store, project, repo, at) = (flow.store.clone(), flow.project.to_string(), repo.to_owned(), target.remote_ref());
    let Some(mut prior) = blocking(move || store.last_push(&project, &repo, &at)).await?.filter(|prior| prior.new != ZERO_OID) else { return Ok(None) };
    prior.pusher_seen = prior.thread == flow.thread.as_str();
    Ok(Some(prior))
}

/// `prior`, with whether the caller sees who pushed it and the item it was
/// for looked up, in one read ([`PushRecord::pusher_seen`],
/// [`PushRecord::item_seen`]).
async fn sighted(flow: &Flow<'_>, prior: PushRecord) -> PushRecord {
    let (pusher, item) = ((!prior.pusher_seen).then_some(prior.thread.as_str()), prior.for_item().filter(|_| !prior.item_seen));
    let seen = Seen::of(flow.remotes, &flow.thread, pusher, item).await;
    let pusher_seen = prior.pusher_seen || seen.has(&prior.thread);
    let item_seen = prior.item_seen || prior.for_item().is_some_and(|item| seen.has_item(item));
    PushRecord { pusher_seen, item_seen, ..prior }
}

/// What `gate` makes of `live` ([`live_push`]), a refusal naming who pushed
/// it and the item that push was for when the caller sees them. Looked up
/// only once it is refused: a push or a deletion that passes reads nothing
/// more of the record, and none is refused for a sight that cannot be read.
async fn naming_pusher<T>(flow: &Flow<'_>, live: Option<&PushRecord>, gate: impl Fn(Option<&PushRecord>) -> Result<T, String>) -> Result<T, String> {
    match (gate(live), live) {
        (Err(_), Some(prior)) if prior.unsighted() => gate(Some(&sighted(flow, prior.clone()).await)),
        (passed, _) => passed,
    }
}

/// Why a push that must be built on `prior`, its branch's last
/// ([`Continuation::IfBuiltOn`]), is refused, as the hub's cache shows it:
/// said once that is let go of, and who pushed `prior` looked up
/// ([`sighted`]).
struct NotBuiltOn {
    prior: Box<PushRecord>,
    why: String,
}

/// Refused when `target` is a branch another line of work pushed (`live`,
/// its [`live_push`]; [`line_of`]), for a caller held to wip and its own
/// branches. The push it may move on only with a commit built on it
/// ([`Continuation::IfBuiltOn`]: a closed item's follow-up, or a worker's
/// push of a pull request its item is tied to), when so: checked in the
/// hub's cache once the handoff is in it. A branch deleted through Pill is
/// no one's: a fresh push may make it.
fn owned(flow: &Flow<'_>, repo: &str, target: &PushTarget, live: Option<&PushRecord>) -> Result<Option<PushRecord>, String> {
    let Some(prior) = live.filter(|_| flow.policy == PushPolicy::WipOnly) else { return Ok(None) };
    match line_of(flow, repo, target, prior)? {
        Continuation::Yes => Ok(None),
        Continuation::IfBuiltOn => Ok(Some(prior.clone())),
        Continuation::No => Err(no_line(flow, repo, &target.branch, prior)),
    }
}

/// The most pull requests one push reads from their forge before it is
/// refused.
const ON_DEMAND_PR_CHECKS_MOST: usize = 4;

/// The caller's own open pull requests of the pushed repository that no
/// forge read yet, when the push `args` ask for would be refused as another
/// line's: read now, one may tie the branch ([`flow_call`]). At most
/// [`ON_DEMAND_PR_CHECKS_MOST`], the newest tied first
/// ([`Lineage::own_prs`]), so one just tied never waits behind older ones
/// its forge keeps failing; none for a push that passes, that a tie
/// never opens (its last one not a worker's), or that [`push_with`] refuses
/// for another reason, which says it.
async fn unread_ties(flow: &Flow<'_>, args: &Value) -> Vec<pill_proto::PrLinkId> {
    let unread = |pr: &&OwnPr| !pr.read && pr.state.open();
    if flow.policy != PushPolicy::WipOnly || !flow.lineage.own_prs.iter().any(|pr| unread(&pr)) {
        return Vec::new();
    }
    let Some(remote_branch) = arg(args, "remote_branch") else { return Vec::new() };
    let Ok(target) = push_target(flow.policy, remote_branch) else { return Vec::new() };
    let Ok(handoff) = resolve(&flow.store, flow.project.as_str(), arg(args, "handoff"), arg(args, "branch"), arg(args, "commit"), flow.now) else { return Vec::new() };
    let Ok(Some(prior)) = live_push(flow, &handoff.repo, &target).await else { return Vec::new() };
    if prior.any_branch != Some(false) || matches!(line_of(flow, &handoff.repo, &target, &prior), Ok(Continuation::Yes | Continuation::IfBuiltOn)) {
        return Vec::new();
    }
    flow.lineage.own_prs.iter().filter(unread).filter(|pr| pr.of_repo(&handoff.repo)).take(ON_DEMAND_PR_CHECKS_MOST).map(|pr| pr.link.clone()).collect()
}

/// The item the branch's live push through Pill (`live`, [`live_push`])
/// was for, when that push was the caller's own: a thread held to wip and
/// its own branches that relays a push once its item closed (holding no
/// claim) keeps the branch on that item, so its follow-up or a takeover of
/// it under the same outcome still finds it its line ([`continuation`]: a
/// commit built on that push alone), never one for no item. Never another
/// thread's push's: only what the ledger already gave this branch, no item
/// a caller names. Never the uncapped Hive's or the member's: they push
/// any branch, and one push made while holding an item would keep every
/// later one on it.
fn own_last_item(flow: &Flow<'_>, live: Option<&PushRecord>) -> Option<String> {
    if flow.policy != PushPolicy::WipOnly || !flow.claimed_items.is_empty() {
        return None;
    }
    live.filter(|prior| prior.thread == flow.thread.as_str()).and_then(|prior| prior.item.clone()).filter(|item| !item.is_empty())
}

/// [`replaceable`], the branch's live push read now ([`live_push`]).
async fn owned_live(flow: &Flow<'_>, repo: &str, target: &PushTarget, expected: Option<&str>) -> Result<Option<PushRecord>, String> {
    let live = live_push(flow, repo, target).await?;
    naming_pusher(flow, live.as_ref(), |live| replaceable(flow, repo, target, expected, live)).await
}

/// For a caller held to wip and its own branches, what a replace or a
/// deletion of `target` in `repo` (leased at `expected`, when the caller
/// named it) stands on: the live push of it (`live`, [`live_push`]) its
/// line of work made through Pill ([`line_of`]), or, for a follow-up's (of
/// a closed item it waits on or under its outcome, or of a pull request an
/// item it holds is tied to), only at that push's own commit, named in
/// full. Never a branch Pill did not push, one deleted since, or one the
/// Hive pushed last (the Hive's alone). Other callers: nothing to check.
fn replaceable(flow: &Flow<'_>, repo: &str, target: &PushTarget, expected: Option<&str>, live: Option<&PushRecord>) -> Result<Option<PushRecord>, String> {
    if flow.policy != PushPolicy::WipOnly {
        return Ok(None);
    }
    let Some(prior) = live else {
        return Err(format!("{} was not pushed through Pill by your line of work (or was deleted since): {}", target.branch, hive_alone(flow.capped, "replaces or deletes it")));
    };
    match line_of(flow, repo, target, prior)? {
        Continuation::Yes => Ok(Some(prior.clone())),
        Continuation::IfBuiltOn if expected == Some(prior.new.as_str()) => Ok(Some(prior.clone())),
        // Its last push said by a prefix alone, as every refusal says a
        // commit: the lease is the caller's to know, never one to copy.
        Continuation::IfBuiltOn => Err(format!("{}; a follow-up replaces or deletes it only leased at its last push through Pill (the full commit of {})", another_line(&target.branch, prior, flow.capped), &prior.new[..prior.new.len().min(12)])),
        Continuation::No => Err(no_line(flow, repo, &target.branch, prior)),
    }
}

/// Branches Pill pushed and has since seen gone from origin (pruned or
/// deleted outside it), each of `seen` (its newest push: in
/// `git_remote_refs`, a snapshot read before origin is listed, without the
/// cache lock; in `branch_delete`, read after origin answered, under the
/// cache lock): kept as deleted, a push to the all-zero commit
/// ([`ZERO_OID`]), so its name is free for a fresh push and the line of
/// work that pushed it never replaces or deletes one made again under it.
/// Each only while that push is still the newest ([`Store::record_gone`]):
/// a push kept since stands. The ledger ids are `<id>_<n>`.
///
/// Best-effort: what it keeps is bookkeeping, never what a call answers,
/// so a ledger it cannot write (busy, locked) is logged and the call goes
/// on; a later deletion or branch listing keeps the branch then. Its first
/// failed write ends the run, logged once with how many stay live: a busy
/// ledger is waited on (`busy_timeout`) once, never once a branch, while
/// the store (and, in a deletion, the cache) is held.
async fn forget_gone(flow: &Flow<'_>, repo: &str, seen: Vec<PushRecord>, id: &str) {
    if seen.is_empty() {
        return;
    }
    let parent = flow.parent.as_ref().map(ThreadId::to_string).or_else(|| flow.lineage.parents.first().cloned());
    let gone: Vec<(PushRecord, String)> = seen
        .into_iter()
        .enumerate()
        .map(|(n, prior)| {
            let record = PushRecord {
                id: format!("{id}_{n:02}"),
                project: flow.project.to_string(),
                thread: flow.thread.to_string(),
                parent: parent.clone(),
                item: None,
                handoff: String::new(),
                repo: repo.to_owned(),
                remote_ref: prior.remote_ref,
                old: None,
                new: ZERO_OID.to_owned(),
                at: flow.now,
                any_branch: Some(flow.policy == PushPolicy::AnyBranch),
                pusher_seen: true,
                item_seen: true,
            };
            (record, prior.id)
        })
        .collect();
    let (store, project) = (flow.store.clone(), flow.project.to_string());
    let kept = blocking(move || {
        for (n, (record, seen)) in gone.iter().enumerate() {
            if let Err(why) = store.record_gone(record, seen) {
                let more = gone.len() - n - 1;
                let rest = if more == 0 { String::new() } else { format!(" (and {more} more gone branch{} left live until a later listing or deletion)", if more == 1 { "" } else { "es" }) };
                eprintln!("pill-hub: {} in {project} is gone from origin but could not be kept as deleted yet{rest}: {why}", record.remote_ref);
                break;
            }
        }
        Ok(())
    })
    .await;
    if let Err(why) = kept {
        eprintln!("pill-hub: branches gone from origin could not be kept as deleted yet: {why}");
    }
}

/// [`forget_gone`] for `refs` a deletion found absent from origin: their
/// live pushes read now ([`live_pushes_of`], under the cache lock), a
/// ledger it cannot read logged and passed over as [`forget_gone`] is.
async fn forget_absent(flow: &Flow<'_>, repo: &str, refs: Vec<String>, id: &str) {
    if refs.is_empty() {
        return;
    }
    match live_pushes_of(flow, repo, refs).await {
        Ok(live) => forget_gone(flow, repo, live, id).await,
        Err(why) => eprintln!("pill-hub: branches gone from origin could not be read in the push ledger: {why}"),
    }
}

/// The live push through Pill of each of `refs` in `repo` (its newest
/// ledger row, not a deletion), for [`forget_gone`]: read while the cache
/// is held, so no push of Pill's lands between.
async fn live_pushes_of(flow: &Flow<'_>, repo: &str, refs: Vec<String>) -> Result<Vec<PushRecord>, String> {
    let (store, project, repo) = (flow.store.clone(), flow.project.to_string(), repo.to_owned());
    blocking(move || {
        let mut live = Vec::new();
        for at in &refs {
            if let Some(prior) = store.last_push(&project, &repo, at)?.filter(|prior| prior.new != ZERO_OID) {
                live.push(prior);
            }
        }
        Ok(live)
    })
    .await
}

/// Whether `lease`, the commit of origin's `branch` a worker replaces or
/// deletes, stands on its own line of work's last push of it (`prior`):
/// that very commit, or one built on it (read in the hub's cache, synced).
/// A branch Pill's push of it was pruned from and someone recreated, or
/// rewritten outside Pill, is refused whatever commit is named: the
/// Hive's alone.
fn lease_on(git: &Git, cache: &Path, branch: &str, prior: &PushRecord, lease: &str, capped: Option<&str>) -> Result<(), String> {
    if lease == prior.new || (check_commit_sha(&prior.new).is_ok() && git.has_commit(cache, lease) && git.is_ancestor(cache, &prior.new, lease)) {
        return Ok(());
    }
    let (at, last) = (&lease[..lease.len().min(12)], &prior.new[..prior.new.len().min(12)]);
    Err(match capped {
        Some(cap) => format!("{branch} at {at} is not built on your line of work's last push of it through Pill ({last}): it was moved or made again outside it, and {}", hive_alone(Some(cap), "replaces or deletes it")),
        None => format!("{branch} at {at} is not built on your line of work's last push of it through Pill ({last}): it was moved or made again outside it, so only the Hive replaces or deletes it"),
    })
}

pub(crate) async fn push_with(flow: &Flow<'_>, args: &Value, push_id: String) -> Result<Value, String> {
    let remote_branch = arg(args, "remote_branch").ok_or("name the branch on origin: `remote_branch`")?;
    // A replace: its branch named outright, never a protected one, whoever
    // pushes (origin's default branch refused once origin is asked).
    let lease = lease_arg(args, "force_with_lease")?;
    let target = match &lease {
        Some(_) => rewrite_target(flow.policy, remote_branch, "force_with_lease"),
        None => push_target(flow.policy, remote_branch),
    }
    .map_err(|why| refused_why(why, None, flow.capped))?;
    let handoff = resolve(&flow.store, flow.project.as_str(), arg(args, "handoff"), arg(args, "branch"), arg(args, "commit"), flow.now)?;
    if let Some(repo) = arg(args, "repo") {
        if !handoff.repo.contains(&repo.to_ascii_lowercase()) && !handoff.repo.contains(repo) {
            return Err(format!("handoff {} is of {}, not {repo}", handoff.id, handoff.repo));
        }
    }
    let remote_ref = target.remote_ref();
    // A wip branch another line of work pushed is never moved on by this
    // one: checked in the ledger before origin is reached, and again once
    // the cache is held, so two pushes at once cannot both pass. A replace
    // stands on a live push of its own line of work.
    let stands_on = |live: Option<&PushRecord>| match &lease {
        Some(lease) => replaceable(flow, &handoff.repo, &target, Some(lease), live),
        None => owned(flow, &handoff.repo, &target, live),
    };
    naming_pusher(flow, live_push(flow, &handoff.repo, &target).await?.as_ref(), stands_on).await?;
    let Origin { remote, push, token_note, .. } = flow.remotes.remote(handoff.origin_url.as_deref()).await?;
    if remote.auth.is_none() && !remote.allow_local {
        return Err(no_key_reason(token_note.as_deref()));
    }
    let cache = flow.store.cache_path(&handoff.project, &remote.url);
    let held = cache_lock(&cache).lock_owned().await;
    // The ledger as it is now, read once: a branch seen gone meanwhile
    // (`git_remote_refs` keeps one without the cache lock) is gone for all
    // that follows, or for none of it.
    let live = live_push(flow, &handoff.repo, &target).await?;
    let built_on = naming_pusher(flow, live.as_ref(), stands_on).await?;
    // Holding no claim, it moves on its own last push of the branch (a
    // relay once its item closed): kept for the item that push was for.
    let relayed = own_last_item(flow, live.as_ref());
    // A worker's fast-forward of a branch no push of its line of work
    // through Pill made: only one it makes now, never one already on
    // origin from elsewhere (a person's PR branch). One already at the
    // handoff's very commit is no refusal: nothing is left to push, as when
    // its own push landed but was cut off before origin said so. Still not
    // kept as its push, which would make a person's branch at that commit
    // its own to move, replace or delete; so a refusal says none is on
    // record, never that none made it. A wip/<slug> keeps its rules
    // (`wip-push.sh` makes them outside Pill too).
    let fresh_only = lease.is_none() && flow.policy == PushPolicy::WipOnly && target.wip.is_none() && live.is_none();
    let (worker, capped) = (flow.policy == PushPolicy::WipOnly, flow.capped);
    let bundle = flow.store.bundle_path(&handoff.project, &handoff.id);
    let (h, branch, leased) = (handoff.clone(), target.branch.clone(), lease.clone());
    let (store, now) = (flow.store.clone(), flow.now);
    // The cache is the work's until git is done in it, should this be given
    // up first; then held on until the ledger has the push.
    let (done, held) = blocking_with(held, move || {
        let git = hub_git();
        as_published(&bundle, &h)?;
        // Origin's default branch, asked of origin and refused when it
        // cannot be: a worker never moves it, whatever it is called, and
        // whoever pushes shares its history. The branch's own tip read in
        // the same one ls-remote, and not asked again. (A replace reads both
        // itself: `push_with_lease`.)
        let (default, there) = if leased.is_none() {
            let (default, there) = git.remote_branch_state(&cache, &remote, &branch)?;
            if worker && is_protected_branch(&branch, default.as_deref()) {
                return Err(refused_why(format!("`{branch}` is origin's default branch: {WIP_ONLY}"), None, capped));
            }
            if let (true, Some(there)) = (fresh_only, there.as_ref().filter(|there| **there != h.commit)) {
                return Err(format!(
                    "`{branch}` is on origin already (at {}) and no push of it by your line of work is on record: {}; push to a branch of your own (a new name, or a wip/<slug>)",
                    &there[..12],
                    hive_alone(capped, "moves it")
                ));
            }
            (default, there)
        } else {
            (None, None)
        };
        git.sync_cache(&cache, &remote)?;
        let taken = format!("refs/pill/handoffs/{}", safe_part(&h.id));
        // What it stands on, in the cache or one joined to it: its history
        // origin's default branch's (`push_with_lease` asks that itself),
        // and its line of work's last push of the branch. Not built on that,
        // who pushed it is said below, never looked up while the cache is
        // held: kept apart from what else may refuse it.
        let not_built = std::cell::OnceCell::new();
        let stands = |git: &Git, dir: &Path| match (&leased, &built_on) {
            // A worker replaces only what stands on its own last push.
            (Some(expected), Some(prior)) => lease_on(git, dir, &branch, prior, expected, capped),
            (Some(_), None) => Ok(()),
            (None, prior) => {
                git.check_shares_history_with_default(dir, default.as_deref(), &h.commit)?;
                // A closed item's follow-up moves its branch on only with a
                // commit built on its last push: never a slug it collides on.
                let (prior, why) = match prior {
                    Some(prior) if check_commit_sha(&prior.new).is_err() => (prior, "its last push names no commit".to_owned()),
                    Some(prior) if !git.is_ancestor(dir, &prior.new, &h.commit) => (prior, format!("not built on {}", &prior.new[..12])),
                    _ => return Ok(()),
                };
                let _ = not_built.set(NotBuiltOn { prior: Box::new(prior.clone()), why: why.clone() });
                Err(why)
            }
        };
        let fits = |git: &Git, dir: &Path| {
            stands(git, dir)?;
            match &leased {
                Some(expected) => git.check_push_with_lease(dir, &remote, &h.commit, &branch, expected, push).map(drop),
                None => git.check_fast_forward_seen(dir, &h.commit, &branch, there.as_deref(), push),
            }
        };
        // Its base on origin now (or that of the handoffs it is stacked on,
        // which go up with it, but never one origin has dropped), and its
        // history origin's default branch's: never one origin has since
        // replaced, which the cache may still hold.
        let imported = take_stacked(&store, &git, &cache, &h, &bundle, &taken, now, fits);
        let put_up = || {
            stands(&git, &cache)?;
            match &leased {
                Some(expected) => git.push_with_lease(&cache, &remote, &h.commit, &branch, expected, push),
                // Absent a moment ago: made leased as absent, so a branch
                // made meanwhile is refused by origin, never moved on and
                // taken.
                None => git.push_fast_forward_seen(&cache, &remote, &h.commit, &branch, there.clone(), push),
            }
        };
        let pushed = imported.and_then(|stacked| put_up().map(|pushed| (pushed, stacked)));
        // The ref it was taken in under goes, whatever the push came to.
        let _ = git.delete_ref(&cache, &taken);
        match (pushed, not_built.into_inner()) {
            (Err(_), Some(not_built)) => Ok(Err(not_built)),
            (pushed, _) => pushed.map(Ok),
        }
    })
    .await?;
    let (pushed, stacked) = match done {
        Ok(done) => done,
        Err(NotBuiltOn { prior, why }) => {
            drop(held);
            return Err(format!("{} ({why})", another_line(&target.branch, &sighted(flow, *prior).await, capped)));
        }
    };
    let mut ledger_id = None;
    if pushed.pushed {
        let record = PushRecord {
            id: push_id,
            project: flow.project.to_string(),
            thread: flow.thread.to_string(),
            parent: flow.parent.as_ref().map(ThreadId::to_string).or_else(|| flow.lineage.parents.first().cloned()),
            // The item it is for, as the record has the caller holding it:
            // the handoff's, held, else the one it holds; holding none, the
            // item its own last push of the branch was for ([`own_last_item`]),
            // while origin still had the branch: one it makes again (pruned
            // outside Pill, not yet kept as deleted) is a fresh one's, for
            // no item, as after a deletion.
            item: handoff.item.clone().filter(|item| flow.claimed_items.contains(item)).or_else(|| (flow.claimed_items.len() == 1).then(|| flow.claimed_items[0].clone())).or(relayed.filter(|_| pushed.old.is_some())),
            handoff: handoff.id.clone(),
            repo: handoff.repo.clone(),
            remote_ref: remote_ref.clone(),
            old: pushed.old.clone(),
            new: pushed.new.clone(),
            at: flow.now,
            any_branch: Some(flow.policy == PushPolicy::AnyBranch),
            pusher_seen: true,
            item_seen: true,
        };
        let (store, kept) = (flow.store.clone(), record.clone());
        blocking(move || store.record_push(&kept)).await?;
        ledger_id = Some(record.id);
    }
    drop(held);
    let seen = Seen::of(flow.remotes, &flow.thread, std::iter::once(&handoff).chain(&stacked).map(|h| h.source_thread.as_str()), handoff.item.as_deref()).await;
    let mut out = seen.json(&handoff);
    out["remote_branch"] = json!(target.branch);
    out["remote_ref"] = json!(remote_ref);
    out["old"] = json!(pushed.old);
    out["new"] = json!(pushed.new);
    out["pushed"] = json!(pushed.pushed);
    out["forced"] = json!(lease.is_some());
    out["ledger_id"] = json!(ledger_id);
    if fresh_only && !pushed.pushed {
        out["warning"] = json!(format!(
            "origin's `{}` is at this commit already, so nothing was left to push (an earlier push of yours that was cut off may have landed). No push of it by your line of work is on record, so it is not yours to move on: {}; push later commits to a branch of your own (a new name, or a wip/<slug>)",
            target.branch,
            hive_alone(capped, "moves it")
        ));
    }
    say_stacked(PUSH, &handoff, &stacked, &seen, &mut out);
    Ok(out)
}

/// Deletions origin has made, kept in the ledger as pushes to the
/// all-zero commit, in order: how many were kept. Best-effort, as
/// [`forget_gone`] is: the branches are gone either way, so a ledger that
/// cannot keep one (busy, locked) ends the run there, logged once with how
/// many stay live (a busy ledger waited on once for the whole batch, never
/// once a branch, under the cache lock), and a later listing or deletion
/// that sees them gone keeps them then.
async fn keep_deletions(flow: &Flow<'_>, records: Vec<PushRecord>) -> usize {
    if records.is_empty() {
        return 0;
    }
    let (store, project) = (flow.store.clone(), flow.project.to_string());
    let kept = blocking(move || {
        for (n, record) in records.iter().enumerate() {
            if let Err(why) = store.record_push(record) {
                let more = records.len() - n - 1;
                let rest = if more == 0 { String::new() } else { format!(" (and {more} more deleted branch{} left live until a later listing or deletion)", if more == 1 { "" } else { "es" }) };
                eprintln!("pill-hub: {} in {project} was deleted on origin but could not be kept as deleted yet{rest}: {why}", record.remote_ref);
                return Ok(n);
            }
        }
        Ok(records.len())
    })
    .await;
    kept.unwrap_or_else(|why| {
        eprintln!("pill-hub: branches deleted on origin could not be kept as deleted yet: {why}");
        0
    })
}

/// `branch_delete`: a branch on origin (any unprotected one: a
/// `wip/<slug>`, or another its line of work pushed for a worker) deleted,
/// leased to the commit it is at ([`pill_git_handoff::Git::delete_branch`])
/// and, for a caller held to wip and its own branches, to its own line of
/// work's last push of it unless it names the commit itself
/// ([`owned_live`]). Kept in the ledger as a push to the all-zero commit,
/// so the name is free again: best-effort once origin has deleted it
/// ([`keep_deletions`]; `ledger_id` null when the ledger could not keep it).
pub(crate) async fn delete_with(flow: &Flow<'_>, args: &Value, delete_id: String) -> Result<Value, String> {
    if args.get("remote_branches").is_some_and(|v| !v.is_null()) {
        return delete_batch_with(flow, args, delete_id).await;
    }
    let Some((target, expected)) = delete_targets(flow.policy, args).map_err(|why| refused_why(why, None, flow.capped))?.into_iter().next() else { return Err("name the branch on origin: `remote_branch`".into()) };
    let repo = flow.remotes.repo_of(arg(args, "repo")).await?;
    let remote_ref = target.remote_ref();
    // Checked in the ledger before origin is reached, and again once the
    // cache is held.
    owned_live(flow, &repo, &target, expected.as_deref()).await?;
    let Origin { remote, token_note, .. } = flow.remotes.remote(Some(&repo)).await?;
    if remote.auth.is_none() && !remote.allow_local {
        return Err(no_key_reason(token_note.as_deref()));
    }
    let cache = flow.store.cache_path(flow.project.as_str(), &remote.url);
    let held = cache_lock(&cache).lock_owned().await;
    let prior = owned_live(flow, &repo, &target, expected.as_deref()).await?;
    // A worker's deletion is leased to its own last push when it names no
    // commit: a branch moved outside Pill since is refused. One it names
    // stands on that push: the very commit, or one built on it.
    let lease = expected.clone().or_else(|| prior.as_ref().map(|prior| prior.new.clone()));
    let (branch, mine, capped) = (target.branch.clone(), prior.clone(), flow.capped);
    // Held by the work itself, then until the ledger has the deletion.
    let (deleted, _held) = blocking_with(held, move || {
        let git = hub_git();
        if let (Some(prior), Some(lease)) = (&mine, &lease) {
            if *lease != prior.new {
                git.sync_cache(&cache, &remote)?;
            }
            lease_on(&git, &cache, &branch, prior, lease, capped)?;
        }
        // Absent, said as such (a lease the caller named is refused below,
        // once the ledger knows the branch is gone).
        git.delete_branch(&cache, &remote, &branch, lease.as_deref(), true)
    })
    .await?;
    // Gone from origin already (pruned outside Pill): Pill's push of it is
    // kept as deleted, whatever the caller named.
    if deleted.old.is_none() {
        forget_absent(flow, &repo, vec![remote_ref.clone()], &delete_id).await;
        if let Some(named) = &expected {
            return Err(format!("lease mismatch: origin has no branch `{}` (expected at {})", target.branch, &named[..named.len().min(12)]));
        }
    }
    let mut ledger_id = None;
    if deleted.deleted {
        let record = PushRecord {
            id: delete_id,
            project: flow.project.to_string(),
            thread: flow.thread.to_string(),
            parent: flow.parent.as_ref().map(ThreadId::to_string).or_else(|| flow.lineage.parents.first().cloned()),
            item: prior.and_then(|prior| prior.item).filter(|item| flow.claimed_items.contains(item)).or_else(|| (flow.claimed_items.len() == 1).then(|| flow.claimed_items[0].clone())),
            handoff: String::new(),
            repo: repo.clone(),
            remote_ref: remote_ref.clone(),
            old: deleted.old.clone(),
            new: ZERO_OID.to_owned(),
            at: flow.now,
            any_branch: Some(flow.policy == PushPolicy::AnyBranch),
            pusher_seen: true,
            item_seen: true,
        };
        // Origin has deleted it: a ledger that cannot keep that (busy,
        // locked) is logged, never a finished deletion said as failed; its
        // push stays live there until a listing or deletion sees it gone.
        let id = record.id.clone();
        ledger_id = (keep_deletions(flow, vec![record]).await == 1).then_some(id);
    }
    Ok(json!({
        "repo": repo,
        "remote_branch": target.branch,
        "remote_ref": remote_ref,
        "old": deleted.old,
        "deleted": deleted.deleted,
        "ledger_id": ledger_id,
    }))
}

// ------------------------------------------------------- origin itself

/// A `limit` a call names, within `1..=REFS_MOST` (default [`REFS_DEFAULT`]).
fn refs_limit(args: &Value) -> usize {
    args.get("limit").and_then(Value::as_u64).map_or(REFS_DEFAULT, |n| (n as usize).clamp(1, REFS_MOST))
}

/// A short-name `prefix` a call names: plain text, no control character,
/// at most 255 bytes.
fn prefix_arg(args: &Value) -> Result<Option<String>, String> {
    match arg(args, "prefix") {
        None => Ok(None),
        Some(prefix) if prefix.len() > 255 || prefix.chars().any(char::is_control) => Err("`prefix` is a plain branch or tag name's beginning".into()),
        Some(prefix) => Ok(Some(prefix.strip_prefix("refs/heads/").or_else(|| prefix.strip_prefix("refs/tags/")).unwrap_or(prefix).to_owned())),
    }
}

/// One of the project's repositories, as a call names it (`repo`), and how
/// the hub reaches it. A read goes without a key too (a public origin), its
/// failure saying why there was none.
async fn origin_named(flow: &Flow<'_>, args: &Value) -> Result<(String, Origin), String> {
    let repo = flow.remotes.repo_of(arg(args, "repo")).await?;
    let origin = flow.remotes.remote(Some(&repo)).await?;
    Ok((repo, origin))
}

/// The repository a `git_fetch` is of: the one `repo` names, or the
/// project's only one; with none named, of several, the one the checkout
/// it fetches into (`folder`, else the thread's own) has as its `origin`
/// ([`checkout_repo`]). Else refused as ever, naming them.
async fn fetch_repo(flow: &Flow<'_>, repo: Option<&str>, folder: Option<&str>) -> Result<String, String> {
    let unnamed = match flow.remotes.repo_of(repo).await {
        Err(why) if repo.is_none() => why,
        settled => return settled,
    };
    checkout_repo(flow, folder).await.ok_or(unnamed)
}

/// Which one of the project's several repositories the caller's checkout
/// is of, by the `origin` its machine says it has, in the project's own
/// spelling: the machine's address picks among them and is never itself
/// reached. None when the project has fewer than two, the folder holds no
/// checkout or cannot be read, its machine does not say within
/// [`ORIGIN_WAIT`], or its `origin` is none of them, or more than one.
async fn checkout_repo(flow: &Flow<'_>, folder: Option<&str>) -> Option<String> {
    let configured = flow.remotes.project_repos().await.ok()?;
    if configured.len() < 2 {
        return None;
    }
    // A base check of no commit: only the `origin` it answers with is read,
    // and a machine works out no more for it ([`Git::check_prerequisites`]).
    // The base itself is known only once origin is fetched from, so
    // [`deliver`] still checks it.
    let order = GitBundleCheckBase { id: new_id("origin"), thread: flow.thread.clone(), folder: folder.map(str::to_owned), base_commit: ZERO_OID.to_owned(), prerequisites: Vec::new() };
    let NodeFrame::GitBundleBaseChecked(checked) = tokio::time::timeout(ORIGIN_WAIT, flow.ask(HubFrame::GitBundleCheckBase(order))).await.ok()?.ok()? else { return None };
    let origin = normal_url(checked.origin_url.as_deref().filter(|_| checked.error.is_none())?);
    let mut found: Vec<String> = configured.iter().map(|url| normal_url(url)).filter(|url| url.eq_ignore_ascii_case(&origin)).collect();
    found.dedup();
    (found.len() == 1).then(|| found.remove(0))
}

/// A row of origin's refs as a tool says it.
fn ref_json(r: &pill_git_handoff::RemoteRef) -> Value {
    let mut row = json!({ "ref": r.name, "name": r.short(), "kind": if r.is_tag() { "tag" } else { "branch" }, "sha": r.sha });
    if let Some(peeled) = &r.peeled {
        row["peeled_sha"] = json!(peeled);
    }
    row
}

/// `git_remote_refs`: origin's default branch, the commit its `HEAD` is
/// at, and its branches and tags (`kind`, a short-name `prefix`, at most
/// `limit`), read by the hub with the project's key in one `ls-remote`;
/// never a key or a credentialed address in what it says. Its branches
/// read in full, any Pill pushed that origin no longer has (pruned outside
/// Pill) are kept as deleted ([`forget_gone`], ledger ids `<gone_id>_<n>`),
/// best-effort: a ledger it cannot read or write never fails the read.
/// A stalled origin is tried again within [`REMOTE_REFS_TOTAL_WAIT`], and a
/// call given up (this dropped) ends its git. Beside a fetch into the same
/// cache it waits for nothing ([`cache_made`]).
pub(crate) async fn remote_refs_with(flow: &Flow<'_>, args: &Value, gone_id: &str) -> Result<Value, String> {
    let (heads, tags) = match arg(args, "kind") {
        None | Some("all") => (true, true),
        Some("heads" | "branches") => (true, false),
        Some("tags") => (false, true),
        Some(other) => return Err(format!("`kind` is all, heads or tags, not `{}`", other.chars().take(40).collect::<String>())),
    };
    let prefix = prefix_arg(args)?;
    let limit = refs_limit(args);
    let (repo, Origin { remote, token_note, .. }) = origin_named(flow, args).await?;
    let note = if remote.auth.is_none() { token_note } else { None };
    let cache = flow.store.cache_path(flow.project.as_str(), &remote.url);
    // Pill's live pushes of its branches, read before origin is: one kept
    // after origin was read is never taken for gone.
    let live = if heads {
        let (store, project, at) = (flow.store.clone(), flow.project.to_string(), repo.clone());
        blocking(move || store.live_branches(&project, &at)).await.unwrap_or_else(|why| {
            eprintln!("pill-hub: the push ledger could not be read to see branches gone from origin: {why}");
            Vec::new()
        })
    } else {
        Vec::new()
    };
    cache_made(&cache, git_for(&remote.url)).await?;
    let cancel = Arc::new(AtomicBool::new(false));
    let git = hub_git_remote_refs(&remote.url, cancel.clone());
    let given_up = CancelOnDrop(Some(cancel));
    let refs = blocking(move || git.ls_remote(&cache, &remote, heads, tags).map_err(|why| with_token_note(why, note.as_deref()))).await;
    given_up.disarm();
    let refs = refs?;
    // Only from a listing that has branches at all: an empty answer is
    // never read as every branch gone.
    if refs.refs.iter().any(|r| !r.is_tag()) {
        let gone: Vec<PushRecord> = live.into_iter().filter(|prior| refs.get(&prior.remote_ref).is_none()).collect();
        forget_gone(flow, &repo, gone, gone_id).await;
    }
    let matched: Vec<&pill_git_handoff::RemoteRef> = refs.refs.iter().filter(|r| prefix.as_deref().is_none_or(|p| r.short().starts_with(p))).collect();
    Ok(json!({
        "repo": git_url_without_credentials(&repo),
        "default_branch": refs.default_branch,
        "head_sha": refs.head,
        "refs": matched.iter().copied().take(limit).map(ref_json).collect::<Vec<_>>(),
        "total": matched.len(),
        "truncated": matched.len() > limit,
    }))
}

/// Why a node from before `git_fetch_refs` is not sent a tag (or a ref
/// under origin's tracking refs or tags).
fn update_for_fetch_refs() -> String {
    format!("this machine runs a pill.dev from before {}: update it to fetch origin's tags or land on refs/remotes/origin/ (a branch lands on refs/pill/handoffs/origin/<branch> meanwhile)", pill_proto::wire::GIT_FETCH_REFS_FEATURE)
}

/// `git_fetch`: origin's `branch`, `tag` or `commit` (else its default
/// branch) brought into the caller's repository. The hub fetches it into its
/// cache with the project's key, bundles its commit alone
/// ([`Git::bundle_commit`]) and sends it as a handoff is sent ([`deliver`]): whatever history the
/// receiver lacks bridged first, so a shallow checkout works with it. It
/// lands on `refs/remotes/origin/<branch>` or `refs/tags/<tag>` (`takes_refs`,
/// the node's [`pill_proto::wire::GIT_FETCH_REFS_FEATURE`]; else a branch on
/// `refs/pill/handoffs/origin/<branch>`, and a tag not at all) or on the
/// `target_ref` the call names; checked out only when asked, never for a
/// thread that `reads_only`. The bundle is gone however it ends.
///
/// A `commit` is asked of origin by its full id ([`Git::fetch_origin_commit`])
/// and never served from the cache: origin alone says it has it. It lands on
/// `refs/pill/handoffs/commits/<its first 12 hex>`, which any node takes, and
/// has no `remote_ref` to say.
///
/// A branch served from the hub's cache because origin could not be
/// reached (`stale_cache`, said in its warning) lands on the `target_ref`
/// named under `refs/heads/` or `refs/pill/handoffs/`, or (no `target_ref`
/// named) on `refs/pill/handoffs/origin/<branch>` even where the node takes
/// `refs/remotes/origin/`: the cache may be behind origin, so the tracking
/// ref is never rewound to it. A `target_ref` named under `refs/remotes/`
/// or `refs/tags/` is never served from the cache at all: origin's own
/// failure is said (a tag, never moved once a node holds it, would keep
/// what the cache held for good).
pub(crate) async fn git_fetch_with(flow: &Flow<'_>, args: &Value, reads_only: bool, takes_refs: bool) -> Result<Value, String> {
    let (branch, tag, commit) = (arg(args, "branch"), arg(args, "tag"), arg(args, "commit"));
    match (branch, tag, commit) {
        (Some(_), Some(_), Some(_)) => return Err("name only one of `branch`, `tag` or `commit`".into()),
        (Some(_), Some(_), None) => return Err("name `branch` or `tag`, not both".into()),
        (Some(_), None, Some(_)) => return Err("name `branch` or `commit`, not both".into()),
        (None, Some(_), Some(_)) => return Err("name `tag` or `commit`, not both".into()),
        _ => {}
    }
    // A read: any branch origin lists, not held to a write's rules.
    let branch = branch.map(origin_branch).transpose()?;
    let tag = tag.map(named_tag).transpose()?;
    if let Some(commit) = commit {
        check_commit_sha(commit).map_err(|why| format!("`commit` is a full 40-hex commit id: {why}"))?;
        if commit == ZERO_OID {
            return Err("the all-zero commit id names no commit".into());
        }
    }
    let commit = commit.map(str::to_owned);
    let checkout = args.get("checkout").and_then(Value::as_bool).unwrap_or(false);
    if checkout && reads_only {
        return Err(READER_CHECKOUT.into());
    }
    // A read too: a thread that only reads may deepen its own checkout.
    let unshallow = match args.get("unshallow") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("`unshallow` must be a boolean".into()),
    };
    let named_target = arg(args, "target_ref").map(str::to_owned);
    if let Some(target) = &named_target {
        check_handoff_target_ref(target)?;
        if needs_git_fetch_refs(target) && !takes_refs {
            return Err(update_for_fetch_refs());
        }
    } else if tag.is_some() && !takes_refs {
        return Err(update_for_fetch_refs());
    }
    let folder = arg(args, "folder").map(str::to_owned);
    let repo = fetch_repo(flow, arg(args, "repo"), folder.as_deref()).await?;
    let Origin { remote, token_note, cli_offline, .. } = flow.remotes.remote(Some(&repo)).await?;
    let allowed = cache_allowed(&remote, token_note.as_deref(), cli_offline);
    let note = if remote.auth.is_none() { token_note } else { None };
    let cache = flow.store.cache_path(flow.project.as_str(), &remote.url);
    let carried = unique_name("pill-fetch/");
    let bundle = Removed(flow.store.scratch()?.join(unique_name("fetch-")));
    // A tracking ref or tag the caller named is never landed on what the
    // cache held, which may be behind origin (a tag never moves again once
    // a node holds it): origin's failure is said instead.
    let origin_target = named_target.as_deref().filter(|target| needs_git_fetch_refs(target)).map(str::to_owned);
    let multipack = flow.takes_bridge_multipack;
    // (`remote_ref`: none for a commit named by its id.)
    let ((remote_ref, commit, base, sha256, needs, stale, bundle_stage), bundle) = {
        // Both the cache and the bundle are the work's until it is over,
        // should this be given up first.
        let held = cache_lock(&cache).lock_owned().await;
        let (cache, out, carried, git) = (cache.clone(), bundle.0.clone(), carried.clone(), git_for(&remote.url));
        let (made, (bundle, held)) = blocking_with((bundle, held), move || {
            // A branch (never a tag or a commit) origin cannot give just
            // now, its CLI away or origin failing for a while: served from
            // what the hub's cache last held of it, where the cache may
            // stand in, and said so. Else origin's own failure is said.
            let from_cache = |failed: String, branch: Option<String>| -> Result<(pill_git_handoff::FetchedRef, Option<Unreached>), String> {
                let refused = |failed: String| Err(with_token_note(failed, note.as_deref()));
                if tag.is_some() || !allowed || is_definitive_refusal(&failed) || !(cli_offline || pill_git_handoff::is_transient_remote_error(&failed)) {
                    return refused(failed);
                }
                let Some(branch) = branch.or_else(|| git.cached_default_branch(&cache)) else { return refused(failed) };
                // The cache unreadable is no reason of origin's: its failure stands.
                let Ok(Some((remote_ref, commit))) = git.cached_branch_commit(&cache, &branch) else { return refused(failed) };
                if let Some(origin_target) = &origin_target {
                    return Err(format!("{}; the hub's cached origin/{branch} may be behind origin, so it is never landed on `{origin_target}`: leave out `target_ref` to take it on {GIT_HANDOFF_REF_PREFIX}origin/{branch}, said as stale", with_token_note(failed, note.as_deref())));
                }
                let why = if cli_offline { no_key_reason(note.as_deref()) } else { failed };
                let said = format!("`{branch}` is the hub's cached origin/{branch} at {}, which may be behind origin", &commit[..12]);
                Ok((pill_git_handoff::FetchedRef { remote_ref, cache_ref: format!("refs/remotes/origin/{branch}"), commit }, Some(Unreached { why, said: vec![said] })))
            };
            let (remote_ref, commit, stale) = if let Some(commit) = &commit {
                let commit = git.fetch_origin_commit(&cache, &remote, commit).map_err(|failed| with_token_note(failed, note.as_deref()))?;
                (None, commit, None)
            } else {
                let branch = match (branch, &tag) {
                    (None, None) => match git.ls_remote(&cache, &remote, false, false) {
                        Ok(refs) => Ok(Some(refs.default_branch.ok_or("origin names no default branch (an empty repository?): name `branch` or `tag`")?)),
                        Err(failed) => Err(failed),
                    },
                    (branch, _) => Ok(branch),
                };
                let (fetched, stale) = match branch {
                    Err(failed) => from_cache(failed, None)?,
                    Ok(branch) => match git.fetch_origin_ref(&cache, &remote, branch.as_deref(), tag.as_deref()) {
                        Ok(fetched) => (fetched, None),
                        Err(failed) => from_cache(failed, branch)?,
                    },
                };
                (Some(fetched.remote_ref), fetched.commit, stale)
            };
            let base = git.bundle_commit(&cache, &commit, &carried, fetch_bundle_most(&remote.url, multipack), &out)?;
            // Sized before a node is sent any of it, as a publish is.
            let bytes = std::fs::metadata(&out).map_err(|e| format!("the fetch's bundle: {e}"))?.len();
            let most = fetch_bundle_most(&remote.url, multipack);
            if bytes > most {
                let next = if !multipack && bytes <= fetch_bundle_most(&remote.url, true) {
                    format!("fetch it with git where origin's key is; {}, {}", update_for_multipack(format!("one commit of up to {} MiB", GIT_HANDOFF_BUNDLE_MOST >> 20)), or_elsewhere())
                } else {
                    PAST_ANY_MACHINE.to_owned()
                };
                return Err(format!("origin's {} is one commit of {} MiB, over the {} MiB a fetch carries: {next}", remote_ref.as_deref().unwrap_or(&commit), bytes.div_ceil(1 << 20), most.div_ceil(1 << 20)));
            }
            // Past what a machine takes staged as a handoff's bundle, staged
            // as a bridge's pack: it opens either the same, so one from
            // before a fetch carried this much takes it too. Past what a pack
            // may be, as a bundle again, as a handoff is.
            let bundle_stage = stage_past(bundle_stage_threshold(&remote.url), fetch_pack_most(&remote.url, multipack), bytes);
            let sha256 = sha256_file(&out)?;
            let needs = prerequisites_of(&out)?;
            Ok((remote_ref, commit, base, sha256, needs, stale, bundle_stage))
        })
        .await?;
        drop(held);
        (made, bundle)
    };
    let target = match named_target {
        Some(target) => target,
        None => match &remote_ref {
            None => format!("{GIT_HANDOFF_REF_PREFIX}commits/{}", &commit[..12]),
            Some(remote_ref) => match remote_ref.strip_prefix("refs/heads/") {
                // Served from the cache: never onto origin's tracking ref,
                // which may be newer than what the cache held.
                Some(branch) if takes_refs && stale.is_none() => format!("refs/remotes/origin/{branch}"),
                Some(branch) => format!("{GIT_HANDOFF_REF_PREFIX}origin/{branch}"),
                None => remote_ref.clone(),
            },
        },
    };
    check_handoff_target_ref(&target)?;
    let delivered = deliver(
        flow,
        Delivery { bundle: &bundle.0, sha256: &sha256, branch: &carried, commit: &commit, base_commit: &base, needs, handoff: None, target: &target, checkout, folder, origin_url: Some(&repo), unshallow, for_origin_fetch: true, bundle_stage },
    )
    .await?;
    let applied = delivered.applied;
    let mut out = json!({
        "repo": git_url_without_credentials(&repo),
        "target_ref": applied.target_ref,
        "commit": applied.commit,
        "checked_out": applied.checked_out,
        "bridged": applied.bridged,
        "root_dir": applied.root_dir,
    });
    if let Some(remote_ref) = &remote_ref {
        out["remote_ref"] = json!(remote_ref);
    }
    if applied.bridged {
        out["bridged_commits"] = json!(delivered.bridged_commits);
    }
    if delivered.bridged_packs > 1 {
        out["bridged_packs"] = json!(delivered.bridged_packs);
    }
    if stale.is_some() {
        out["stale_cache"] = json!(true);
    }
    if delivered.unshallowed {
        out["unshallowed"] = json!(true);
    }
    let once = if stale.is_some() || delivered.warning.is_some() { "once origin is reachable, " } else { "" };
    let warning = match stale {
        Some(mut stale) => {
            let landed = out["target_ref"].as_str().unwrap_or_default().to_owned();
            match remote_ref.as_deref().and_then(|remote_ref| remote_ref.strip_prefix("refs/heads/")) {
                Some(branch) if landed != format!("refs/remotes/origin/{branch}") => stale.said.push(format!("it landed on `{landed}`, refs/remotes/origin/{branch} left as it was")),
                _ => stale.said.push(format!("it landed on `{landed}`")),
            }
            Some(stale.and(delivered.warning))
        }
        None => delivered.warning,
    };
    // Said of the commit the bridge was for, the fetched one's first parent:
    // a merge's other parent may well be on the checkout's own branch.
    let fetched = || {
        let on = if base == commit { String::new() } else { format!("'s first parent {}", &base[..12]) };
        let short = &commit[..12];
        let what = remote_ref.as_deref().map_or_else(|| format!("commit `{short}`"), |remote_ref| format!("`{remote_ref}` ({short})"));
        format!("{what}{on}")
    };
    let unjoined = match (delivered.unjoined, delivered.unjoined_head) {
        (Some((lies, most)), _) => Some(format!("{} {}; if `git merge-base` or the whole history across both is needed, {once}run git_fetch with unshallow: true", fetched(), why_unjoined(lies, most))),
        (None, Some(off)) => {
            let head = delivered.head.as_str();
            let needed = if off.unknown { format!("`git merge-base {head}` with it finds nothing and one is needed") } else { format!("`git merge-base {head}` with it is needed") };
            Some(format!("{} {}; if {needed}, {once}run git_fetch with unshallow: true", fetched(), why_head_unjoined(off, head)))
        }
        (None, None) => None,
    };
    let left = if unshallow && delivered.unshallow_partial {
        let more = if delivered.capped_roots { format!(", and this checkout named the most shallow roots one fetch reads ({GIT_HANDOFF_SHALLOW_ROOTS_MOST})") } else { String::new() };
        Some(format!("deepened the shallow history by {} commits; more lies past what one fetch carries (the hub's bridge limit){more}: run git_fetch with unshallow: true again until .git/shallow is removed", delivered.bridged_commits))
    } else if unshallow && delivered.capped_roots {
        Some(format!("dropped {GIT_HANDOFF_SHALLOW_ROOTS_MOST} shallow roots; run git_fetch with unshallow: true again if .git/shallow still exists"))
    } else if unshallow && applied.shallow == Some(true) {
        // The machine kept a boundary the plan never meant to leave (roots
        // it never named, or ones its fetch cut): said, never left silent.
        Some("a shallow boundary is left that this fetch could not deepen: .git/shallow remains".to_owned())
    } else {
        None
    };
    let warnings: Vec<String> = warning.map(|warning| warning.text()).into_iter().chain(unjoined).chain(left).collect();
    if !warnings.is_empty() {
        out["warning"] = json!(warnings.join("; "));
    }
    Ok(out)
}

/// `git_tag`: origin's tags listed (a project's threads that push), or one
/// pushed or deleted (the Hive alone, [`tag_gate`]). A push puts a new tag
/// at a published handoff's commit (`handoff_id`), built on origin and
/// sharing its default branch's history as a push's is, or at one on
/// origin's branches now (`commit`), lightweight or annotated (`message`),
/// never over one origin has; a deletion is leased to what it is at, or to
/// `expected_sha`. A repository's `no_ai_attribution` holds the commit's
/// history and the message ([`Git::push_tag`]).
pub(crate) async fn tag_with(flow: &Flow<'_>, args: &Value) -> Result<Value, String> {
    let action = tag_gate(flow.policy, args).map_err(|why| tag_refused_why(why, None, flow.capped))?;
    if action == TagAction::List {
        // Tags alone: no branch read, so no ledger row kept and no id used.
        let mut listed = remote_refs_with(flow, &json!({ "kind": "tags", "prefix": args.get("prefix"), "repo": args.get("repo"), "limit": args.get("limit") }), "").await?;
        let tags: Vec<Value> = listed["refs"].as_array().cloned().unwrap_or_default().into_iter().map(|row| json!({ "tag": row["name"], "sha": row["sha"], "commit": row.get("peeled_sha").unwrap_or(&row["sha"]), "annotated": row.get("peeled_sha").is_some() })).collect();
        return Ok(json!({ "repo": listed["repo"].take(), "tags": tags, "total": listed["total"].take(), "truncated": listed["truncated"].take() }));
    }
    let tag = named_tag(arg(args, "tag").ok_or("name the tag: `tag`")?)?;
    let (repo, Origin { remote, push, token_note, .. }) = origin_named(flow, args).await?;
    if remote.auth.is_none() && !remote.allow_local {
        return Err(no_key_reason(token_note.as_deref()));
    }
    let cache = flow.store.cache_path(flow.project.as_str(), &remote.url);
    if action == TagAction::Delete {
        let expected = lease_arg(args, "expected_sha")?;
        let held = cache_lock(&cache).lock_owned().await;
        let named = tag.clone();
        let (deleted, _held) = blocking_with(held, move || hub_git().delete_tag(&cache, &remote, &named, expected.as_deref())).await?;
        return Ok(json!({ "repo": git_url_without_credentials(&repo), "tag": tag, "ref": format!("refs/tags/{tag}"), "old": deleted.old, "deleted": deleted.deleted }));
    }
    let message = match args.get("message") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("`message` is the annotated tag's text".into()),
    };
    // At a published handoff's commit, taken into the cache from its
    // bundle; or at a commit origin holds.
    let handoff = match arg(args, "handoff_id").or_else(|| arg(args, "handoff")) {
        Some(id) => Some(resolve(&flow.store, flow.project.as_str(), Some(id), None, None, flow.now)?),
        None => None,
    };
    let commit = match (&handoff, arg(args, "commit")) {
        (Some(_), Some(_)) => return Err("name `handoff_id` or `commit`, not both".into()),
        (Some(handoff), None) => {
            if handoff.repo != repo && normal_url(&handoff.repo) != normal_url(&repo) {
                return Err(format!("handoff {} is of {}, not {}", handoff.id, handoff.repo, git_url_without_credentials(&repo)));
            }
            handoff.commit.clone()
        }
        (None, Some(commit)) => {
            check_commit_sha(commit).map_err(|why| format!("`commit` is a full 40-hex commit id: {why}"))?;
            commit.to_owned()
        }
        (None, None) => return Err("name what the tag points at: `handoff_id` (a published branch) or `commit` (a full commit id on origin)".into()),
    };
    let bundle = handoff.as_ref().map(|h| (flow.store.bundle_path(&h.project, &h.id), h.clone()));
    let held = cache_lock(&cache).lock_owned().await;
    let (named, at) = (tag.clone(), commit.clone());
    let (store, now) = (flow.store.clone(), flow.now);
    let ((pushed, stacked), held) = blocking_with(held, move || {
        let git = hub_git();
        git.sync_cache(&cache, &remote)?;
        let tagged = || git.push_tag(&cache, &remote, &named, &at, message.as_deref(), push);
        let Some((path, h)) = &bundle else {
            // On origin's branches now, never merely in the cache: it may
            // hold a history origin has since replaced.
            if !git.is_on_origin(&cache, &at)? {
                return Err(format!("origin holds no commit {} on its branches: publish it and name `handoff_id`, or name a commit on origin", &at[..12]));
            }
            return tagged().map(|pushed| (pushed, Vec::new()));
        };
        as_published(path, h)?;
        let taken = format!("refs/pill/handoffs/{}", safe_part(&h.id));
        let stands = |git: &Git, dir: &Path| git.check_shares_history_with_default(dir, git.remote_default_branch(dir, &remote)?.as_deref(), &at);
        let fits = |git: &Git, dir: &Path| {
            stands(git, dir)?;
            git.check_push_tag(dir, &remote, &named, &at, message.as_deref(), push).map(drop)
        };
        let pushed = take_stacked(&store, &git, &cache, h, path, &taken, now, fits).and_then(|stacked| {
            stands(&git, &cache)?;
            tagged().map(|pushed| (pushed, stacked))
        });
        // The ref it was taken in under goes, whatever the tag came to.
        let _ = git.delete_ref(&cache, &taken);
        pushed
    })
    .await?;
    drop(held);
    let mut out = json!({
        "repo": git_url_without_credentials(&repo),
        "tag": pushed.tag,
        "ref": format!("refs/tags/{}", pushed.tag),
        "object": pushed.object,
        "commit": pushed.commit,
        "annotated": pushed.annotated,
        "pushed": true,
    });
    if let Some(handoff) = &handoff {
        let seen = Seen::of(flow.remotes, &flow.thread, stacked.iter().map(|h| h.source_thread.as_str()), []).await;
        say_stacked(GIT_TAG, handoff, &stacked, &seen, &mut out);
    }
    Ok(out)
}

/// `branch_delete` of `remote_branches`: up to [`DELETE_BATCH_MOST`]
/// branches on origin deleted in one push, each leased
/// ([`pill_git_handoff::Git::delete_branches`]). The whole batch is checked
/// before origin is changed: every name ([`delete_targets`]); for a worker,
/// every branch's live push through Pill by its own line of work, its
/// lease (`expected_shas`, else that push) standing on it ([`owned_live`],
/// [`lease_on`]); and against origin's protected and default branches, read
/// in the same `ls-remote` as every tip. One that fails any of these, and
/// nothing is deleted. Each deleted is kept in the ledger as a push to the
/// all-zero commit, best-effort ([`keep_deletions`]: a busy ledger waited
/// on once for the whole batch, `ledger_id` null for the branch it could
/// not keep and each after it, and the batch's already-absent branches then
/// left for a later listing rather than waited on again).
pub(crate) async fn delete_batch_with(flow: &Flow<'_>, args: &Value, delete_id: String) -> Result<Value, String> {
    let targets = delete_targets(flow.policy, args).map_err(|why| refused_why(why, None, flow.capped))?;
    let repo = flow.remotes.repo_of(arg(args, "repo")).await?;
    for (target, expected) in &targets {
        owned_live(flow, &repo, target, expected.as_deref()).await?;
    }
    let Origin { remote, token_note, .. } = flow.remotes.remote(Some(&repo)).await?;
    if remote.auth.is_none() && !remote.allow_local {
        return Err(no_key_reason(token_note.as_deref()));
    }
    let cache = flow.store.cache_path(flow.project.as_str(), &remote.url);
    let held = cache_lock(&cache).lock_owned().await;
    // Again once the cache is held: each branch's live push, as it is now.
    let mut priors: Vec<Option<PushRecord>> = Vec::with_capacity(targets.len());
    for (target, expected) in &targets {
        priors.push(owned_live(flow, &repo, target, expected.as_deref()).await?);
    }
    // A worker's deletion is leased to its own last push when it names no
    // commit; one it names stands on that push.
    let entries: Vec<(String, Option<String>)> = targets.iter().zip(&priors).map(|((target, expected), prior)| (target.branch.clone(), expected.clone().or_else(|| prior.as_ref().map(|p| p.new.clone())))).collect();
    let named: Vec<String> = targets.iter().filter(|(_, expected)| expected.is_some()).map(|(target, _)| target.branch.clone()).collect();
    let (checks, run, capped) = (priors.clone(), entries, flow.capped);
    // Held by the work itself, then until the ledger has the deletions.
    let (done, _held) = blocking_with(held, move || {
        let git = hub_git();
        if checks.iter().zip(&run).any(|(prior, (_, lease))| prior.as_ref().is_some_and(|p| lease.as_deref() != Some(p.new.as_str()))) {
            git.sync_cache(&cache, &remote)?;
        }
        for (prior, (branch, lease)) in checks.iter().zip(&run) {
            if let (Some(prior), Some(lease)) = (prior, lease) {
                lease_on(&git, &cache, branch, prior, lease, capped).map_err(|why| format!("nothing was deleted: {why}"))?;
            }
        }
        git.delete_branches(&cache, &remote, &run, true)
    })
    .await?;
    let mut records = Vec::with_capacity(done.deleted.len());
    for (n, (branch, old)) in done.deleted.iter().enumerate() {
        let prior = targets.iter().zip(&priors).find(|((target, _), _)| target.branch == *branch).and_then(|(_, prior)| prior.clone());
        let record = PushRecord {
            id: format!("{delete_id}_{n:02}"),
            project: flow.project.to_string(),
            thread: flow.thread.to_string(),
            parent: flow.parent.as_ref().map(ThreadId::to_string).or_else(|| flow.lineage.parents.first().cloned()),
            item: prior.and_then(|prior| prior.item).filter(|item| flow.claimed_items.contains(item)).or_else(|| (flow.claimed_items.len() == 1).then(|| flow.claimed_items[0].clone())),
            handoff: String::new(),
            repo: repo.clone(),
            remote_ref: format!("refs/heads/{branch}"),
            old: Some(old.clone()),
            new: ZERO_OID.to_owned(),
            at: flow.now,
            any_branch: Some(flow.policy == PushPolicy::AnyBranch),
            pusher_seen: true,
            item_seen: true,
        };
        records.push(record);
    }
    let said: Vec<(String, String)> = records.iter().map(|record| (record.id.clone(), record.remote_ref.clone())).collect();
    let all = records.len();
    let kept = keep_deletions(flow, records).await;
    let deleted: Vec<Value> = done
        .deleted
        .iter()
        .zip(said)
        .enumerate()
        .map(|(n, ((branch, old), (id, remote_ref)))| json!({ "remote_branch": branch, "remote_ref": remote_ref, "previous_sha": old, "ledger_id": (n < kept).then_some(id) }))
        .collect();
    // Gone from origin already (pruned outside Pill): each push of Pill's
    // of them kept as deleted, unless the ledger just failed a write (one
    // busy wait for the whole batch: a later listing keeps them).
    let absent: Vec<String> = done.already_absent.iter().map(|branch| format!("refs/heads/{branch}")).collect();
    if kept == all {
        forget_absent(flow, &repo, absent, &format!("{delete_id}_gone")).await;
    } else if !absent.is_empty() {
        eprintln!("pill-hub: {} branch(es) already gone from origin in {} are left live in the ledger until a later listing or deletion", absent.len(), flow.project);
    }
    // A branch whose commit the caller named, gone from origin: its lease
    // did not hold.
    let mut failed: Vec<Value> = done.failed.iter().map(|(branch, why)| json!({ "remote_branch": branch, "error": why })).collect();
    let mut already_absent = Vec::new();
    for branch in &done.already_absent {
        if named.contains(branch) {
            failed.push(json!({ "remote_branch": branch, "error": format!("lease mismatch: origin has no branch `{branch}`") }));
        } else {
            already_absent.push(json!(branch));
        }
    }
    Ok(json!({ "repo": repo, "deleted": deleted, "already_absent": already_absent, "failed": failed }))
}

/// Sweeps every kept handoff past its time, and has the caches of origin
/// cleaned up, now and then, for good.
pub fn sweeping(data: PathBuf, clock: Arc<dyn crate::clock::Clock>, every: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(every);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let (root, data, now) = (data.join("git-handoffs"), data.clone(), clock.now());
            // A hub that never kept a handoff makes no store for one.
            if !data.join(DB_FILE).exists() {
                continue;
            }
            let swept = tokio::task::spawn_blocking(move || Store::of(&data).and_then(|store| store.sweep(now))).await;
            if let Ok(Err(why)) = swept {
                eprintln!("pill-hub: kept branch handoffs could not be swept: {why}");
            }
            clean_caches_up(&root).await;
        }
    })
}

#[cfg(test)]
mod tests;
